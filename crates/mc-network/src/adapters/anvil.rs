//! Exportación del terreno de Crate a regiones Anvil (`r.<x>.<z>.mca`), el formato de
//! Java 26.3 que abre el servidor oficial.
//!
//! Es una salida: Crate sigue guardando y leyendo sus `.rgn`. Cada región exportada
//! mantiene los chunks que el `.mca` ya tenía y que Crate no conoce, y si el `.mca`
//! existente no se puede leer no se sobrescribe.
//!
//! Supuestos del terreno de Crate: los biomas son una celda 4×4 por columna (16
//! valores, índice `qz·4 + qx`), que se repite en todas las secciones; no hay luz ni
//! mapas de altura, y Java los recalcula al cargar.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

use super::atomic_file;
use super::level_dat::DATA_VERSION;
use super::nbt_file::{self, Tag};
use crate::domain::block_state;
use crate::domain::dimensions::Dimension;
use crate::ports::{ChunkStore, StoredChunk};

const SECTOR: usize = 4096;
const SECTION_CELLS: usize = 4096;
const SECTION_BLOCKS: usize = 24;
const HEADER_SECTORS: usize = 2;
/// Máximo de sectores que admite una entrada de Anvil (255 × 4096 bytes).
const MAX_SECTORS: usize = 255;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn bits_for(distinct: usize, minimum: u32) -> u32 {
    let needed = usize::BITS - (distinct.max(2) - 1).leading_zeros();
    needed.max(minimum)
}

/// Empaqueta índices sin cruzar entre `u64`, como lo lee Java desde 1.16.
fn pack(indices: &[usize], bits: u32) -> Vec<i64> {
    let per_long = (64 / bits) as usize;
    let mut longs = vec![0u64; indices.len().div_ceil(per_long)];
    for (i, index) in indices.iter().enumerate() {
        longs[i / per_long] |= (*index as u64) << ((i % per_long) as u32 * bits);
    }
    longs.into_iter().map(|value| value as i64).collect()
}

fn block_states_tag(cells: &[i32]) -> io::Result<Tag> {
    let mut palette: Vec<i32> = Vec::new();
    let mut position = HashMap::new();
    let mut indices = Vec::with_capacity(cells.len());
    for &state in cells {
        let index = *position.entry(state).or_insert_with(|| {
            palette.push(state);
            palette.len() - 1
        });
        indices.push(index);
    }
    let mut entries = Vec::with_capacity(palette.len());
    for state in &palette {
        let block = block_state::block(*state).ok_or_else(|| invalid(format!("estado {state} sin bloque")))?;
        let mut entry = vec![("Name".into(), Tag::String(format!("minecraft:{}", block.name)))];
        let properties: Vec<(String, Tag)> = block
            .props
            .iter()
            .filter_map(|prop| {
                block_state::get(*state, prop.name).map(|value| (prop.name.to_owned(), Tag::String(value.into())))
            })
            .collect();
        if !properties.is_empty() {
            entry.push(("Properties".into(), Tag::Compound(properties)));
        }
        entries.push(Tag::Compound(entry));
    }
    let mut out = vec![("palette".into(), Tag::List(entries))];
    if palette.len() > 1 {
        let bits = bits_for(palette.len(), 4);
        out.push(("data".into(), Tag::LongArray(pack(&indices, bits))));
    }
    Ok(Tag::Compound(out))
}

fn biomes_tag(column: &[String; 16]) -> Tag {
    let mut palette: Vec<&str> = Vec::new();
    let mut position = HashMap::new();
    let mut cells = [0usize; 64];
    for (index, cell) in cells.iter_mut().enumerate() {
        let column_cell = index & 15;
        let name = column[column_cell].as_str();
        *cell = *position.entry(name).or_insert_with(|| {
            palette.push(name);
            palette.len() - 1
        });
    }
    let mut out = vec![(
        "palette".into(),
        Tag::List(palette.iter().map(|name| Tag::String((*name).into())).collect()),
    )];
    if palette.len() > 1 {
        let bits = bits_for(palette.len(), 1);
        out.push(("data".into(), Tag::LongArray(pack(&cells, bits))));
    }
    Tag::Compound(out)
}

