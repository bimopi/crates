//! Chunks guardados por regiones: un archivo por cada 32×32 chunks, como el formato
//! Anvil de vanilla (`RegionFile`), pero con un contenido propio en vez de NBT.
//!
//! Archivo `r.<rx>.<rz>.rgn`:
//!
//! - Sector 0 (4096 bytes): 1024 entradas `u32` en big endian, una por chunk
//!   (`(x & 31) + (z & 31)·32`), con `desplazamiento_en_sectores << 8 | sectores`.
//!   Cero es "sin guardar".
//! - Sector 1: 1024 marcas de tiempo `u32` (segundos Unix del último guardado).
//! - Desde el sector 2: los registros, alineados a 4096. Cada uno es `u32` largo
//!   (bytes que siguen), `u8` compresión (2 = zlib, como vanilla) y los datos.
//!
//! El registro, ya descomprimido: versión, banderas (terreno, decorado), las
//! ediciones del jugador y después el terreno: los 16 biomas y cada sección con su
//! paleta y sus índices empaquetados (sin cruzar de un `u64` a otro, como
//! `SimpleBitStorage`). Las ediciones van delante para poder leerlas al arrancar
//! sin descomprimir los bloques.
//!
//! Seguridad ante un corte: un chunk se escribe siempre en sectores libres (nunca
//! encima de su versión anterior), se baja a disco y solo entonces se cambia su
//! entrada de la cabecera. Si el proceso muere a medias, la cabecera sigue apuntando
//! al registro anterior, que está intacto. Vanilla reescribe en el sitio cuando cabe
//! y un corte puede dejar el chunk roto. Un registro ilegible (truncado, zlib
//! inválido, fuera del archivo) se avisa y se trata como ausente: el chunk se
//! regenera en vez de tumbar el servidor.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::ports::chunk_store::ChunkEdits;
use crate::ports::{ChunkStore, StoredChunk, StoredTerrain};

const SECTOR_BYTES: usize = 4096;
const ENTRIES: usize = 1024;
/// Cabecera: offsets y marcas de tiempo.
const HEADER_SECTORS: u32 = 2;
/// Compresión zlib, el mismo código que vanilla (`RegionFileVersion.VERSION_DEFLATE`).
const COMPRESSION_ZLIB: u8 = 2;
const RECORD_VERSION: u8 = 1;
const FLAG_TERRAIN: u8 = 1;
const FLAG_DECORATED: u8 = 2;
const SECTION_CELLS: usize = 4096;
/// Más sectores que esto en una entrada es imposible (8 bits).
const MAX_RECORD_SECTORS: usize = 255;
/// Regiones abiertas a la vez antes de cerrar las demás.
const MAX_OPEN_REGIONS: usize = 32;

/// Un archivo de región abierto, con su cabecera en memoria.
struct RegionFile {
    file: File,
    offsets: [u32; ENTRIES],
    /// Sectores que ocupa el archivo.
    sectors: u32,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl RegionFile {
    fn open(path: &Path) -> io::Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let length = file.metadata()?.len() as usize;
        let mut header = vec![0u8; SECTOR_BYTES];
        if length >= SECTOR_BYTES {
            file.seek(SeekFrom::Start(0))?;
            file.read_exact(&mut header)?;
        }
        if length < SECTOR_BYTES * HEADER_SECTORS as usize {
            // Archivo nuevo o con la cabecera cortada: se completa con ceros. Una
            // cabecera cortada pierde sus entradas, pero el archivo sigue usable.
            file.seek(SeekFrom::Start(0))?;
            if length < SECTOR_BYTES {
                file.write_all(&header)?;
            } else {
                file.seek(SeekFrom::Start(SECTOR_BYTES as u64))?;
            }
            file.write_all(&vec![0u8; SECTOR_BYTES])?;
            file.sync_data()?;
        }
        let sectors = (file.metadata()?.len() as usize).div_ceil(SECTOR_BYTES) as u32;
        let mut offsets = [0u32; ENTRIES];
        for (index, entry) in offsets.iter_mut().enumerate() {
            let raw = u32::from_be_bytes(
                header[index * 4..index * 4 + 4]
                    .try_into()
                    .unwrap_or([0; 4]),
            );
            let (start, count) = (raw >> 8, raw & 0xFF);
            // Una entrada que apunta a la cabecera o fuera del archivo es basura.
            if raw != 0 && start >= HEADER_SECTORS && count > 0 && start + count <= sectors {
                *entry = raw;
            } else if raw != 0 {
                eprintln!(
                    "[regiones] {}: entrada {index} inválida ({start}+{count} de {sectors} sectores), se ignora",
                    path.display()
                );
            }
        }
        Ok(Self {
            file,
            offsets,
            sectors,
        })
    }

