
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
