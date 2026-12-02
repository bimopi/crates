//! Ids de red de los encantamientos y de las pociones.
//!
//! Los encantamientos son un registro sincronizado: su id es la posición en la
//! lista que el servidor manda en la configuración (aquí, orden alfabético del data
//! pack). Por defecto se usa la lista de vanilla 26.3; al arrancar, el servidor la
//! sustituye por la que de verdad manda (`set_enchantment_registry`), así un data
//! pack con encantamientos propios sigue cuadrando con el cliente.
//!
//! Las pociones son un registro fijo del juego (orden de `Potions.java`).

use std::sync::{OnceLock, PoisonError, RwLock};

/// Encantamientos de vanilla 26.3 en el orden en que se sincronizan.
pub const VANILLA_ENCHANTMENTS: &[&str] = &[
    "minecraft:aqua_affinity",
    "minecraft:bane_of_arthropods",
    "minecraft:binding_curse",
    "minecraft:blast_protection",
    "minecraft:breach",
    "minecraft:channeling",
    "minecraft:density",
    "minecraft:depth_strider",
    "minecraft:efficiency",
    "minecraft:feather_falling",
    "minecraft:fire_aspect",
    "minecraft:fire_protection",
    "minecraft:flame",
    "minecraft:fortune",
    "minecraft:frost_walker",
    "minecraft:impaling",
    "minecraft:infinity",
    "minecraft:knockback",
    "minecraft:looting",
    "minecraft:loyalty",
    "minecraft:luck_of_the_sea",
    "minecraft:lunge",
    "minecraft:lure",
    "minecraft:mending",
    "minecraft:multishot",
    "minecraft:piercing",
    "minecraft:power",
    "minecraft:projectile_protection",
    "minecraft:protection",
    "minecraft:punch",
    "minecraft:quick_charge",
    "minecraft:respiration",
    "minecraft:riptide",
    "minecraft:sharpness",
    "minecraft:silk_touch",
    "minecraft:smite",
    "minecraft:soul_speed",
    "minecraft:sweeping_edge",
    "minecraft:swift_sneak",
    "minecraft:thorns",
    "minecraft:unbreaking",
    "minecraft:vanishing_curse",
    "minecraft:wind_burst",
];

/// Pociones de 26.3 en orden de registro (`Potions.java`).
pub const POTIONS: &[&str] = &[
    "minecraft:water",
    "minecraft:mundane",
    "minecraft:thick",
    "minecraft:awkward",
    "minecraft:night_vision",
    "minecraft:long_night_vision",
    "minecraft:invisibility",
    "minecraft:long_invisibility",
    "minecraft:leaping",
    "minecraft:long_leaping",
    "minecraft:strong_leaping",
    "minecraft:fire_resistance",
    "minecraft:long_fire_resistance",
    "minecraft:swiftness",
    "minecraft:long_swiftness",
    "minecraft:strong_swiftness",
    "minecraft:slowness",
    "minecraft:long_slowness",
    "minecraft:strong_slowness",
    "minecraft:turtle_master",
    "minecraft:long_turtle_master",
    "minecraft:strong_turtle_master",
    "minecraft:water_breathing",
    "minecraft:long_water_breathing",
    "minecraft:healing",
    "minecraft:strong_healing",
    "minecraft:harming",
    "minecraft:strong_harming",
    "minecraft:poison",
    "minecraft:long_poison",
    "minecraft:strong_poison",
    "minecraft:regeneration",
    "minecraft:long_regeneration",
    "minecraft:strong_regeneration",
    "minecraft:strength",
    "minecraft:long_strength",
    "minecraft:strong_strength",
    "minecraft:weakness",
    "minecraft:long_weakness",
    "minecraft:luck",
    "minecraft:slow_falling",
    "minecraft:long_slow_falling",
    "minecraft:wind_charged",
    "minecraft:weaving",
    "minecraft:oozing",
    "minecraft:infested",
];

fn registry() -> &'static RwLock<Vec<String>> {
    static REGISTRY: OnceLock<RwLock<Vec<String>>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        RwLock::new(
            VANILLA_ENCHANTMENTS
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
        )
    })
}

/// Sustituye la lista de encantamientos por la que se sincroniza con el cliente.
pub fn set_enchantment_registry(names: Vec<String>) {
    if names.is_empty() {
        return;
    }
    *registry().write().unwrap_or_else(PoisonError::into_inner) = names;
}

pub fn enchantment_id(name: &str) -> Option<i32> {
    let name = super::full_name(name);
    registry()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .position(|entry| *entry == name)
        .map(|index| index as i32)
}

pub fn enchantment_name(id: i32) -> Option<String> {
    let index = usize::try_from(id).ok()?;
    registry()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(index)
        .cloned()
}

pub fn potion_id(name: &str) -> Option<i32> {
    let name = super::full_name(name);
    POTIONS
        .iter()
        .position(|entry| *entry == name)
        .map(|index| index as i32)
}

pub fn potion_name(id: i32) -> Option<&'static str> {
    usize::try_from(id)
        .ok()
        .and_then(|index| POTIONS.get(index).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_ids_follow_the_sorted_registry() {
        assert_eq!(enchantment_id("minecraft:aqua_affinity"), Some(0));
        assert_eq!(enchantment_id("silk_touch"), Some(34));
        assert_eq!(enchantment_name(13).as_deref(), Some("minecraft:fortune"));
        let mut sorted = VANILLA_ENCHANTMENTS.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, VANILLA_ENCHANTMENTS);
        assert_eq!(potion_id("water"), Some(0));
        assert_eq!(potion_name(3), Some("minecraft:awkward"));
    }
}
