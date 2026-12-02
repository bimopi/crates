//! Registro de estados de bloque de `blocks.json`, para los comandos: nombre y
//! propiedades → id de estado (como `BlockStateParser`) y al revés.

use std::collections::HashMap;
use std::path::Path;

/// Un bloque del registro: sus propiedades con los valores posibles, el estado por
/// defecto y todos sus estados.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockEntry {
    pub properties: Vec<(String, Vec<String>)>,
    pub default_state: i32,
    /// Estados en orden de id, con el valor de cada propiedad en el orden de `properties`.
    states: Vec<(i32, Vec<String>)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockRegistry {
    blocks: HashMap<String, BlockEntry>,
    /// Estado → (bloque, índice en su lista de estados).
    by_state: HashMap<i32, (String, usize)>,
}

/// Por qué no se pudo resolver un bloque, con las claves de vanilla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockStateError {
    /// `argument.block.id.invalid`
    UnknownBlock(String),
    /// `argument.block.property.unknown`
    UnknownProperty { block: String, property: String },
    /// `argument.block.property.invalid`
    InvalidValue {
        block: String,
        property: String,
        value: String,
    },
}

impl BlockRegistry {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|error| error.to_string())?;
        let object = value.as_object().ok_or("blocks.json no es un objeto")?;
        let mut registry = Self::default();
        for (name, entry) in object {
            let properties: Vec<(String, Vec<String>)> = entry
                .get("properties")
                .and_then(serde_json::Value::as_object)
                .map(|properties| {
                    properties
                        .iter()
                        .map(|(key, values)| {
                            let values = values
                                .as_array()
                                .map(|values| {
                                    values
                                        .iter()
                                        .filter_map(|v| v.as_str().map(str::to_owned))
                                        .collect()
                                })
                                .unwrap_or_default();
                            (key.clone(), values)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let Some(states) = entry.get("states").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let mut list = Vec::with_capacity(states.len());
            let mut default_state = None;
            for state in states {
                let Some(id) = state.get("id").and_then(serde_json::Value::as_i64) else {
                    continue;
                };
                let id = id as i32;
                let values: Vec<String> = properties
                    .iter()
                    .map(|(key, _)| {
                        state
                            .get("properties")
                            .and_then(|props| props.get(key))
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    })
                    .collect();
                if state.get("default").and_then(serde_json::Value::as_bool) == Some(true) {
                    default_state = Some(id);
                }
                registry.by_state.insert(id, (name.clone(), list.len()));
                list.push((id, values));
            }
            let Some(default_state) = default_state.or_else(|| list.first().map(|(id, _)| *id))
            else {
                continue;
            };
            registry.blocks.insert(
                name.clone(),
                BlockEntry {
                    properties,
                    default_state,
                    states: list,
                },
            );
        }
        Ok(registry)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.blocks.contains_key(&qualified(name))
    }

    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.blocks.keys()
    }

    /// Estado del bloque con estas propiedades; las que no se dan salen del estado por
    /// defecto, como `BlockStateParser`.
    pub fn resolve(
        &self,
        name: &str,
        properties: &[(String, String)],
    ) -> Result<i32, BlockStateError> {
        let name = qualified(name);
        let entry = self
            .blocks
            .get(&name)
            .ok_or_else(|| BlockStateError::UnknownBlock(name.clone()))?;
        let default_index = self
            .by_state
            .get(&entry.default_state)
            .map_or(0, |(_, index)| *index);
        let mut wanted = entry.states[default_index].1.clone();
        for (key, value) in properties {
            let Some(position) = entry
                .properties
                .iter()
                .position(|(candidate, _)| candidate == key)
            else {
                return Err(BlockStateError::UnknownProperty {
                    block: name.clone(),
                    property: key.clone(),
                });
            };
            if !entry.properties[position].1.contains(value) {
                return Err(BlockStateError::InvalidValue {
                    block: name.clone(),
                    property: key.clone(),
                    value: value.clone(),
                });
            }
            wanted[position] = value.clone();
        }
        entry
            .states
            .iter()
            .find(|(_, values)| *values == wanted)
            .map(|(id, _)| *id)
            .ok_or(BlockStateError::UnknownBlock(name))
    }

    /// Nombre del bloque de un estado (`minecraft:stone`).
    pub fn name_of(&self, state: i32) -> Option<&str> {
        self.by_state.get(&state).map(|(name, _)| name.as_str())
    }

    /// Valor de una propiedad en un estado.
    pub fn property(&self, state: i32, property: &str) -> Option<&str> {
        let (name, index) = self.by_state.get(&state)?;
        let entry = self.blocks.get(name)?;
        let position = entry
            .properties
            .iter()
            .position(|(key, _)| key == property)?;
        entry
            .states
            .get(*index)
            .map(|(_, values)| values[position].as_str())
    }
}

fn qualified(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "minecraft:air": {"states": [{"id": 0, "default": true}]},
        "minecraft:oak_slab": {
            "properties": {"type": ["top", "bottom", "double"], "waterlogged": ["true", "false"]},
            "states": [
                {"id": 10, "properties": {"type": "top", "waterlogged": "true"}},
                {"id": 11, "properties": {"type": "top", "waterlogged": "false"}},
                {"id": 12, "properties": {"type": "bottom", "waterlogged": "true"}},
                {"id": 13, "default": true, "properties": {"type": "bottom", "waterlogged": "false"}},
                {"id": 14, "properties": {"type": "double", "waterlogged": "true"}},
                {"id": 15, "properties": {"type": "double", "waterlogged": "false"}}
            ]
        }
    }"#;

    #[test]
    fn properties_start_from_the_default_state() {
        let registry = BlockRegistry::parse(SAMPLE).unwrap();
        assert_eq!(registry.resolve("oak_slab", &[]), Ok(13));
        assert_eq!(
            registry.resolve("minecraft:oak_slab", &[("type".into(), "top".into())]),
            Ok(11)
        );
        assert_eq!(
            registry.resolve("oak_slab", &[("color".into(), "red".into())]),
            Err(BlockStateError::UnknownProperty {
                block: "minecraft:oak_slab".into(),
                property: "color".into()
            })
        );
        assert!(matches!(
            registry.resolve("oak_slab", &[("type".into(), "triple".into())]),
            Err(BlockStateError::InvalidValue { .. })
        ));
        assert!(matches!(
            registry.resolve("piedra", &[]),
            Err(BlockStateError::UnknownBlock(_))
        ));
        assert_eq!(registry.name_of(14), Some("minecraft:oak_slab"));
        assert_eq!(registry.property(14, "type"), Some("double"));
    }
}
