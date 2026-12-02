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
include!("region_file/encode_section_to_reescribir_no_pisa_la.rs");
