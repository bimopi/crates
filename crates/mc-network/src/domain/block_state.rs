//! Estados de bloque de 26.3 por nombre y propiedades.
//!
//! El id de un estado es `primer id + índice`, y el índice recorre las propiedades
//! en orden alfabético como un número de base mixta (la última varía más rápido),
//! igual que `StateDefinition` en vanilla. Así se lee o se cambia una propiedad
//! con aritmética, sin tablas por estado. La tabla sale de `blocks.json` con
//! `tools/gen_block_table.py`.

use std::collections::HashMap;
use std::sync::OnceLock;

#[path = "tables/block_table.rs"]
mod block_table;

pub use block_table::tag;

/// Una propiedad de estado y sus valores, en el orden de `blocks.json`.
#[derive(Debug)]
pub struct Prop {
    pub name: &'static str,
    pub values: &'static [&'static str],
}

/// Cómo reacciona un bloque a un pistón (`PushReaction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushReaction {
    Normal,
    /// Se rompe y suelta su botín (`POPPED`, antes `DESTROY`).
    Popped,
    /// No se mueve (`IMMOVEABLE`, antes `BLOCK`).
    Immovable,
    /// Se empuja pero un pistón pegajoso no lo arrastra.
    PushOnly,
}

/// Un bloque del registro.
#[derive(Debug, Clone, Copy)]
pub struct BlockDef {
    /// Nombre sin el prefijo `minecraft:`.
    pub name: &'static str,
    pub first: i32,
    pub default: i32,
    /// Propiedades en orden alfabético: el orden en que se numeran los estados.
    pub props: &'static [Prop],
    push: u8,
    /// Probabilidad de prender (`igniteOdds` de `FireBlock`).
    pub ignite: u8,
    /// Probabilidad de consumirse (`burnOdds` de `FireBlock`).
    pub burn: u8,
    flags: u8,
}

const FLAG_BLOCK_ENTITY: u8 = 1;
const FLAG_NEVER_CONDUCTOR: u8 = 2;
const FLAG_ALWAYS_CONDUCTOR: u8 = 4;

impl BlockDef {
    /// Cuántos estados tiene el bloque.
    pub fn state_count(&self) -> i32 {
        self.props
            .iter()
            .map(|prop| prop.values.len() as i32)
            .product()
    }

    pub fn contains(&self, state: i32) -> bool {
        (self.first..self.first + self.state_count()).contains(&state)
    }

    /// Posición de la propiedad y lo que avanza el id al subir un valor.
    fn locate(&self, prop: &str) -> Option<(usize, i32)> {
        let index = self
            .props
            .iter()
            .position(|candidate| candidate.name == prop)?;
        let stride = self.props[index + 1..]
            .iter()
            .map(|later| later.values.len() as i32)
            .product();
        Some((index, stride))
    }

    /// Valor de `prop` en `state`.
    pub fn value(&self, state: i32, prop: &str) -> Option<&'static str> {
        let (index, stride) = self.locate(prop)?;
        let values = self.props[index].values;
        let position = ((state - self.first) / stride) as usize % values.len();
        Some(values[position])
    }

    /// `state` con `prop` cambiada a `value`, si el bloque la tiene y el valor existe.
    pub fn with(&self, state: i32, prop: &str, value: &str) -> Option<i32> {
        let (index, stride) = self.locate(prop)?;
        let values = self.props[index].values;
        let target = values.iter().position(|candidate| *candidate == value)? as i32;
        let current = ((state - self.first) / stride) % values.len() as i32;
        Some(state + (target - current) * stride)
    }

    pub fn push_reaction(&self) -> PushReaction {
        match self.push {
            1 => PushReaction::Popped,
            2 => PushReaction::Immovable,
            3 => PushReaction::PushOnly,
            _ => PushReaction::Normal,
        }
    }

    /// ¿Tiene entidad de bloque (cofre, horno, cartel...)? Los pistones no la mueven.
    pub fn has_block_entity(&self) -> bool {
        self.flags & FLAG_BLOCK_ENTITY != 0
            // Las variantes oxidadas vienen de colecciones que el generador no expande.
            || self.name.contains("copper_chest")
            || self.name.contains("copper_golem_statue")
            || self.name.ends_with("shulker_box")
    }

    /// `isRedstoneConductor(Blocks::never)` explícito en el registro.
    pub fn never_conductor(&self) -> bool {
        self.flags & FLAG_NEVER_CONDUCTOR != 0
    }

    /// `isRedstoneConductor(Blocks::always)` explícito en el registro.
    pub fn always_conductor(&self) -> bool {
        self.flags & FLAG_ALWAYS_CONDUCTOR != 0
    }

    /// Índice del bloque en la tabla (el que usan los tags).
    pub fn index(&self) -> usize {
        // La tabla está ordenada por primer id: la búsqueda no falla para un bloque suyo.
        block_table::BLOCKS
            .binary_search_by_key(&self.first, |block| block.first)
            .unwrap_or(0)
    }
}

/// Bloque al que pertenece `state`.
pub fn block(state: i32) -> Option<&'static BlockDef> {
    if state < 0 {
        return None;
    }
    let blocks = &block_table::BLOCKS;
    let index = match blocks.binary_search_by_key(&state, |block| block.first) {
        Ok(index) => index,
        Err(0) => return None,
        Err(next) => next - 1,
    };
    let block = &blocks[index];
    block.contains(state).then_some(block)
}

/// Bloque por su índice en la tabla.
pub fn by_index(index: usize) -> Option<&'static BlockDef> {
    block_table::BLOCKS.get(index)
}