    /// El registro descomprimido del chunk, o `None` si no está o no se puede leer.
    fn read(&mut self, index: usize) -> io::Result<Option<Vec<u8>>> {
        let Some(compressed) = self.read_compressed(index)? else {
            return Ok(None);
        };
        let mut out = Vec::new();
        match ZlibDecoder::new(&compressed[..]).read_to_end(&mut out) {
            Ok(_) => Ok(Some(out)),
            Err(error) => {
                eprintln!("[regiones] chunk {index}: datos comprimidos rotos ({error}), se ignora");
                Ok(None)
            }
        }
    }

    /// Los datos comprimidos de un registro, ya validado su largo y su compresión.
    fn read_compressed(&mut self, index: usize) -> io::Result<Option<Vec<u8>>> {
        let raw = self.offsets[index];
        if raw == 0 {
            return Ok(None);
        }
        let (start, count) = ((raw >> 8) as u64, (raw & 0xFF) as usize);
        self.file
            .seek(SeekFrom::Start(start * SECTOR_BYTES as u64))?;
        let mut prefix = [0u8; 5];
        if self.file.read_exact(&mut prefix).is_err() {
            eprintln!("[regiones] chunk {index}: registro truncado, se ignora");
            return Ok(None);
        }
        let length = u32::from_be_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
        if length == 0 || length + 4 > count * SECTOR_BYTES || prefix[4] != COMPRESSION_ZLIB {
            eprintln!("[regiones] chunk {index}: cabecera de registro inválida, se ignora");
            return Ok(None);
        }
        let mut data = vec![0u8; length - 1];
        if self.file.read_exact(&mut data).is_err() {
            eprintln!("[regiones] chunk {index}: registro truncado, se ignora");
            return Ok(None);
        }
        Ok(Some(data))
    }

    /// Escribe un registro en sectores libres y después apunta la cabecera a él.
    fn write(&mut self, index: usize, compressed: &[u8]) -> io::Result<()> {
        let needed = (compressed.len() + 5).div_ceil(SECTOR_BYTES);
        if needed > MAX_RECORD_SECTORS {
            return Err(invalid(format!(
                "chunk demasiado grande: {needed} sectores"
            )));
        }
        let start = self.free_run(index, needed as u32);
        let mut record = Vec::with_capacity(needed * SECTOR_BYTES);
        record.extend_from_slice(&((compressed.len() + 1) as u32).to_be_bytes());
        record.push(COMPRESSION_ZLIB);
        record.extend_from_slice(compressed);
        record.resize(needed * SECTOR_BYTES, 0);
        self.file
            .seek(SeekFrom::Start(u64::from(start) * SECTOR_BYTES as u64))?;
        self.file.write_all(&record)?;
        self.file.sync_data()?;
        self.sectors = self.sectors.max(start + needed as u32);

        let entry = start << 8 | needed as u32;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() as u32);
        self.file.seek(SeekFrom::Start(index as u64 * 4))?;
        self.file.write_all(&entry.to_be_bytes())?;
        self.file
            .seek(SeekFrom::Start((SECTOR_BYTES + index * 4) as u64))?;
        self.file.write_all(&stamp.to_be_bytes())?;
        self.file.sync_data()?;
        self.offsets[index] = entry;
        Ok(())
    }

    /// Primer hueco de `needed` sectores que no use ningún chunk, incluido el propio
    /// (su versión vieja tiene que seguir intacta hasta cambiar la cabecera).
    fn free_run(&self, _index: usize, needed: u32) -> u32 {
        let mut used = vec![false; self.sectors as usize];
        for &raw in &self.offsets {
            if raw != 0 {
                for sector in (raw >> 8)..(raw >> 8) + (raw & 0xFF) {
                    if let Some(slot) = used.get_mut(sector as usize) {
                        *slot = true;
                    }
                }
            }
        }
        let mut run = 0;
        for sector in HEADER_SECTORS..self.sectors {
            if used[sector as usize] {
                run = 0;
            } else {
                run += 1;
                if run == needed {
                    return sector + 1 - needed;
                }
            }
        }
        // Al final del archivo, aprovechando los sectores libres que ya haya allí.
        self.sectors - run
    }

    /// Índices de los chunks guardados.
    fn present(&self) -> impl Iterator<Item = usize> + '_ {
        (0..ENTRIES).filter(|&index| self.offsets[index] != 0)
    }
}

