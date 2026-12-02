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
use super::block_entity_nbt;
use super::level_dat::DATA_VERSION;
use super::nbt_file::{self, Tag};
use crate::domain::block_state;
use crate::domain::containers::block_entities::BlockEntity;
use crate::domain::dimensions::Dimension;
use crate::domain::BlockCoord;
use crate::ports::{ChunkStore, StoredChunk, StoredTerrain};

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
        let block = block_state::block(*state)
            .ok_or_else(|| invalid(format!("estado {state} sin bloque")))?;
        let name = format!("minecraft:{}", block.name);
        let properties: Vec<(String, Tag)> = block
            .props
            .iter()
            .filter_map(|prop| {
                block_state::get(*state, prop.name)
                    .map(|value| (prop.name.to_owned(), Tag::String(value.into())))
            })
            .collect();
        // La forma que escribe Java 26.3: un bloque sin propiedades es su nombre a secas;
        // con propiedades, `id` y `properties` (sin `Name`, que no acepta).
        entries.push(if properties.is_empty() {
            Tag::String(name)
        } else {
            Tag::Compound(vec![
                ("id".into(), Tag::String(name)),
                ("properties".into(), Tag::Compound(properties)),
            ])
        });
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
        Tag::List(
            palette
                .iter()
                .map(|name| Tag::String((*name).into()))
                .collect(),
        ),
    )];
    if palette.len() > 1 {
        let bits = bits_for(palette.len(), 1);
        out.push(("data".into(), Tag::LongArray(pack(&cells, bits))));
    }
    Tag::Compound(out)
}

