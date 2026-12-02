//! Piezas de armadura y sus puntos (`ArmorMaterials`, `ArmorType`).

use std::collections::HashMap;
use std::sync::OnceLock;

use super::table;
use crate::domain::ItemStack;

/// Hueco de la armadura en el orden del inventario de la sesión: pies, piernas, pecho, cabeza.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmorSlot {
    Feet = 0,
    Legs = 1,
    Chest = 2,
    Head = 3,
}

/// Lo que da una pieza de armadura puesta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArmorPiece {
    pub slot: ArmorSlot,
    pub defense: f32,
    pub toughness: f32,
    pub knockback_resistance: f32,
    pub durability: i32,
}

/// Suma de la armadura puesta: lo que usa `CombatRules.getDamageAfterAbsorb`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArmorTotals {
    pub defense: f32,
    pub toughness: f32,
    pub knockback_resistance: f32,
}

/// (prefijo, multiplicador de durabilidad, defensa pies/piernas/pecho/cabeza, dureza, resistencia al empuje)
const MATERIALS: [(&str, i32, [f32; 4], f32, f32); 7] = [
    ("leather", 5, [1.0, 2.0, 3.0, 1.0], 0.0, 0.0),
    ("copper", 11, [1.0, 3.0, 4.0, 2.0], 0.0, 0.0),
    ("chainmail", 15, [1.0, 4.0, 5.0, 2.0], 0.0, 0.0),
    ("iron", 15, [2.0, 5.0, 6.0, 2.0], 0.0, 0.0),
    ("golden", 7, [1.0, 3.0, 5.0, 2.0], 0.0, 0.0),
    ("diamond", 33, [3.0, 6.0, 8.0, 3.0], 2.0, 0.0),
    ("netherite", 37, [3.0, 6.0, 8.0, 3.0], 3.0, 0.1),
];

/// (sufijo, hueco, durabilidad por unidad de `ArmorType`)
const PIECES: [(&str, ArmorSlot, i32); 4] = [
    ("boots", ArmorSlot::Feet, 13),
    ("leggings", ArmorSlot::Legs, 15),
    ("chestplate", ArmorSlot::Chest, 16),
    ("helmet", ArmorSlot::Head, 11),
];

/// La pieza que es este objeto, si es armadura.
pub fn armor_piece(item_id: i32) -> Option<ArmorPiece> {
    static TABLE: OnceLock<HashMap<i32, ArmorPiece>> = OnceLock::new();
    table(&TABLE, build).get(&item_id).copied()
}

fn build() -> Vec<(&'static str, ArmorPiece)> {
    let mut out = Vec::new();
    for (prefix, multiplier, defense, toughness, resistance) in MATERIALS {
        for (suffix, slot, unit) in PIECES {
            let name: &'static str = Box::leak(format!("{prefix}_{suffix}").into_boxed_str());
            out.push((
                name,
                ArmorPiece {
                    slot,
                    defense: defense[slot as usize],
                    toughness,
                    knockback_resistance: resistance,
                    durability: unit * multiplier,
                },
            ));
        }
    }
    // El caparazón de tortuga: solo casco, con el material `TURTLE_SCUTE`.
    out.push((
        "turtle_helmet",
        ArmorPiece {
            slot: ArmorSlot::Head,
            defense: 2.0,
            toughness: 0.0,
            knockback_resistance: 0.0,
            durability: 11 * 25,
        },
    ));
    out
}

/// Suma de las cuatro piezas en orden pies, piernas, pecho y cabeza. Una pieza puesta
/// en el hueco que no le toca no cuenta (el cliente no deja, pero un paquete sí).
pub fn totals(armor: &[ItemStack; 4]) -> ArmorTotals {
    let mut out = ArmorTotals::default();
    for (index, stack) in armor.iter().enumerate() {
        if stack.is_empty() {
            continue;
        }
        if let Some(piece) = armor_piece(stack.item_id) {
            if piece.slot as usize == index {
                out.defense += piece.defense;
                out.toughness += piece.toughness;
                out.knockback_resistance += piece.knockback_resistance;
            }
        }
    }
    out
}

/// Desgaste de cada pieza al recibir `damage` (`LivingEntity.hurtArmor`): un cuarto
/// del daño, al menos 1.
pub fn wear_from_damage(damage: f32) -> i32 {
    if damage <= 0.0 {
        return 0;
    }
    ((damage / 4.0) as i32).max(1)
}

#[cfg(test)]
mod tests {
    use super::super::item;
    use super::*;

    #[test]
    fn a_full_diamond_set_gives_twenty_points_and_eight_toughness() {
        let set = [
            ItemStack::one(item("diamond_boots")),
            ItemStack::one(item("diamond_leggings")),
            ItemStack::one(item("diamond_chestplate")),
            ItemStack::one(item("diamond_helmet")),
        ];
        let totals = totals(&set);
        assert_eq!(totals.defense, 20.0);
        assert_eq!(totals.toughness, 8.0);
        assert_eq!(
            armor_piece(item("diamond_chestplate")).unwrap().durability,
            528
        );
        assert_eq!(armor_piece(item("leather_helmet")).unwrap().durability, 55);
    }

    #[test]
    fn netherite_resists_knockback_and_misplaced_pieces_do_not_count() {
        let mut set = [ItemStack::empty(); 4];
        set[2] = ItemStack::one(item("netherite_chestplate"));
        let totals = totals(&set);
        assert!((totals.knockback_resistance - 0.1).abs() < 1e-6);
        set[2] = ItemStack::one(item("iron_helmet"));
        assert_eq!(super::totals(&set).defense, 0.0);
    }

    #[test]
    fn armor_wear_is_a_quarter_of_the_damage_but_at_least_one() {
        assert_eq!(wear_from_damage(0.0), 0);
        assert_eq!(wear_from_damage(2.0), 1);
        assert_eq!(wear_from_damage(9.0), 2);
    }
}
