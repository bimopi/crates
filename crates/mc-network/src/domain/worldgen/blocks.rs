//! Registro de bloques para la decoración: estado ↔ bloque y propiedades, y los tags
//! de bloque del data pack (`tags/block`), ya resueltos (con los tags anidados).
//!
//! Las características de vanilla preguntan cosas como "¿es una hoja?", "¿cabe aquí
//! un árbol?" o "¿esta flor sobrevive aquí?" por tags y por propiedades; esto lo
//! responde sin tocar el resto del servidor.

use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Un bloque: su nombre y sus estados con propiedades.
#[derive(Debug)]
struct BlockEntry {
    name: String,
    default: i32,
    /// `(propiedades ordenadas, id de estado)`.
    states: Vec<(Vec<(String, String)>, i32)>,
}

/// Registro de bloques y tags del data pack.
#[derive(Debug, Default)]
pub struct BlockRegistry {
    blocks: Vec<BlockEntry>,
    by_name: HashMap<String, usize>,
    /// Por id de estado: `(bloque, posición en su lista de estados)`.
    states: Vec<(u32, u32)>,
    /// Tags resueltos: nombre (`minecraft:logs`) → bloques.
    tags: HashMap<String, HashSet<usize>>,
}

impl BlockRegistry {
    /// Lee `blocks.json` y todos los tags de bloque.
    pub fn load(data_root: &Path) -> Result<Self, String> {
        let path = data_root.join("blocks.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let object = value.as_object().ok_or("blocks.json no es un objeto")?;
        let mut registry = Self::default();
        let mut max_id = 0usize;
        for (name, entry) in object {
            let Some(states) = entry.get("states").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let mut list = Vec::with_capacity(states.len());
            let mut default = -1;
            for state in states {
                let id = state
                    .get("id")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or("estado sin id")? as i32;
                let mut props: Vec<(String, String)> = state
                    .get("properties")
                    .and_then(serde_json::Value::as_object)
                    .map(|properties| {
                        properties
                            .iter()
                            .filter_map(|(key, value)| {
                                Some((key.clone(), value.as_str()?.to_owned()))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                props.sort();
                if state.get("default").and_then(serde_json::Value::as_bool) == Some(true)
                    || default < 0
                {
                    default = id;
                }
                max_id = max_id.max(id as usize);
                list.push((props, id));
            }
            registry.by_name.insert(name.clone(), registry.blocks.len());
            registry.blocks.push(BlockEntry {
                name: name.clone(),
                default,
                states: list,
            });
        }
        registry.states = vec![(u32::MAX, 0); max_id + 1];
        for (block, entry) in registry.blocks.iter().enumerate() {
            for (index, (_, id)) in entry.states.iter().enumerate() {
                registry.states[*id as usize] = (block as u32, index as u32);
            }
        }
        registry.load_tags(&data_root.join("tags").join("block"));
        Ok(registry)
    }

    fn load_tags(&mut self, dir: &Path) {
        let mut raw: HashMap<String, Vec<String>> = HashMap::new();
        collect_tag_files(dir, dir, &mut raw);
        let names: Vec<String> = raw.keys().cloned().collect();
        for name in names {
            let mut seen = HashSet::new();
            let blocks = self.expand_tag(&name, &raw, &mut seen);
            self.tags.insert(name, blocks);
        }
    }

    fn expand_tag(
        &self,
        name: &str,
        raw: &HashMap<String, Vec<String>>,
        seen: &mut HashSet<String>,
    ) -> HashSet<usize> {
        let mut out = HashSet::new();
        if !seen.insert(name.to_owned()) {
            return out;
        }
        if let Some(known) = self.tags.get(name) {
            return known.clone();
        }
        for value in raw.get(name).into_iter().flatten() {
            if let Some(nested) = value.strip_prefix('#') {
                out.extend(self.expand_tag(nested, raw, seen));
            } else if let Some(&block) = self.by_name.get(value) {
                out.insert(block);
            }
        }
        out
    }

    /// Estado por defecto de un bloque, si existe.
    pub fn default_state(&self, name: &str) -> Option<i32> {
        self.by_name
            .get(&qualified(name))
            .map(|&block| self.blocks[block].default)
    }

    /// Un estado con propiedades. Las que no se dan quedan como en el estado por defecto.
    pub fn state_with(&self, name: &str, props: &[(String, String)]) -> Option<i32> {
        let mut state = self.default_state(name)?;
        for (key, value) in props {
            state = self.with_property(state, key, value).unwrap_or(state);
        }
        Some(state)
    }

    /// Nombre del bloque de un estado (`minecraft:stone`).
    pub fn name(&self, state: i32) -> &str {
        self.entry(state)
            .map_or("minecraft:air", |(entry, _)| entry.name.as_str())
    }

    fn entry(&self, state: i32) -> Option<(&BlockEntry, usize)> {
        let &(block, index) = self.states.get(usize::try_from(state).ok()?)?;
        let entry = self.blocks.get(block as usize)?;
        Some((entry, index as usize))
    }

    /// Índice del bloque de un estado: dos estados del mismo bloque dan el mismo.
    pub fn block_of(&self, state: i32) -> Option<usize> {
        let &(block, _) = self.states.get(usize::try_from(state).ok()?)?;
        (block != u32::MAX).then_some(block as usize)
    }

    /// ¿Es este estado del bloque `name`?
    pub fn is(&self, state: i32, name: &str) -> bool {
        self.block_of(state)
            .is_some_and(|block| self.by_name.get(name) == Some(&block))
    }

    /// Valor de una propiedad del estado.
    pub fn property(&self, state: i32, key: &str) -> Option<&str> {
        let (entry, index) = self.entry(state)?;
        entry.states[index]
            .0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    /// El mismo estado con una propiedad cambiada (`BlockState.setValue`). `None` si el
    /// bloque no tiene esa propiedad o ese valor.
    pub fn with_property(&self, state: i32, key: &str, value: &str) -> Option<i32> {
        let (entry, index) = self.entry(state)?;
        let current = &entry.states[index].0;
        if !current.iter().any(|(name, _)| name == key) {
            return None;
        }
        entry
            .states
            .iter()
            .find(|(props, _)| {
                props
                    .iter()
                    .zip(current)
                    .all(|((name, val), (old_name, old_val))| {
                        name == old_name
                            && if name == key {
                                val == value
                            } else {
                                val == old_val
                            }
                    })
            })
            .map(|(_, id)| *id)
    }

    /// ¿Está el bloque del estado en el tag (`minecraft:logs`, sin `#`)?
    pub fn in_tag(&self, state: i32, tag: &str) -> bool {
        let Some(block) = self.block_of(state) else {
            return false;
        };
        let tag = tag.strip_prefix('#').unwrap_or(tag);
        self.tags
            .get(&qualified(tag))
            .is_some_and(|blocks| blocks.contains(&block))
    }

    /// Conjunto de bloques de un tag, para comparar sin buscar el nombre cada vez.
    pub fn tag_blocks(&self, tag: &str) -> HashSet<usize> {
        let tag = tag.strip_prefix('#').unwrap_or(tag);
        self.tags.get(&qualified(tag)).cloned().unwrap_or_default()
    }

    /// Índice de un bloque por nombre.
    pub fn block_index(&self, name: &str) -> Option<usize> {
        self.by_name.get(&qualified(name)).copied()
    }
}

/// Añade `minecraft:` si el nombre no trae espacio de nombres.
pub fn qualified(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// Lee los archivos de tag de una carpeta (y subcarpetas) como `nombre → valores`.
fn collect_tag_files(root: &Path, dir: &Path, out: &mut HashMap<String, Vec<String>>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_tag_files(root, &path, out);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Ok(relative) = path
            .with_extension("")
            .strip_prefix(root)
            .map(Path::to_path_buf)
        else {
            continue;
        };
        let name = format!(
            "minecraft:{}",
            relative.to_string_lossy().replace('\\', "/")
        );
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let values = value
            .get("values")
            .and_then(serde_json::Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| match value {
                        serde_json::Value::String(text) => Some(text.clone()),
                        other => other
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned),
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.insert(name, values);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, OnceLock};

    /// El registro de `data/minecraft`, si el servidor tiene datos.
    pub(crate) fn registry() -> Option<Arc<BlockRegistry>> {
        static REGISTRY: OnceLock<Option<Arc<BlockRegistry>>> = OnceLock::new();
        REGISTRY
            .get_or_init(|| {
                let root = super::super::tests::data_root()?;
                BlockRegistry::load(&root).ok().map(Arc::new)
            })
            .clone()
    }

    #[test]
    fn resuelve_estados_propiedades_y_tags() {
        let Some(blocks) = registry() else {
            return;
        };
        let log = blocks.default_state("minecraft:oak_log").expect("tronco");
        assert_eq!(blocks.property(log, "axis"), Some("y"));
        let sideways = blocks.with_property(log, "axis", "x").expect("eje x");
        assert_eq!(blocks.property(sideways, "axis"), Some("x"));
        assert!(
            blocks.in_tag(log, "minecraft:logs"),
            "los tags anidados se expanden"
        );
        let leaves = blocks.default_state("oak_leaves").expect("hojas");
        assert!(blocks.in_tag(leaves, "#minecraft:leaves"));
        assert!(!blocks.in_tag(log, "minecraft:leaves"));
        assert!(blocks.in_tag(0, "minecraft:air"));
        assert_eq!(blocks.name(1), "minecraft:stone");
    }
}