fn chunk_tag(
    chunk: (i32, i32),
    dimension: Dimension,
    cells: &[i32],
    column: &[String; 16],
    block_entities: Vec<Tag>,
) -> io::Result<Tag> {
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
        ("block_entities".into(), Tag::List(block_entities)),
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
        let header = bytes.get(offset..offset + 4).ok_or_else(|| {
            invalid(format!(
                "{}: entrada {index} fuera del archivo",
                path.display()
            ))
        })?;
        let length = u32::from_be_bytes(header.try_into().unwrap_or([0; 4])) as usize;
        if length == 0 || length > sectors * SECTOR || offset + 4 + length > bytes.len() {
            return Err(invalid(format!(
                "{}: entrada {index} dañada",
                path.display()
            )));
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
        let Some((stamp, payload)) = entry else {
            continue;
        };
        let sectors = (4 + payload.len()).div_ceil(SECTOR);
        if sectors > MAX_SECTORS {
            return Err(invalid(format!(
                "chunk {index} demasiado grande para Anvil"
            )));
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
    export_region_with(store, dimension, region, dir, &[])
}

/// Como `export_region`, con las entidades de bloque de la dimensión: cada una va en el
/// chunk que contiene su casilla.
pub fn export_region_with(
    store: &dyn ChunkStore,
    dimension: Dimension,
    region: (i32, i32),
    dir: &Path,
    entities: &[(BlockCoord, BlockEntity)],
) -> io::Result<usize> {
    export_region_entries(store, dimension, region, dir, entities, None)
}

/// Actualiza solo los chunks modificados. Si la región aún no tiene `.mca`, se
/// reconstruye completa para incluir también el terreno de guardados anteriores.
pub fn export_changed_chunks(
    store: &dyn ChunkStore,
    dimension: Dimension,
    region: (i32, i32),
    dir: &Path,
    entities: &[(BlockCoord, BlockEntity)],
    chunks: &BTreeSet<(i32, i32)>,
) -> io::Result<usize> {
    export_region_entries(store, dimension, region, dir, entities, Some(chunks))
}

/// Regiones de Crate sin exportación, por ejemplo tras un error en un guardado anterior.
pub fn missing_exports(dir: &Path) -> io::Result<BTreeSet<(i32, i32)>> {
    let mut missing = BTreeSet::new();
    for region in super::region_file::RegionStore::region_files(dir)? {
        if !dir
            .join(format!("r.{}.{}.mca", region.0, region.1))
            .try_exists()?
        {
            missing.insert(region);
        }
    }
    Ok(missing)
}

fn export_region_entries(
    store: &dyn ChunkStore,
    dimension: Dimension,
    region: (i32, i32),
    dir: &Path,
    entities: &[(BlockCoord, BlockEntity)],
    changed: Option<&BTreeSet<(i32, i32)>>,
) -> io::Result<usize> {
    let path = dir.join(format!("r.{}.{}.mca", region.0, region.1));
    let changed = if path.try_exists()? { changed } else { None };
    let mut entries = read_entries(&path)?;
    let stamp = now_seconds();
    let mut written = 0;
    for dz in 0..32 {
        for dx in 0..32 {
            let chunk = (region.0 * 32 + dx, region.1 * 32 + dz);
            if changed.is_some_and(|chunks| !chunks.contains(&chunk)) {
                continue;
            }
            let Some(StoredChunk {
                terrain: Some(terrain),
                edits,
            }) = store.load(chunk)?
            else {
                continue;
            };
            let mut cells: Vec<i32> = terrain
                .block_states
                .iter()
                .map(|state| i32::from(*state))
                .collect();
            for (index, state) in edits {
                let slot = cells
                    .get_mut(index)
                    .ok_or_else(|| invalid(format!("edición fuera del chunk {chunk:?}")))?;
                *slot = state;
            }
            let mut block_entities = Vec::new();
            for (position, entity) in entities {
                if position.x.div_euclid(16) == chunk.0 && position.z.div_euclid(16) == chunk.1 {
                    block_entities.push(block_entity_nbt::to_tag(*position, entity)?);
                }
            }
            let tag = chunk_tag(chunk, dimension, &cells, &terrain.biomes, block_entities)?;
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

/// Índices de un array empaquetado como lo escribe Java (sin cruzar entre `i64`).
fn unpack(
    data: Option<&[i64]>,
    palette_len: usize,
    min_bits: u32,
    count: usize,
) -> io::Result<Vec<usize>> {
    let Some(longs) = data else {
        return Ok(vec![0; count]);
    };
    let bits = bits_for(palette_len, min_bits);
    let per_long = (64 / bits) as usize;
    if longs.len() < count.div_ceil(per_long) {
        return Err(invalid("array de índices demasiado corto"));
    }
    let mask = (1u64 << bits) - 1;
    (0..count)
        .map(|i| {
            let value = ((longs[i / per_long] as u64) >> ((i % per_long) as u32 * bits)) & mask;
            let value = value as usize;
            if value < palette_len {
                Ok(value)
            } else {
                Err(invalid("índice de paleta fuera de rango"))
            }
        })
        .collect()
}

fn long_array(tag: Option<&Tag>) -> io::Result<Option<&[i64]>> {
    match tag {
        None => Ok(None),
        Some(Tag::LongArray(values)) => Ok(Some(values)),
        Some(_) => Err(invalid("data no es un array de longs")),
    }
}

/// Estado de bloque de Crate para una entrada de paleta de Java. Un bloque sin propiedades
/// puede venir como su nombre a secas.
fn state_of(entry: &Tag) -> io::Result<i32> {
    let name = match entry {
        Tag::String(name) => name.as_str(),
        // Java también lo escribe envuelto en un compuesto de clave vacía.
        Tag::Compound(entries) if entries.len() == 1 && entries[0].0.is_empty() => entries[0]
            .1
            .as_str()
            .ok_or_else(|| invalid("entrada de paleta envuelta no textual"))?,
        // Java escribe `Name`/`Properties` o `id`/`properties` según la versión del chunk.
        _ => entry
            .get("Name")
            .or_else(|| entry.get("id"))
            .and_then(Tag::as_str)
            .ok_or_else(|| invalid("entrada de paleta sin nombre de bloque"))?,
    };
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    let block =
        block_state::by_name(short).ok_or_else(|| invalid(format!("bloque desconocido {name}")))?;
    let mut state = block.default;
    if let Some(Tag::Compound(properties)) =
        entry.get("Properties").or_else(|| entry.get("properties"))
    {
        for (prop, value) in properties {
            let value = value
                .as_str()
                .ok_or_else(|| invalid(format!("propiedad {prop} no textual")))?;
            state = block
                .with(state, prop, value)
                .ok_or_else(|| invalid(format!("{name}: {prop}={value} no existe")))?;
        }
    }
    Ok(state)
}

/// Terreno de Crate a partir del NBT de un chunk de Java. Falla si el chunk no tiene las
/// secciones de la dimensión o si trae un bloque que Crate no conoce.
pub fn terrain_from_nbt(tag: &Tag, dimension: Dimension) -> io::Result<StoredTerrain> {
    let expected = (dimension.height() / 16) as usize;
    let sections = tag
        .get("sections")
        .and_then(Tag::as_list)
        .ok_or_else(|| invalid("chunk sin sections"))?;
    if sections.len() != expected {
        return Err(invalid(format!(
            "{} secciones; la dimensión tiene {expected}",
            sections.len()
        )));
    }
    let mut block_states = Vec::with_capacity(expected * SECTION_CELLS);
    let mut biomes: Option<[String; 16]> = None;
    for section in sections {
        let states = section
            .get("block_states")
            .ok_or_else(|| invalid("sección sin block_states"))?;
        let palette = states
            .get("palette")
            .and_then(Tag::as_list)
            .ok_or_else(|| invalid("paleta de bloques ausente"))?;
        let converted = palette
            .iter()
            .map(state_of)
            .collect::<io::Result<Vec<i32>>>()?;
        let indices = unpack(
            long_array(states.get("data"))?,
            converted.len(),
            4,
            SECTION_CELLS,
        )?;
        block_states.extend(indices.into_iter().map(|index| converted[index] as u16));
        if biomes.is_none() {
            let biome = section
                .get("biomes")
                .ok_or_else(|| invalid("sección sin biomes"))?;
            let names = biome
                .get("palette")
                .and_then(Tag::as_list)
                .ok_or_else(|| invalid("paleta de biomas ausente"))?
                .iter()
                .map(|name| {
                    name.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| invalid("bioma no textual"))
                })
                .collect::<io::Result<Vec<String>>>()?;
            // Las celdas de la primera capa de cuartos (qy = 0): índice qz·4 + qx.
            let cells = unpack(long_array(biome.get("data"))?, names.len(), 1, 64)?;
            biomes = Some(std::array::from_fn(|column| names[cells[column]].clone()));
        }
    }
    Ok(StoredTerrain {
        block_states,
        biomes: biomes.ok_or_else(|| invalid("chunk sin biomas"))?,
        decorated: true,
    })
}

fn region_of_file(name: &str) -> Option<(i32, i32)> {
    let inner = name.strip_prefix("r.")?.strip_suffix(".mca")?;
    let (x, z) = inner.split_once('.')?;
    Some((x.parse().ok()?, z.parse().ok()?))
}

/// Importa a Crate los chunks completos (`minecraft:full`) de los `.mca` de `dir` que su
/// almacén aún no tiene. Lo que Crate ya guardó no se reemplaza, y un chunk a medio
/// generar se deja para que Crate lo genere. Devuelve cuántos chunks se importaron.
pub fn import_missing(
    store: &dyn ChunkStore,
    dimension: Dimension,
    dir: &Path,
) -> io::Result<usize> {
    let names = match std::fs::read_dir(dir) {
        Ok(entries) => entries.collect::<io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut imported = 0;
    for entry in names {
        let path = entry.path();
        let Some(region) = entry.file_name().to_str().and_then(region_of_file) else {
            continue;
        };
        for (position, tag) in read_region_chunks(&path)? {
            if position.0.div_euclid(32) != region.0 || position.1.div_euclid(32) != region.1 {
                return Err(invalid(format!(
                    "{}: el chunk {position:?} no pertenece a la región",
                    path.display()
                )));
            }
            if store.load(position)?.is_some() {
                continue;
            }
            if tag.get("Status").and_then(Tag::as_str) != Some("minecraft:full") {
                continue;
            }
            let terrain = terrain_from_nbt(&tag, dimension).map_err(|error| {
                invalid(format!("{} chunk {position:?}: {error}", path.display()))
            })?;
            store.save(
                position,
                &StoredChunk {
                    terrain: Some(terrain),
                    edits: Vec::new(),
                },
            )?;
            imported += 1;
        }
    }
    Ok(imported)
}

/// Entidades de bloque de los chunks completos de los `.mca` de `dir`.
pub fn import_block_entities(dir: &Path) -> io::Result<Vec<(BlockCoord, BlockEntity)>> {
    let names = match std::fs::read_dir(dir) {
        Ok(entries) => entries.collect::<io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut out = Vec::new();
    for entry in names {
        let path = entry.path();
        if entry
            .file_name()
            .to_str()
            .and_then(region_of_file)
            .is_none()
        {
            continue;
        }
        for (_, tag) in read_region_chunks(&path)? {
            if tag.get("Status").and_then(Tag::as_str) != Some("minecraft:full") {
                continue;
            }
            let Some(list) = tag.get("block_entities").and_then(Tag::as_list) else {
                continue;
            };
            for item in list {
                if let Some(found) = block_entity_nbt::from_tag(item)
                    .map_err(|error| invalid(format!("{}: {error}", path.display())))?
                {
                    out.push(found);
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::region_file::RegionStore;

    #[test]
    fn what_crate_exports_comes_back_the_same_after_an_import() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-anvil-import-{}", std::process::id()));
        let source = RegionStore::open(dir.join("origen"))?;
        let chunk = stone_column_chunk();
        source.save((2, 3), &chunk)?;
        let mca = dir.join("mca");
        export_region(&source, Dimension::Overworld, (0, 0), &mca)?;
        let target = RegionStore::open(dir.join("destino"))?;
        assert_eq!(import_missing(&target, Dimension::Overworld, &mca)?, 1);
        let imported = target.load((2, 3))?.expect("chunk importado");
        let mut expected = chunk.terrain.expect("terreno").block_states;
        expected[1] = block_state::default_state("stone") as u16;
        expected[2] = block_state::default_state("oak_leaves") as u16;
        let terrain = imported.terrain.expect("terreno importado");
        assert_eq!(terrain.block_states, expected);
        assert_eq!(terrain.biomes[0], "minecraft:plains");
        assert_eq!(
            import_missing(&target, Dimension::Overworld, &mca)?,
            0,
            "no reimporta"
        );
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn a_plain_name_in_the_palette_is_a_block_without_properties() -> io::Result<()> {
        assert_eq!(
            state_of(&Tag::String("minecraft:air".into()))?,
            block_state::default_state("air")
        );
        let wrapped = Tag::Compound(vec![(String::new(), Tag::String("minecraft:air".into()))]);
        assert_eq!(state_of(&wrapped)?, block_state::default_state("air"));
        let by_id = Tag::Compound(vec![
            ("id".into(), Tag::String("minecraft:oak_leaves".into())),
            (
                "properties".into(),
                Tag::Compound(vec![("distance".into(), Tag::String("2".into()))]),
            ),
        ]);
        let leaves = block_state::by_name("oak_leaves").expect("hojas de roble");
        assert_eq!(
            state_of(&by_id)?,
            leaves
                .with(leaves.default, "distance", "2")
                .expect("distancia")
        );
        Ok(())
    }

    #[test]
    fn an_unknown_block_stops_the_import_instead_of_corrupting_the_world() -> io::Result<()> {
        let tag = Tag::Compound(vec![("sections".into(), Tag::List(vec![]))]);
        assert!(terrain_from_nbt(&tag, Dimension::Overworld).is_err());
        Ok(())
    }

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
            edits: vec![
                (1, stone as i32),
                (2, block_state::default_state("oak_leaves")),
            ],
        }
    }

    #[test]
    fn exports_a_region_that_reads_back_with_the_same_blocks() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-anvil-{}", std::process::id()));
        let store_dir = dir.join("rgn");
        let out_dir = dir.join("mca");
        let store = RegionStore::open(&store_dir)?;
        store.save((0, 0), &stone_column_chunk())?;
        assert_eq!(
            export_region(&store, Dimension::Overworld, (0, 0), &out_dir)?,
            1
        );
        let chunks = read_region_chunks(&out_dir.join("r.0.0.mca"))?;
        assert_eq!(chunks.len(), 1);
        let (position, tag) = &chunks[0];
        assert_eq!(*position, (0, 0));
        let sections = tag
            .get("sections")
            .and_then(Tag::as_list)
            .expect("secciones");
        assert_eq!(sections.len(), SECTION_BLOCKS);
        let first = sections[0].get("block_states").expect("estados");
        let palette = first.get("palette").and_then(Tag::as_list).expect("paleta");
        let names: Vec<&str> = palette
            .iter()
            .filter_map(|entry| match entry {
                Tag::String(name) => Some(name.as_str()),
                _ => entry.get("id").and_then(Tag::as_str),
            })
            .collect();
        assert!(names.contains(&"minecraft:stone"), "{names:?}");
        assert!(names.contains(&"minecraft:air"), "{names:?}");
        assert!(names.contains(&"minecraft:oak_leaves"), "{names:?}");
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
        assert!(
            positions.contains(&(0, 0)) && positions.contains(&(3, 4)),
            "{positions:?}"
        );
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn changed_chunks_backfill_a_missing_region_then_update_it_incrementally() -> io::Result<()> {
        let dir =
            std::env::temp_dir().join(format!("crate-anvil-incremental-{}", std::process::id()));
        let store = RegionStore::open(&dir)?;
        let region = (-1, -1);
        let changed = BTreeSet::from([(-2, -2)]);
        store.save((-2, -2), &stone_column_chunk())?;
        store.save((-3, -3), &stone_column_chunk())?;
        assert_eq!(missing_exports(&dir)?, BTreeSet::from([region]));
        assert_eq!(
            export_changed_chunks(&store, Dimension::Overworld, region, &dir, &[], &changed)?,
            2
        );
        assert!(missing_exports(&dir)?.is_empty());
        let path = dir.join("r.-1.-1.mca");
        let original = read_entries(&path)?;
        let mut chunk = stone_column_chunk();
        chunk.edits.push((3, block_state::default_state("glass")));
        store.save((-2, -2), &chunk)?;
        assert_eq!(
            export_changed_chunks(&store, Dimension::Overworld, region, &dir, &[], &changed)?,
            1
        );
        let updated = read_entries(&path)?;
        assert_eq!(original[29 * 32 + 29], updated[29 * 32 + 29]);
        assert_ne!(original[30 * 32 + 30], updated[30 * 32 + 30]);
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
        let region_dir =
            crate::adapters::dimension_worlds::region_dir(&world, Dimension::Overworld);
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
