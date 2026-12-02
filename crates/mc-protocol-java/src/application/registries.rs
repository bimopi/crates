//! Registros sincronizados y tags.
//!
//! El servidor manda cada registro con solo los ids (el cliente saca los datos de su
//! paquete `minecraft:core`). Un cliente viejo tiene otras entradas: se le manda su
//! lista exacta y se guarda cómo cae cada índice del servidor en la suya, para
//! traducir después los biomas de los chunks, el tipo de dimensión y los tags.

use std::collections::HashMap;

use crate::domain::version::VersionTables;

use super::wire::{skip_network_nbt, write_string, write_varint, Reader, WireResult};

/// Índice del servidor -> índice del cliente para un registro.
#[derive(Debug, Clone, Default)]
pub struct RegistryMap {
    /// La misma entrada en el cliente, si la tiene.
    pub exact: Vec<Option<i32>>,
    /// Lo que se usa cuando el cliente no tiene la entrada (el llano para los biomas).
    pub fallback: i32,
}

impl RegistryMap {
    pub fn map(&self, id: i32) -> i32 {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.exact.get(index).copied().flatten())
            .unwrap_or(self.fallback)
    }

    pub fn len(&self) -> usize {
        self.exact.len()
    }

    pub fn is_empty(&self) -> bool {
        self.exact.is_empty()
    }
}

/// Entrada que hace de comodín cuando el cliente no tiene la del servidor.
fn fallback_entry(registry: &str) -> &'static str {
    match registry {
        "minecraft:worldgen/biome" => "minecraft:plains",
        "minecraft:dimension_type" => "minecraft:overworld",
        "minecraft:damage_type" => "minecraft:generic",
        _ => "",
    }
}

/// Reescribe `REGISTRY_DATA`. Devuelve `None` si el cliente no sincroniza ese registro.
pub fn registry_data(
    reader: &mut Reader<'_>,
    tables: &VersionTables,
    maps: &mut HashMap<String, RegistryMap>,
) -> WireResult<Option<Vec<u8>>> {
    let key = reader.string()?;
    let count = reader.length()?;
    let mut server_entries = Vec::with_capacity(count);
    for _ in 0..count {
        server_entries.push(reader.string()?);
        if reader.bool()? {
            skip_network_nbt(reader)?;
        }
    }
    let Some((_, client_entries)) = tables.registries.iter().find(|(name, _)| *name == key) else {
        return Ok(None);
    };
    let position = |entry: &str| {
        client_entries
            .iter()
            .position(|candidate| *candidate == entry)
    };
    let fallback = position(fallback_entry(&key)).unwrap_or(0) as i32;
    let exact = server_entries
        .iter()
        .map(|entry| position(entry).map(|index| index as i32))
        .collect();
    let mut out = Vec::new();
    write_string(&mut out, &key);
    write_varint(&mut out, client_entries.len() as i32);
    for entry in client_entries.iter() {
        write_string(&mut out, entry);
        out.push(0);
    }
    maps.insert(key, RegistryMap { exact, fallback });
    Ok(Some(out))
}