/// Almacén de chunks en un directorio de regiones (`region/`, `DIM-1/region`...).
pub struct RegionStore {
    dir: PathBuf,
    regions: Mutex<HashMap<(i32, i32), RegionFile>>,
}

impl RegionStore {
    /// Usa (y crea si falta) el directorio de regiones.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            regions: Mutex::new(HashMap::new()),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn region_path(&self, region: (i32, i32)) -> PathBuf {
        self.dir.join(format!("r.{}.{}.rgn", region.0, region.1))
    }

    /// Ejecuta `action` con la región abierta (abriéndola si hace falta).
    fn with_region<T>(
        &self,
        region: (i32, i32),
        action: impl FnOnce(&mut RegionFile) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut regions = self.regions.lock().unwrap_or_else(PoisonError::into_inner);
        if !regions.contains_key(&region) {
            if regions.len() >= MAX_OPEN_REGIONS {
                regions.clear();
            }
            regions.insert(region, RegionFile::open(&self.region_path(region))?);
        }
        let file = regions
            .get_mut(&region)
            .expect("la región se acaba de abrir");
        action(file)
    }

    /// Regiones que hay en el directorio, por su nombre `r.<rx>.<rz>.rgn`.
    pub(super) fn region_files(dir: &Path) -> io::Result<Vec<(i32, i32)>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            let name = entry?.file_name();
            let name = name.to_string_lossy();
            let Some(inner) = name
                .strip_prefix("r.")
                .and_then(|rest| rest.strip_suffix(".rgn"))
            else {
                continue;
            };
            if let Some((x, z)) = inner.split_once('.') {
                if let (Ok(x), Ok(z)) = (x.parse(), z.parse()) {
                    out.push((x, z));
                }
            }
        }
        out.sort_unstable();
        Ok(out)
    }
}

impl std::fmt::Debug for RegionStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RegionStore")
            .field("dir", &self.dir)
            .finish()
    }
}

fn region_of(chunk: (i32, i32)) -> ((i32, i32), usize) {
    let region = (chunk.0.div_euclid(32), chunk.1.div_euclid(32));
    let index = chunk.0.rem_euclid(32) as usize + chunk.1.rem_euclid(32) as usize * 32;
    (region, index)
}

impl ChunkStore for RegionStore {
    fn load(&self, chunk: (i32, i32)) -> io::Result<Option<StoredChunk>> {
        let (region, index) = region_of(chunk);
        let Some(raw) = self.with_region(region, |file| file.read(index))? else {
            return Ok(None);
        };
        match decode(&raw) {
            Ok(stored) => Ok(Some(stored)),
            Err(error) => {
                eprintln!("[regiones] chunk {chunk:?} ilegible ({error}), se regenera");
                Ok(None)
            }
        }
    }

    fn save(&self, chunk: (i32, i32), data: &StoredChunk) -> io::Result<()> {
        let (region, index) = region_of(chunk);
        self.with_region(region, |file| {
            let mut merged;
            let mut record = data;
            if data.terrain.is_none() {
                // Solo cambian las ediciones: el terreno de antes se conserva.
                if let Some(old) = file.read(index)?.and_then(|raw| decode(&raw).ok()) {
                    merged = data.clone();
                    merged.terrain = old.terrain;
                    record = &merged;
                }
            }
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(&encode(record))?;
            let compressed = encoder.finish()?;
            file.write(index, &compressed)
        })
    }

