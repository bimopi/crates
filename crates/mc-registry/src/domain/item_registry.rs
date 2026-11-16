//! Registro de objetos de 26.3: id de protocolo <-> nombre.
//!
//! El orden sale de `Items.java` (ver `tools/gen_item_registry.py`). Es el mismo
//! índice que usa el cliente en la red, así que sirve para traducir los nombres de
//! las tablas de botín, recetas o tags a los ids que viajan en los paquetes.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::item_names::ITEM_NAMES;

const NAMESPACE: &str = "minecraft:";

/// Nombre sin espacio de nombres del objeto con ese id de protocolo.
pub fn item_name(id: i32) -> Option<&'static str> {
    usize::try_from(id)
        .ok()
        .and_then(|index| ITEM_NAMES.get(index).copied())
}

/// Id de protocolo de un objeto. Acepta `stone` o `minecraft:stone`.
pub fn item_id(name: &str) -> Option<i32> {
    static INDEX: OnceLock<HashMap<&'static str, i32>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        ITEM_NAMES
            .iter()
            .enumerate()
            .map(|(id, name)| (*name, id as i32))
            .collect()
    });
    let bare = name.strip_prefix(NAMESPACE).unwrap_or(name);
    index.get(bare).copied()
}

/// Número de objetos registrados.
pub fn item_count() -> usize {
    ITEM_NAMES.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_match_the_26_3_protocol() {
        assert_eq!(item_name(0), Some("air"));
        assert_eq!(item_name(1), Some("stone"));
        assert_eq!(item_name(55), Some("dirt"));
        assert_eq!(item_name(394), Some("obsidian"));
        assert_eq!(item_name(1027), Some("wooden_pickaxe"));
        assert_eq!(item_name(1052), Some("diamond_pickaxe"));
        assert_eq!(item_name(1255), Some("shears"));
    }

    #[test]
    fn copper_and_colour_collections_expand_in_registration_order() {
        assert_eq!(item_id("copper_block"), Some(120));
        assert_eq!(item_id("exposed_copper"), Some(121));
        assert_eq!(item_id("waxed_copper_block"), Some(124));
        assert_eq!(item_id("waxed_oxidized_copper"), Some(127));
    }

    #[test]
    fn names_round_trip_with_or_without_namespace() {
        for id in [1, 120, 1027, 1255] {
            let name = item_name(id).unwrap();
            assert_eq!(item_id(name), Some(id));
            assert_eq!(item_id(&format!("minecraft:{name}")), Some(id));
        }
        assert_eq!(item_id("minecraft:not_an_item"), None);
        assert_eq!(item_name(-1), None);
        assert_eq!(item_name(item_count() as i32), None);
    }

    #[test]
    fn names_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for name in ITEM_NAMES {
            assert!(seen.insert(*name), "duplicado: {name}");
        }
    }
}
