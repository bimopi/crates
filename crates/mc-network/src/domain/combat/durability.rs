//! Durabilidad (`max_damage` / `damage`) y tamaño máximo de pila de cada objeto.
//! Sin encantamientos aún: Irrompibilidad no reduce el desgaste.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::{armor, table, TOOL_MATERIALS};
use crate::domain::ItemStack;

/// Tamaño de pila de casi todos los objetos.
pub const DEFAULT_MAX_STACK: i32 = 64;

/// Durabilidad máxima del objeto, si se gasta.
pub fn max_damage(item_id: i32) -> Option<i32> {
    static TABLE: OnceLock<HashMap<i32, i32>> = OnceLock::new();
    if let Some(piece) = armor::armor_piece(item_id) {
        return Some(piece.durability);
    }
    table(&TABLE, build_durability).get(&item_id).copied()
}

fn build_durability() -> Vec<(&'static str, i32)> {
    let mut out: Vec<(&'static str, i32)> = Vec::new();
    for (prefix, material) in TOOL_MATERIALS {
        for kind in ["sword", "shovel", "pickaxe", "axe", "hoe", "spear"] {
            out.push((Box::leak(format!("{prefix}_{kind}").into_boxed_str()), material.durability));
        }
    }
    out.extend([
        ("bow", 384),
        ("crossbow", 465),
        ("shield", 336),
        ("trident", 250),
        ("mace", 500),
        ("fishing_rod", 64),
        ("flint_and_steel", 64),
        ("shears", 238),
        ("elytra", 432),
        ("carrot_on_a_stick", 25),
        ("warped_fungus_on_a_stick", 100),
        ("brush", 64),
    ]);
    out
}

/// Tamaño máximo de pila (`max_stack_size`). Lo que se gasta va de uno en uno.
pub fn max_stack_size(item_id: i32) -> i32 {
    static TABLE: OnceLock<HashMap<i32, i32>> = OnceLock::new();
    if max_damage(item_id).is_some() {
        return 1;
    }
    table(&TABLE, build_stack_sizes)
        .get(&item_id)
        .copied()
        .unwrap_or(DEFAULT_MAX_STACK)
}

fn build_stack_sizes() -> Vec<(&'static str, i32)> {
    let mut out: Vec<(&'static str, i32)> = [
        ("ender_pearl", 16),
        ("snowball", 16),
        ("egg", 16),
        ("blue_egg", 16),
        ("brown_egg", 16),
        ("bucket", 16),
        ("honey_bottle", 16),
        ("armor_stand", 16),
        ("experience_bottle", 64),
        ("water_bucket", 1),
        ("lava_bucket", 1),
        ("milk_bucket", 1),
        ("potion", 1),
        ("splash_potion", 1),
        ("lingering_potion", 1),
        ("mushroom_stew", 1),
        ("rabbit_stew", 1),
        ("beetroot_soup", 1),
        ("suspicious_stew", 1),
        ("cake", 1),
        ("saddle", 1),
        ("totem_of_undying", 1),
        ("enchanted_book", 1),
        ("writable_book", 1),
        ("written_book", 1),
        ("minecart", 1),
    ]
    .into_iter()
    .collect();
    for wood in [
        "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak",
        "bamboo", "crimson", "warped",
    ] {
        out.push((Box::leak(format!("{wood}_sign").into_boxed_str()), 16));
        out.push((Box::leak(format!("{wood}_hanging_sign").into_boxed_str()), 16));
    }
    out
}

/// Lo que queda de una pila tras gastarla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wear {
    pub stack: ItemStack,
    /// Se rompió: la pila queda vacía y hay que avisar (sonido y partículas).
    pub broke: bool,
}

/// Gasta `amount` de la pila (`ItemStack.hurtAndBreak`). Lo que no se gasta no cambia.
pub fn wear(stack: ItemStack, amount: i32) -> Wear {
    let unchanged = Wear { stack, broke: false };
    if stack.is_empty() || amount <= 0 {
        return unchanged;
    }
    let Some(max) = max_damage(stack.item_id) else {
        return unchanged;
    };
    let damage = stack.damage + amount;
    if damage >= max {
        return Wear {
            stack: ItemStack::empty(),
            broke: true,
        };
    }
    Wear {
        stack: ItemStack { damage, ..stack },
        broke: false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::item;
    use super::*;

    #[test]
    fn tools_and_armor_have_their_vanilla_durability() {
        assert_eq!(max_damage(item("wooden_pickaxe")), Some(59));
        assert_eq!(max_damage(item("diamond_sword")), Some(1561));
        assert_eq!(max_damage(item("netherite_axe")), Some(2031));
        assert_eq!(max_damage(item("bow")), Some(384));
        assert_eq!(max_damage(item("iron_boots")), Some(195));
        assert_eq!(max_damage(item("stone")), None);
    }

    #[test]
    fn damageable_items_and_potions_do_not_stack() {
        assert_eq!(max_stack_size(item("iron_sword")), 1);
        assert_eq!(max_stack_size(item("potion")), 1);
        assert_eq!(max_stack_size(item("ender_pearl")), 16);
        assert_eq!(max_stack_size(item("oak_sign")), 16);
        assert_eq!(max_stack_size(item("stone")), 64);
    }

    #[test]
    fn a_tool_breaks_on_its_last_use() {
        let pick = ItemStack::one(item("golden_pickaxe"));
        let used = wear(pick, 1);
        assert_eq!(used.stack.damage, 1);
        assert!(!used.broke);
        let almost = ItemStack { damage: 31, ..pick };
        let broken = wear(almost, 1);
        assert!(broken.broke);
        assert!(broken.stack.is_empty());
        let stone = ItemStack::of(item("stone"));
        assert_eq!(wear(stone, 5).stack, stone);
    }
}