/// Número total de estados de bloque (el último id más uno).
pub fn block_count_states() -> i32 {
    block_table::BLOCKS
        .last()
        .map_or(0, |block| block.first + block.state_count())
}

/// Bloque por nombre, con o sin `minecraft:`.
pub fn by_name(name: &str) -> Option<&'static BlockDef> {
    static INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        block_table::BLOCKS
            .iter()
            .enumerate()
            .map(|(index, block)| (block.name, index))
            .collect()
    });
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    index.get(name).map(|&at| &block_table::BLOCKS[at])
}

/// Nombre del bloque de `state`, o `""` si no existe.
pub fn name(state: i32) -> &'static str {
    block(state).map_or("", |block| block.name)
}

/// ¿`state` es un estado del bloque `name`?
pub fn is(state: i32, name: &str) -> bool {
    block(state).is_some_and(|block| block.name == name)
}

/// ¿Los dos estados son del mismo bloque?
pub fn same_block(a: i32, b: i32) -> bool {
    match (block(a), block(b)) {
        (Some(left), Some(right)) => left.first == right.first,
        _ => false,
    }
}

/// Estado por defecto del bloque `name`. Un nombre desconocido da aire.
pub fn default_state(name: &str) -> i32 {
    by_name(name).map_or(0, |block| block.default)
}

pub fn get(state: i32, prop: &str) -> Option<&'static str> {
    block(state)?.value(state, prop)
}

pub fn get_int(state: i32, prop: &str) -> Option<i32> {
    get(state, prop)?.parse().ok()
}

pub fn get_bool(state: i32, prop: &str) -> Option<bool> {
    match get(state, prop)? {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// `state` con la propiedad cambiada; si no aplica, el mismo estado.
pub fn with(state: i32, prop: &str, value: &str) -> i32 {
    block(state)
        .and_then(|block| block.with(state, prop, value))
        .unwrap_or(state)
}

pub fn with_int(state: i32, prop: &str, value: i32) -> i32 {
    let Some(block) = block(state) else {
        return state;
    };
    let Some(prop_def) = block.props.iter().find(|candidate| candidate.name == prop) else {
        return state;
    };
    prop_def
        .values
        .iter()
        .find(|candidate| candidate.parse::<i32>() == Ok(value))
        .and_then(|text| block.with(state, prop, text))
        .unwrap_or(state)
}

pub fn with_bool(state: i32, prop: &str, value: bool) -> i32 {
    with(state, prop, if value { "true" } else { "false" })
}

/// ¿El bloque de `state` está en el tag (una de las listas de `tag`)?
pub fn in_tag(state: i32, members: &[u16]) -> bool {
    block(state).is_some_and(|block| members.binary_search(&(block.index() as u16)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_every_block_has_its_default() {
        let blocks = &block_table::BLOCKS;
        assert!(blocks.len() > 1000);
        for pair in blocks.windows(2) {
            assert_eq!(pair[0].first + pair[0].state_count(), pair[1].first);
        }
        for block in blocks.iter() {
            assert!(block.contains(block.default), "{}", block.name);
        }
    }

    #[test]
    fn known_states_match_the_existing_tables() {
        // Los mismos ids que usan las tablas antiguas del servidor.
        assert_eq!(default_state("air"), 0);
        assert_eq!(default_state("stone"), 1);
        assert_eq!(default_state("grass_block"), 9);
        assert_eq!(default_state("tnt"), 3834);
        assert_eq!(default_state("torch"), 4926);
        assert_eq!(name(8439), "lever");
        assert_eq!(get_bool(8439, "powered"), Some(true));
        assert_eq!(get_bool(8440, "powered"), Some(false));
        assert_eq!(name(6875), "farmland");
        assert_eq!(get_int(6882, "moisture"), Some(7));
    }

    #[test]
    fn properties_are_read_and_changed_by_arithmetic() {
        let wheat = default_state("wheat");
        assert_eq!(get_int(wheat, "age"), Some(0));
        let ripe = with_int(wheat, "age", 7);
        assert_eq!(get_int(ripe, "age"), Some(7));
        assert_eq!(ripe, wheat + 7);
        // Una propiedad que no tiene deja el estado igual.
        assert_eq!(with_int(wheat, "power", 3), wheat);
        // El cofre numera sus estados por orden alfabético: facing, type, waterlogged.
        let chest = default_state("chest");
        assert_eq!(get(chest, "facing"), Some("north"));
        assert_eq!(get(chest, "type"), Some("single"));
        assert_eq!(get_bool(chest, "waterlogged"), Some(false));
        let east = with(chest, "facing", "east");
        assert_eq!(get(east, "facing"), Some("east"));
        assert_eq!(get(east, "type"), Some("single"));
        assert_eq!(get_bool(east, "waterlogged"), Some(false));
    }

    #[test]
    fn tags_and_registry_flags_come_from_the_data_pack() {
        assert!(in_tag(default_state("oak_log"), tag::LOGS));
        assert!(in_tag(default_state("oak_leaves"), tag::LEAVES));
        assert!(!in_tag(default_state("stone"), tag::LOGS));
        assert!(in_tag(default_state("farmland"), tag::GROWS_CROPS));
        assert!(by_name("chest").unwrap().has_block_entity());
        assert!(by_name("glass").unwrap().never_conductor());
        assert_eq!(
            by_name("obsidian").unwrap().push_reaction(),
            PushReaction::Immovable
        );
        assert_eq!(
            by_name("torch").unwrap().push_reaction(),
            PushReaction::Popped
        );
        let planks = by_name("oak_planks").unwrap();
        assert_eq!((planks.ignite, planks.burn), (5, 20));
    }
}