/// Reescribe `UPDATE_TAGS`: cada id se traduce al cliente; los que no tiene se quitan,
/// igual que los registros que no conoce o cuyo orden no se sabe traducir.
pub fn update_tags(
    reader: &mut Reader<'_>,
    tables: &VersionTables,
    maps: &HashMap<String, RegistryMap>,
) -> WireResult<Vec<u8>> {
    let registries = reader.length()?;
    let mut kept = Vec::new();
    let mut kept_count = 0;
    for _ in 0..registries {
        let key = reader.string()?;
        let translate: Option<Box<dyn Fn(i32) -> Option<i32>>> = match key.as_str() {
            "minecraft:block" => Some(Box::new(|id| tables.blocks.map(id))),
            "minecraft:item" => Some(Box::new(|id| {
                // Solo si el objeto existe de verdad en el cliente (no el comodín).
                tables
                    .items
                    .map(id)
                    .filter(|old| tables.items_from_client.map(*old) == Some(id))
            })),
            "minecraft:entity_type" => Some(Box::new(|id| tables.entities.map(id))),
            "minecraft:fluid" => Some(Box::new(Some)),
            other => maps
                .get(other)
                .map(|map| -> Box<dyn Fn(i32) -> Option<i32>> {
                    Box::new(move |id| {
                        usize::try_from(id)
                            .ok()
                            .and_then(|i| map.exact.get(i).copied().flatten())
                    })
                }),
        };
        let tags = reader.length()?;
        let mut body = Vec::new();
        for _ in 0..tags {
            let name = reader.string()?;
            let ids = reader.length()?;
            let mut mapped = Vec::with_capacity(ids);
            for _ in 0..ids {
                let id = reader.varint()?;
                if let Some(translate) = &translate {
                    if let Some(id) = translate(id) {
                        if !mapped.contains(&id) {
                            mapped.push(id);
                        }
                    }
                }
            }
            write_string(&mut body, &name);
            write_varint(&mut body, mapped.len() as i32);
            for id in mapped {
                write_varint(&mut body, id);
            }
        }
        if translate.is_some() {
            write_string(&mut kept, &key);
            write_varint(&mut kept, tags as i32);
            kept.extend_from_slice(&body);
            kept_count += 1;
        }
    }
    let mut out = Vec::new();
    write_varint(&mut out, kept_count);
    out.extend_from_slice(&kept);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::version::JavaTarget;

    fn registry_packet(key: &str, entries: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        write_string(&mut out, key);
        write_varint(&mut out, entries.len() as i32);
        for entry in entries {
            write_string(&mut out, entry);
            out.push(0);
        }
        out
    }

    #[test]
    fn a_biome_the_client_lacks_falls_back_to_plains() {
        let tables = JavaTarget::V26_1.tables();
        let mut maps = HashMap::new();
        let packet = registry_packet(
            "minecraft:worldgen/biome",
            &[
                "minecraft:badlands",
                "minecraft:no_existe",
                "minecraft:plains",
            ],
        );
        let out = registry_data(&mut Reader::new(&packet), tables, &mut maps)
            .unwrap()
            .unwrap();
        let (_, biomes) = tables
            .registries
            .iter()
            .find(|(k, _)| *k == "minecraft:worldgen/biome")
            .unwrap();
        let plains = biomes
            .iter()
            .position(|b| *b == "minecraft:plains")
            .unwrap() as i32;
        let map = &maps["minecraft:worldgen/biome"];
        assert_eq!(map.map(0), 0);
        assert_eq!(map.map(1), plains);
        assert_eq!(map.map(2), plains);
        assert_eq!(out, registry_packet("minecraft:worldgen/biome", biomes));
    }

    #[test]
    fn registries_new_in_26_3_are_not_sent_to_26_2() {
        let tables = JavaTarget::V26_2.tables();
        let mut maps = HashMap::new();
        let packet = registry_packet("minecraft:block_transformer", &["minecraft:a"]);
        assert_eq!(
            registry_data(&mut Reader::new(&packet), tables, &mut maps).unwrap(),
            None
        );
        let packet = registry_packet("minecraft:decorated_pot_pattern", &["minecraft:a"]);
        assert_eq!(
            registry_data(&mut Reader::new(&packet), tables, &mut maps).unwrap(),
            None
        );
    }

    #[test]
    fn tags_drop_unknown_registries_and_ids() {
        let tables = JavaTarget::V26_2.tables();
        let mut packet = Vec::new();
        write_varint(&mut packet, 2);
        write_string(&mut packet, "minecraft:fluid");
        write_varint(&mut packet, 1);
        write_string(&mut packet, "minecraft:water");
        write_varint(&mut packet, 2);
        write_varint(&mut packet, 1);
        write_varint(&mut packet, 2);
        write_string(&mut packet, "minecraft:block_transformer");
        write_varint(&mut packet, 0);
        let out = update_tags(&mut Reader::new(&packet), tables, &HashMap::new()).unwrap();
        let mut expected = Vec::new();
        write_varint(&mut expected, 1);
        write_string(&mut expected, "minecraft:fluid");
        write_varint(&mut expected, 1);
        write_string(&mut expected, "minecraft:water");
        write_varint(&mut expected, 2);
        write_varint(&mut expected, 1);
        write_varint(&mut expected, 2);
        assert_eq!(out, expected);
    }
}