    fn all_edits(&self) -> io::Result<Vec<ChunkEdits>> {
        let mut out = Vec::new();
        for region in Self::region_files(&self.dir)? {
            self.with_region(region, |file| {
                let present: Vec<usize> = file.present().collect();
                for index in present {
                    let Some(compressed) = file.read_compressed(index)? else {
                        continue;
                    };
                    let chunk = (
                        region.0 * 32 + (index % 32) as i32,
                        region.1 * 32 + (index / 32) as i32,
                    );
                    match decode_edits(&mut ZlibDecoder::new(&compressed[..])) {
                        Ok(edits) if !edits.is_empty() => out.push((chunk, edits)),
                        Ok(_) => {}
                        Err(error) => {
                            eprintln!(
                                "[regiones] ediciones de {chunk:?} ilegibles ({error}), se ignoran"
                            )
                        }
                    }
                }
                Ok(())
            })?;
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Contenido del registro
// ---------------------------------------------------------------------------

/// Registro sin comprimir de un chunk.
pub fn encode(chunk: &StoredChunk) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(RECORD_VERSION);
    let mut flags = 0;
    if let Some(terrain) = &chunk.terrain {
        flags |= FLAG_TERRAIN;
        if terrain.decorated {
            flags |= FLAG_DECORATED;
        }
    }
    out.push(flags);
    out.extend_from_slice(&(chunk.edits.len() as u32).to_be_bytes());
    for &(index, state) in &chunk.edits {
        out.extend_from_slice(&(index as u32).to_be_bytes());
        out.extend_from_slice(&state.to_be_bytes());
    }
    if let Some(terrain) = &chunk.terrain {
        for biome in &terrain.biomes {
            out.extend_from_slice(&(biome.len() as u16).to_be_bytes());
            out.extend_from_slice(biome.as_bytes());
        }
        let sections = terrain.block_states.len() / SECTION_CELLS;
        out.push(sections as u8);
        for section in terrain.block_states.chunks(SECTION_CELLS) {
            encode_section(&mut out, section);
        }
    }
    out
}

/// Paleta en orden de aparición y los índices en `u64` (sin cruzar de uno a otro).
fn encode_section(out: &mut Vec<u8>, cells: &[u16]) {
    let mut palette: Vec<u16> = Vec::new();
    let mut lookup: HashMap<u16, u16> = HashMap::new();
    let indices: Vec<u16> = cells
        .iter()
        .map(|&state| {
            *lookup.entry(state).or_insert_with(|| {
                palette.push(state);
                (palette.len() - 1) as u16
            })
        })
        .collect();
    out.extend_from_slice(&(palette.len() as u16).to_be_bytes());
    for state in &palette {
        out.extend_from_slice(&state.to_be_bytes());
    }
    if palette.len() <= 1 {
        return;
    }
    let bits = bits_for(palette.len());
    let per_word = 64 / bits;
    for group in indices.chunks(per_word as usize) {
        let mut word = 0u64;
        for (slot, &index) in group.iter().enumerate() {
            word |= u64::from(index) << (slot as u32 * bits);
        }
        out.extend_from_slice(&word.to_be_bytes());
    }
}

/// Bits por índice de una paleta de `len` entradas (al menos uno).
fn bits_for(len: usize) -> u32 {
    (usize::BITS - (len - 1).leading_zeros()).max(1)
}

/// Lector de un registro, con errores en vez de pánicos.
struct Cursor<'a, R: Read> {
    reader: &'a mut R,
}

impl<R: Read> Cursor<'_, R> {
    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut buffer = [0u8; N];
        self.reader.read_exact(&mut buffer)?;
        Ok(buffer)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }
    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_be_bytes(self.bytes()?))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_be_bytes(self.bytes()?))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_be_bytes(self.bytes()?))
    }
}

/// Versión, banderas y ediciones: el principio de todo registro.
fn read_head<R: Read>(cursor: &mut Cursor<'_, R>) -> io::Result<(u8, Vec<(usize, i32)>)> {
    let version = cursor.u8()?;
    if version != RECORD_VERSION {
        return Err(invalid(format!(
            "versión de registro desconocida: {version}"
        )));
    }
    let flags = cursor.u8()?;
    let count = cursor.u32()? as usize;
    if count > 24 * SECTION_CELLS * 2 {
        return Err(invalid("demasiadas ediciones"));
    }
    let mut edits = Vec::with_capacity(count);
    for _ in 0..count {
        let index = cursor.u32()? as usize;
        let state = cursor.u32()? as i32;
        edits.push((index, state));
    }
    Ok((flags, edits))
}

