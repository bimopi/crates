//! Propiedades fijas de los objetos de 26.3: las que vanilla pone con
//! `Item.Properties` (pila máxima, durabilidad, encantabilidad, casilla de
//! equipo, material de reparación, resto al fabricar, combustible y compostaje).
//!
//! La tabla sale de `Items.java` con `tools/gen_item_properties.py` y se indexa
//! con el id de protocolo, igual que `item_names`.

use super::item_properties_table::ITEM_PROPERTIES;

/// Casilla de equipo de un objeto equipable (`EquipmentSlot`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipSlot {
    Mainhand,
    Offhand,
    Feet,
    Legs,
    Chest,
    Head,
    Body,
    Saddle,
}

/// Lo que dice `Item.Properties` de un objeto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemProperties {
    /// `max_stack_size`: 64, 16 o 1.
    pub max_stack: i32,
    /// `max_damage`; 0 si el objeto no se gasta.
    pub max_damage: i32,
    /// Valor de `enchantable`; 0 si no se encanta en la mesa.
    pub enchantable: i32,
    pub slot: Option<EquipSlot>,
    /// 0 común, 1 poco común, 2 raro, 3 épico.
    pub rarity: u8,
    /// Objeto (`minecraft:x`) o tag (`#minecraft:x`) que lo repara en el yunque.
    pub repair: Option<&'static str>,
    /// Objeto que queda en la rejilla al fabricar con él (el cubo de la leche...).
    pub remainder: Option<&'static str>,
    /// Tics que arde en un horno normal; 0 si no es combustible.
    pub fuel: i32,
    /// Probabilidad en % de subir un nivel del compostador; 0 si no se composta.
    pub compost: i32,
    pub fire_resistant: bool,
}

impl ItemProperties {
    pub const DEFAULT: Self = Self {
        max_stack: 64,
        max_damage: 0,
        enchantable: 0,
        slot: None,
        rarity: 0,
        repair: None,
        remainder: None,
        fuel: 0,
        compost: 0,
        fire_resistant: false,
    };
}

/// Propiedades del objeto con ese id; las de por defecto si no existe.
pub fn item_properties(id: i32) -> &'static ItemProperties {
    usize::try_from(id)
        .ok()
        .and_then(|index| ITEM_PROPERTIES.get(index))
        .unwrap_or(&ItemProperties::DEFAULT)
}

/// Pila máxima del objeto (`max_stack_size`).
pub fn max_stack_size(id: i32) -> i32 {
    item_properties(id).max_stack
}

/// Durabilidad máxima (`max_damage`); 0 si no tiene.
pub fn max_damage(id: i32) -> i32 {
    item_properties(id).max_damage
}

#[cfg(test)]
mod tests {
    use super::super::item_registry::{item_count, item_id};
    use super::*;

    fn props(name: &str) -> &'static ItemProperties {
        item_properties(item_id(name).expect(name))
    }

    #[test]
    fn the_table_has_one_row_per_item() {
        assert_eq!(ITEM_PROPERTIES.len(), item_count());
    }

    #[test]
    fn tools_and_armour_take_their_material() {
        let pick = props("diamond_pickaxe");
        assert_eq!((pick.max_stack, pick.max_damage, pick.enchantable), (1, 1561, 10));
        assert_eq!(pick.repair, Some("#minecraft:diamond_tool_materials"));
        let gold = props("golden_sword");
        assert_eq!((gold.max_damage, gold.enchantable), (32, 22));
        let helmet = props("iron_helmet");
        assert_eq!((helmet.max_damage, helmet.enchantable), (165, 9));
        assert_eq!(helmet.slot, Some(EquipSlot::Head));
        assert_eq!(props("netherite_chestplate").max_damage, 592);
        assert_eq!(props("elytra").max_damage, 432);
        assert_eq!(props("elytra").slot, Some(EquipSlot::Chest));
        assert_eq!(props("shears").max_damage, 238);
        assert_eq!(props("book").enchantable, 1);
    }

    #[test]
    fn stack_sizes_follow_vanilla() {
        assert_eq!(max_stack_size(item_id("stone").unwrap()), 64);
        assert_eq!(max_stack_size(item_id("ender_pearl").unwrap()), 16);
        assert_eq!(max_stack_size(item_id("oak_sign").unwrap()), 16);
        assert_eq!(max_stack_size(item_id("water_bucket").unwrap()), 1);
        assert_eq!(max_stack_size(item_id("shulker_box").unwrap()), 1);
        assert_eq!(max_stack_size(item_id("red_shulker_box").unwrap()), 1);
        assert_eq!(max_stack_size(item_id("enchanted_book").unwrap()), 1);
    }

    #[test]
    fn fuel_remainders_and_composting() {
        assert_eq!(props("coal").fuel, 1600);
        assert_eq!(props("lava_bucket").fuel, 20000);
        assert_eq!(props("lava_bucket").remainder, Some("minecraft:bucket"));
        assert_eq!(props("stick").fuel, 100);
        assert_eq!(props("stone").fuel, 0);
        assert_eq!(props("apple").compost, 65);
    }
}
