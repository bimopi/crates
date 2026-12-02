//! Nombre y propiedades de cada estado de bloque (de `blocks.json`), y la vuelta:
//! el estado de un bloque con unas propiedades. Lo usan los contenedores para saber
//! qué bloque se pulsa, hacia dónde mira un cofre o encender un horno.

use std::collections::HashMap;

/// Un estado: bloque (`minecraft:chest`) y sus propiedades en el orden de `blocks.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateInfo {
    pub block: String,
    pub properties: Vec<(String, String)>,
}

impl StateInfo {
    pub fn property(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, Default)]
pub struct BlockStateRegistry {
    states: HashMap<i32, StateInfo>,
    by_block: HashMap<String, Vec<i32>>,
    defaults: HashMap<String, i32>,
    /// Id del registro de bloques (orden de `Blocks.java`, el de sus estados).
    block_ids: HashMap<String, i32>,
}

impl BlockStateRegistry {
    pub fn insert(&mut self, id: i32, info: StateInfo, is_default: bool) {
        self.by_block
            .entry(info.block.clone())
            .or_default()
            .push(id);
        if is_default {
            self.defaults.insert(info.block.clone(), id);
        }
        self.states.insert(id, info);
    }

    /// Calcula los ids del registro de bloques: los estados se numeran en orden de
    /// registro, así que basta ordenar los bloques por su primer estado.
    pub fn finish(&mut self) {
        let mut blocks: Vec<(i32, &String)> = self
            .by_block
            .iter()
            .map(|(block, states)| (states.iter().copied().min().unwrap_or(i32::MAX), block))
            .collect();
        blocks.sort();
        self.block_ids = blocks
            .into_iter()
            .enumerate()
            .map(|(id, (_, block))| (block.clone(), id as i32))
            .collect();
    }

    /// Id del registro de bloques (`BlockEvent`, estadística `mined`).
    pub fn block_id(&self, block: &str) -> Option<i32> {
        self.block_ids
            .get(&super::components::full_name(block))
            .copied()
    }

    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    pub fn info(&self, state: i32) -> Option<&StateInfo> {
        self.states.get(&state)
    }

    /// Nombre del bloque sin `minecraft:`.
    pub fn block_name(&self, state: i32) -> Option<&str> {
        self.info(state)
            .map(|info| info.block.strip_prefix("minecraft:").unwrap_or(&info.block))
    }

    pub fn property(&self, state: i32, name: &str) -> Option<&str> {
        self.info(state)?.property(name)
    }

    pub fn default_state(&self, block: &str) -> Option<i32> {
        self.defaults
            .get(&super::components::full_name(block))
            .copied()
    }

    /// El mismo bloque con una propiedad cambiada.
    pub fn with_property(&self, state: i32, name: &str, value: &str) -> Option<i32> {
        let info = self.info(state)?;
        let wanted: Vec<(String, String)> = info
            .properties
            .iter()
            .map(|(key, current)| {
                if key == name {
                    (key.clone(), value.to_owned())
                } else {
                    (key.clone(), current.clone())
                }
            })
            .collect();
        self.by_block
            .get(&info.block)?
            .iter()
            .copied()
            .find(|candidate| self.states[candidate].properties == wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_can_be_changed_by_name() {
        let mut registry = BlockStateRegistry::default();
        let state = |lit: &str| StateInfo {
            block: "minecraft:furnace".into(),
            properties: vec![
                ("facing".into(), "north".into()),
                ("lit".into(), lit.into()),
            ],
        };
        registry.insert(10, state("true"), false);
        registry.insert(11, state("false"), true);
        assert_eq!(registry.block_name(10), Some("furnace"));
        assert_eq!(registry.property(11, "lit"), Some("false"));
        assert_eq!(registry.with_property(11, "lit", "true"), Some(10));
        assert_eq!(registry.default_state("furnace"), Some(11));
    }
}