/// Solo las ediciones, sin leer el terreno.
fn decode_edits<R: Read>(reader: &mut R) -> io::Result<Vec<(usize, i32)>> {
    read_head(&mut Cursor { reader }).map(|(_, edits)| edits)
}

/// Un registro completo.
pub fn decode(raw: &[u8]) -> io::Result<StoredChunk> {
    let mut reader = raw;
    let mut cursor = Cursor {
        reader: &mut reader,
    };
    let (flags, edits) = read_head(&mut cursor)?;
    if flags & FLAG_TERRAIN == 0 {
        return Ok(StoredChunk {
            terrain: None,
            edits,
        });
    }
    let mut biomes: [String; 16] = std::array::from_fn(|_| String::new());
    for biome in &mut biomes {
        let length = cursor.u16()? as usize;
        let mut bytes = vec![0u8; length];
        cursor.reader.read_exact(&mut bytes)?;
        *biome = String::from_utf8(bytes).map_err(|_| invalid("bioma no es UTF-8"))?;
    }
    let sections = cursor.u8()? as usize;
    let mut block_states = Vec::with_capacity(sections * SECTION_CELLS);
    for _ in 0..sections {
        let size = cursor.u16()? as usize;
        if size == 0 || size > SECTION_CELLS {
            return Err(invalid("paleta de sección inválida"));
        }
        let mut palette = Vec::with_capacity(size);
        for _ in 0..size {
            palette.push(cursor.u16()?);
        }
        if size == 1 {
            block_states.extend(std::iter::repeat_n(palette[0], SECTION_CELLS));
            continue;
        }
        let bits = bits_for(size);
        let per_word = (64 / bits) as usize;
        let mask = (1u64 << bits) - 1;
        let mut left = SECTION_CELLS;
        while left > 0 {
            let word = cursor.u64()?;
            for slot in 0..per_word.min(left) {
                let index = ((word >> (slot as u32 * bits)) & mask) as usize;
                let state = *palette
                    .get(index)
                    .ok_or_else(|| invalid("índice fuera de la paleta"))?;
                block_states.push(state);
            }
            left -= per_word.min(left);
        }
    }
    Ok(StoredChunk {
        terrain: Some(StoredTerrain {
            block_states,
            biomes,
            decorated: flags & FLAG_DECORATED != 0,
        }),
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("mc-regions-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    fn sample(seed: u16, decorated: bool) -> StoredChunk {
        let block_states = (0..24 * SECTION_CELLS)
            .map(|index| match index / SECTION_CELLS {
                0 => 88,
                1..=5 => ((index as u16).wrapping_mul(seed) % 37) + 1,
                _ => 0,
            })
            .collect();
        StoredChunk {
            terrain: Some(StoredTerrain {
                block_states,
                biomes: std::array::from_fn(|cell| format!("minecraft:biome_{}", cell % 3)),
                decorated,
            }),
            edits: vec![(5, 1), (70_000, 33_774)],
        }
    }

    #[test]
    fn un_registro_va_y_vuelve_igual() {
        let chunk = sample(7, true);
        assert_eq!(decode(&encode(&chunk)).expect("decodifica"), chunk);
        let edits_only = StoredChunk {
            terrain: None,
            edits: vec![(1, 2)],
        };
        assert_eq!(
            decode(&encode(&edits_only)).expect("decodifica"),
            edits_only
        );
    }

    #[test]
    fn guarda_y_lee_chunks_de_varias_regiones() {
        let dir = temp_dir("ida-vuelta");
        let store = RegionStore::open(&dir).expect("abre");
        let a = sample(3, false);
        let b = sample(11, true);
        store.save((0, 0), &a).expect("guarda");
        store.save((-33, 40), &b).expect("guarda");
        // Reescribir un chunk no pisa a los demás.
        let a2 = sample(5, true);
        store.save((0, 0), &a2).expect("reescribe");
        drop(store);

        let store = RegionStore::open(&dir).expect("reabre");
        assert_eq!(store.load((0, 0)).expect("lee"), Some(a2));
        assert_eq!(store.load((-33, 40)).expect("lee"), Some(b));
        assert_eq!(store.load((1, 0)).expect("lee"), None);
        let mut edits = store.all_edits().expect("ediciones");
        edits.sort();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].0, (-33, 40));
        assert_eq!(edits[1].1, vec![(5, 1), (70_000, 33_774)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn guardar_solo_ediciones_conserva_el_terreno() {
        let dir = temp_dir("solo-ediciones");
        let store = RegionStore::open(&dir).expect("abre");
        let full = sample(9, true);
        store.save((2, 2), &full).expect("guarda");
        let edits = StoredChunk {
            terrain: None,
            edits: vec![(42, 7)],
        };
        store.save((2, 2), &edits).expect("guarda ediciones");
        let loaded = store.load((2, 2)).expect("lee").expect("existe");
        assert_eq!(loaded.terrain, full.terrain);
        assert_eq!(loaded.edits, vec![(42, 7)]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn una_region_truncada_o_corrupta_no_tumba_la_carga() {
        let dir = temp_dir("corrupta");
        let store = RegionStore::open(&dir).expect("abre");
        store.save((0, 0), &sample(3, false)).expect("guarda");
        store.save((1, 0), &sample(4, false)).expect("guarda");
        let path = store.region_path((0, 0));
        drop(store);

        // Datos basura en medio del primer registro: zlib falla y se ignora.
        let mut bytes = fs::read(&path).expect("lee");
        let first =
            (u32::from_be_bytes(bytes[0..4].try_into().unwrap()) >> 8) as usize * SECTOR_BYTES;
        for byte in &mut bytes[first + 10..first + 200] {
            *byte = 0xAB;
        }
        fs::write(&path, &bytes).expect("escribe");
        let store = RegionStore::open(&dir).expect("reabre");
        assert_eq!(store.load((0, 0)).expect("no falla"), None);
        assert!(
            store.load((1, 0)).expect("no falla").is_some(),
            "el otro chunk sigue bien"
        );
        drop(store);

        // Archivo cortado: las entradas que salen del archivo se ignoran.
        fs::write(&path, &bytes[..SECTOR_BYTES * 2 + 100]).expect("trunca");
        let store = RegionStore::open(&dir).expect("reabre truncado");
        assert_eq!(store.load((0, 0)).expect("no falla"), None);
        assert_eq!(store.load((1, 0)).expect("no falla"), None);
        // Y se puede seguir guardando en él.
        store
            .save((1, 0), &sample(8, true))
            .expect("guarda tras el corte");
        assert_eq!(store.load((1, 0)).expect("lee"), Some(sample(8, true)));
        drop(store);

        // Cabecera cortada: el archivo se completa y queda vacío pero usable.
        fs::write(&path, &bytes[..100]).expect("trunca cabecera");
        let store = RegionStore::open(&dir).expect("reabre");
        assert_eq!(store.load((1, 0)).expect("no falla"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reescribir_no_pisa_la_version_anterior_antes_de_la_cabecera() {
        let dir = temp_dir("sin-pisar");
        let store = RegionStore::open(&dir).expect("abre");
        store.save((0, 0), &sample(3, false)).expect("guarda");
        let first = store
            .with_region((0, 0), |file| Ok(file.offsets[0]))
            .expect("cabecera");
        store.save((0, 0), &sample(5, false)).expect("reescribe");
        let second = store
            .with_region((0, 0), |file| Ok(file.offsets[0]))
            .expect("cabecera");
        assert_ne!(
            first >> 8,
            second >> 8,
            "el registro nuevo va a otros sectores"
        );
        // La tercera escritura reutiliza el hueco que dejó la primera.
        store.save((0, 0), &sample(7, false)).expect("reescribe");
        let third = store
            .with_region((0, 0), |file| Ok(file.offsets[0]))
            .expect("cabecera");
        assert_eq!(third >> 8, first >> 8);
        let _ = fs::remove_dir_all(&dir);
    }
}
