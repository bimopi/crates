//! Combate de vanilla: armas, armadura, desgaste, tipos de daño y las fórmulas de
//! `Player.attack`, `LivingEntity.hurtServer` y `CombatRules`. Todo es puro: la
//! sesión y el tic del mundo deciden a quién se aplica.

pub mod armor;
pub mod damage;
pub mod durability;
pub mod enchantments;
pub mod packets;
pub mod rules;
pub mod shield;
pub mod weapons;

use std::collections::HashMap;
use std::sync::OnceLock;

/// Id de red de un objeto por su nombre (sin `minecraft:`), del registro de 26.3.
pub(crate) fn item(name: &str) -> i32 {
    mc_registry::domain::item_registry::item_id(name)
        .unwrap_or_else(|| panic!("objeto desconocido en el registro de 26.3: {name}"))
}

/// Tabla perezosa de objeto → dato, construida por nombre la primera vez.
pub(crate) fn table<V: Copy + 'static>(
    cell: &'static OnceLock<HashMap<i32, V>>,
    build: impl FnOnce() -> Vec<(&'static str, V)>,
) -> &'static HashMap<i32, V> {
    cell.get_or_init(|| {
        build()
            .into_iter()
            .map(|(name, value)| (item(name), value))
            .collect()
    })
}

/// Los siete materiales de herramienta de 26.3 (`ToolMaterial`), con el prefijo del nombre.
pub(crate) const TOOL_MATERIALS: [(&str, ToolMaterial); 7] = [
    (
        "wooden",
        ToolMaterial {
            durability: 59,
            damage_bonus: 0.0,
        },
    ),
    (
        "stone",
        ToolMaterial {
            durability: 131,
            damage_bonus: 1.0,
        },
    ),
    (
        "copper",
        ToolMaterial {
            durability: 190,
            damage_bonus: 1.0,
        },
    ),
    (
        "iron",
        ToolMaterial {
            durability: 250,
            damage_bonus: 2.0,
        },
    ),
    (
        "golden",
        ToolMaterial {
            durability: 32,
            damage_bonus: 0.0,
        },
    ),
    (
        "diamond",
        ToolMaterial {
            durability: 1561,
            damage_bonus: 3.0,
        },
    ),
    (
        "netherite",
        ToolMaterial {
            durability: 2031,
            damage_bonus: 4.0,
        },
    ),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ToolMaterial {
    pub durability: i32,
    pub damage_bonus: f32,
}