fn chunk_tag(chunk: (i32, i32), dimension: Dimension, cells: &[i32], column: &[String; 16]) -> io::Result<Tag> {
    if cells.len() != SECTION_BLOCKS * SECTION_CELLS {
        return Err(invalid(format!(
            "el chunk {chunk:?} tiene {} celdas; se esperan {}",
            cells.len(),
            SECTION_BLOCKS * SECTION_CELLS
        )));
    }
    let base = dimension.min_y().div_euclid(16);
    let mut sections = Vec::with_capacity(SECTION_BLOCKS);
    for (index, section) in cells.chunks(SECTION_CELLS).enumerate() {
        let y = base + index as i32;
        let y = i8::try_from(y).map_err(|_| invalid("sección fuera de rango"))?;
        sections.push(Tag::Compound(vec![
            ("Y".into(), Tag::Byte(y)),
            ("block_states".into(), block_states_tag(section)?),
            ("biomes".into(), biomes_tag(column)),
        ]));
    }
    Ok(Tag::Compound(vec![
        ("DataVersion".into(), Tag::Int(DATA_VERSION)),
        ("xPos".into(), Tag::Int(chunk.0)),
        ("yPos".into(), Tag::Int(base)),
        ("zPos".into(), Tag::Int(chunk.1)),
        ("Status".into(), Tag::String("minecraft:full".into())),
        ("LastUpdate".into(), Tag::Long(0)),
        ("InhabitedTime".into(), Tag::Long(0)),
        ("isLightOn".into(), Tag::Byte(0)),
        ("sections".into(), Tag::List(sections)),
        ("block_entities".into(), Tag::List(vec![])),
        ("block_ticks".into(), Tag::List(vec![])),
        ("fluid_ticks".into(), Tag::List(vec![])),
        (
            "structures".into(),
            Tag::Compound(vec![
                ("starts".into(), Tag::Compound(vec![])),
                ("References".into(), Tag::Compound(vec![])),
            ]),
        ),
    ]))
}

fn zlib(raw: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(raw)?;
    encoder.finish()
}

/// Lo que ya hay en un `.mca`: por cada índice, su marca de tiempo y su carga
/// (compresión + datos). Un archivo ilegible es un error: no se reemplaza.
type Entries = Vec<Option<(u32, Vec<u8>)>>;

fn read_entries(path: &Path) -> io::Result<Entries> {
    let mut entries: Entries = vec![None; 1024];
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(entries),
        Err(error) => return Err(error),
    };
    if bytes.len() < SECTOR * HEADER_SECTORS {
        return Err(invalid(format!("{}: cabecera truncada", path.display())));
    }
    for (index, entry) in entries.iter_mut().enumerate() {
        let at = index * 4;
        let location = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap_or([0; 4]));
        if location == 0 {
            continue;
        }
        let offset = (location >> 8) as usize * SECTOR;
        let sectors = (location & 0xff) as usize;
        let stamp_at = SECTOR + at;
        let stamp = u32::from_be_bytes(bytes[stamp_at..stamp_at + 4].try_into().unwrap_or([0; 4]));
        let header = bytes
            .get(offset..offset + 4)
            .ok_or_else(|| invalid(format!("{}: entrada {index} fuera del archivo", path.display())))?;
        let length = u32::from_be_bytes(header.try_into().unwrap_or([0; 4])) as usize;
        if length == 0 || length > sectors * SECTOR || offset + 4 + length > bytes.len() {
            return Err(invalid(format!("{}: entrada {index} dañada", path.display())));
        }
        *entry = Some((stamp, bytes[offset + 4..offset + 4 + length].to_vec()));
    }
    Ok(entries)
}

fn encode_region(entries: &Entries) -> io::Result<Vec<u8>> {
    let mut header = vec![0u8; SECTOR * HEADER_SECTORS];
    let mut body: Vec<u8> = Vec::new();
    let mut next_sector = HEADER_SECTORS;
    for (index, entry) in entries.iter().enumerate() {
        let Some((stamp, payload)) = entry else { continue };
        let sectors = (4 + payload.len()).div_ceil(SECTOR);
        if sectors > MAX_SECTORS {
            return Err(invalid(format!("chunk {index} demasiado grande para Anvil")));
        }
        let location = ((next_sector as u32) << 8) | sectors as u32;
        header[index * 4..index * 4 + 4].copy_from_slice(&location.to_be_bytes());
        header[SECTOR + index * 4..SECTOR + index * 4 + 4].copy_from_slice(&stamp.to_be_bytes());
        let mut record = Vec::with_capacity(sectors * SECTOR);
        record.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        record.extend_from_slice(payload);
        record.resize(sectors * SECTOR, 0);
        body.extend_from_slice(&record);
        next_sector += sectors;
    }
    let mut out = header;
    out.extend_from_slice(&body);
    Ok(out)
}

fn now_seconds() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as u32)
}

/// Exporta a `dir/r.<rx>.<rz>.mca` los chunks de `region` que tengan terreno guardado.
/// Devuelve cuántos chunks de Crate se escribieron.
pub fn export_region(
    store: &dyn ChunkStore,
    dimension: Dimension,
    region: (i32, i32),
    dir: &Path,
) -> io::Result<usize> {
    let path = dir.join(format!("r.{}.{}.mca", region.0, region.1));
    let mut entries = read_entries(&path)?;
    let stamp = now_seconds();
    let mut written = 0;
    for dz in 0..32 {
        for dx in 0..32 {
            let chunk = (region.0 * 32 + dx, region.1 * 32 + dz);
            let Some(StoredChunk { terrain: Some(terrain), edits }) = store.load(chunk)? else {
                continue;
            };
            let mut cells: Vec<i32> = terrain.block_states.iter().map(|state| i32::from(*state)).collect();
            for (index, state) in edits {
                let slot = cells
                    .get_mut(index)
                    .ok_or_else(|| invalid(format!("edición fuera del chunk {chunk:?}")))?;
                *slot = state;
            }
            let tag = chunk_tag(chunk, dimension, &cells, &terrain.biomes)?;
            let raw = nbt_file::to_bytes(&tag)?;
            let mut payload = vec![2u8];
            payload.extend(zlib(&raw)?);
            entries[(dz * 32 + dx) as usize] = Some((stamp, payload));
            written += 1;
        }
    }
    if written == 0 {
        return Ok(0);
    }
    std::fs::create_dir_all(dir)?;
    atomic_file::write_bytes(&path, &encode_region(&entries)?)?;
    Ok(written)
}

/// Regiones (`rx`, `rz`) que contienen estos chunks.
pub fn regions_of(chunks: impl IntoIterator<Item = (i32, i32)>) -> BTreeSet<(i32, i32)> {
    chunks
        .into_iter()
        .map(|(x, z)| (x.div_euclid(32), z.div_euclid(32)))
        .collect()
}

/// Lee un `.mca` completo y devuelve sus chunks como NBT. Sirve para comprobar lo que
/// se exportó, incluido lo que devuelve el servidor oficial tras guardar.
pub fn read_region_chunks(path: &Path) -> io::Result<Vec<((i32, i32), Tag)>> {
    let mut out = Vec::new();
    for entry in read_entries(path)? {
        let Some((_, payload)) = entry else { continue };
        let (compression, body) = payload
            .split_first()
            .ok_or_else(|| invalid("entrada vacía"))?;
        if *compression != 2 {
            return Err(invalid(format!("compresión {compression} no soportada")));
        }
        let mut raw = Vec::new();
        ZlibDecoder::new(body).read_to_end(&mut raw)?;
        let tag = nbt_file::from_bytes(&raw)?;
        let x = tag.get("xPos").and_then(Tag::as_int).unwrap_or(0);
        let z = tag.get("zPos").and_then(Tag::as_int).unwrap_or(0);
        out.push(((x, z), tag));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::region_file::RegionStore;
    use crate::ports::StoredTerrain;

    fn stone_column_chunk() -> StoredChunk {
        let stone = block_state::default_state("stone") as u16;
        let air = block_state::default_state("air") as u16;
        let mut block_states = vec![air; SECTION_BLOCKS * SECTION_CELLS];
        block_states[0] = stone;
        StoredChunk {
            terrain: Some(StoredTerrain {
                block_states,
                biomes: std::array::from_fn(|_| "minecraft:plains".to_owned()),
                decorated: true,
            }),
            edits: vec![(1, stone as i32)],
        }
    }

    #[test]
    fn exports_a_region_that_reads_back_with_the_same_blocks() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-anvil-{}", std::process::id()));
        let store_dir = dir.join("rgn");
        let out_dir = dir.join("mca");
        let store = RegionStore::open(&store_dir)?;
        store.save((0, 0), &stone_column_chunk())?;
        assert_eq!(export_region(&store, Dimension::Overworld, (0, 0), &out_dir)?, 1);
        let chunks = read_region_chunks(&out_dir.join("r.0.0.mca"))?;
        assert_eq!(chunks.len(), 1);
        let (position, tag) = &chunks[0];
        assert_eq!(*position, (0, 0));
        let sections = tag.get("sections").and_then(Tag::as_list).expect("secciones");
        assert_eq!(sections.len(), SECTION_BLOCKS);
        let first = sections[0].get("block_states").expect("estados");
        let palette = first.get("palette").and_then(Tag::as_list).expect("paleta");
        let names: Vec<&str> = palette
            .iter()
            .filter_map(|entry| entry.get("Name").and_then(Tag::as_str))
            .collect();
        assert!(names.contains(&"minecraft:stone"), "{names:?}");
        assert!(names.contains(&"minecraft:air"), "{names:?}");
        assert_eq!(sections[0].get("Y").and_then(Tag::as_int), Some(-4));
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn keeps_chunks_of_an_existing_region_that_crate_does_not_know() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-anvil-keep-{}", std::process::id()));
        let store_dir = dir.join("rgn");
        let out_dir = dir.join("mca");
        let store = RegionStore::open(&store_dir)?;
        store.save((0, 0), &stone_column_chunk())?;
        export_region(&store, Dimension::Overworld, (0, 0), &out_dir)?;
        let other = RegionStore::open(dir.join("otro"))?;
        other.save((3, 4), &stone_column_chunk())?;
        export_region(&other, Dimension::Overworld, (0, 0), &out_dir)?;
        let positions: Vec<(i32, i32)> = read_region_chunks(&out_dir.join("r.0.0.mca"))?
            .into_iter()
            .map(|(position, _)| position)
            .collect();
        assert!(positions.contains(&(0, 0)) && positions.contains(&(3, 4)), "{positions:?}");
        std::fs::remove_dir_all(dir)
    }

    /// Comprobación manual con el servidor oficial: escribe un chunk de piedra en el
    /// mundo indicado por `CRATE_ANVIL_CHECK_WORLD` (la carpeta `world` de una copia).
    #[test]
    #[ignore]
    fn writes_a_stone_chunk_for_the_official_check() -> io::Result<()> {
        let Some(world) = std::env::var_os("CRATE_ANVIL_CHECK_WORLD") else {
            return Ok(());
        };
        let world = std::path::PathBuf::from(world);
        let region_dir = crate::adapters::dimension_worlds::region_dir(&world, Dimension::Overworld);
        let store = RegionStore::open(&region_dir)?;
        store.save((0, 0), &stone_column_chunk())?;
        export_region(&store, Dimension::Overworld, (0, 0), &region_dir)?;
        Ok(())
    }

    #[test]
    fn refuses_to_replace_a_damaged_region() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-anvil-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("r.0.0.mca"), b"roto")?;
        let store = RegionStore::open(dir.join("rgn"))?;
        store.save((0, 0), &stone_column_chunk())?;
        assert!(export_region(&store, Dimension::Overworld, (0, 0), &dir).is_err());
        assert_eq!(std::fs::read(dir.join("r.0.0.mca"))?, b"roto");
        std::fs::remove_dir_all(dir)
    }
}
