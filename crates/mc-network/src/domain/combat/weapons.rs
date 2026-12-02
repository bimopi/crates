//! Daño y velocidad de ataque de cada arma o herramienta (`Items.java`, `ToolMaterial`).

use std::collections::HashMap;
use std::sync::OnceLock;

use super::{table, TOOL_MATERIALS};

/// Ataque base del jugador sin nada en la mano (`Attributes.ATTACK_DAMAGE`).
pub const BASE_ATTACK_DAMAGE: f32 = 1.0;
/// Velocidad de ataque base del jugador (`Attributes.ATTACK_SPEED`): 4 golpes por segundo.
pub const BASE_ATTACK_SPEED: f32 = 4.0;

/// Qué clase de arma es: decide el desgaste, el barrido y si desactiva escudos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponClass {
    Hand,
    Sword,
    Axe,
    Pickaxe,
    Shovel,
    Hoe,
    Trident,
    Mace,
}

/// Lo que aporta el objeto de la mano principal a un golpe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaponStats {
    pub class: WeaponClass,
    /// Daño total con el arma (el base del jugador ya sumado).
    pub attack_damage: f32,
    /// Golpes por segundo con el arma (el base ya sumado).
    pub attack_speed: f32,
    /// Desgaste por golpe a una entidad (`Weapon.itemDamagePerAttack`).
    pub wear_per_attack: i32,
    /// Desgaste por bloque roto (`Tool.damagePerBlock`).
    pub wear_per_block: i32,
    /// Segundos que deja inútil un escudo al golpearlo (`Weapon.disableBlockingForSeconds`).
    pub disables_shield_seconds: f32,
}

impl WeaponStats {
    /// Mano vacía o un objeto que no es arma.
    pub const HAND: WeaponStats = WeaponStats {
        class: WeaponClass::Hand,
        attack_damage: BASE_ATTACK_DAMAGE,
        attack_speed: BASE_ATTACK_SPEED,
        wear_per_attack: 0,
        wear_per_block: 0,
        disables_shield_seconds: 0.0,
    };

    /// Tics que tarda la barra de ataque en llenarse (`getCurrentItemAttackStrengthDelay`).
    pub fn cooldown_ticks(&self) -> f32 {
        20.0 / self.attack_speed
    }

    pub fn is_sword(&self) -> bool {
        self.class == WeaponClass::Sword
    }
}

/// Estadísticas del objeto de la mano. Lo que no es arma pega como la mano.
pub fn weapon_stats(item_id: i32) -> WeaponStats {
    static TABLE: OnceLock<HashMap<i32, WeaponStats>> = OnceLock::new();
    table(&TABLE, build)
        .get(&item_id)
        .copied()
        .unwrap_or(WeaponStats::HAND)
}

fn build() -> Vec<(&'static str, WeaponStats)> {
    // (clase, sufijo, daño base de la clase por material, velocidad) como en `Items.java`.
    // La velocidad del hacha y la azada cambia con el material: van aparte.
    let mut out = Vec::new();
    for (prefix, material) in TOOL_MATERIALS {
        let tool =
            |class, baseline: f32, speed: f32, per_attack, per_block, disables| WeaponStats {
                class,
                attack_damage: BASE_ATTACK_DAMAGE + baseline + material.damage_bonus,
                attack_speed: BASE_ATTACK_SPEED + speed,
                wear_per_attack: per_attack,
                wear_per_block: per_block,
                disables_shield_seconds: disables,
            };
        let (axe_damage, axe_speed) = match prefix {
            "wooden" => (6.0, -3.2),
            "stone" | "copper" => (7.0, -3.2),
            "iron" => (6.0, -3.1),
            "golden" => (6.0, -3.0),
            _ => (5.0, -3.0),
        };
        let (hoe_damage, hoe_speed) = match prefix {
            "wooden" | "golden" => (0.0, -3.0),
            "stone" | "copper" => (-1.0, -2.0),
            "iron" => (-2.0, -1.0),
            "diamond" => (-3.0, 0.0),
            _ => (-4.0, 0.0),
        };
        let names: [(&'static str, WeaponStats); 5] = [
            (
                leak(format!("{prefix}_sword")),
                tool(WeaponClass::Sword, 3.0, -2.4, 1, 2, 0.0),
            ),
            (
                leak(format!("{prefix}_shovel")),
                tool(WeaponClass::Shovel, 1.5, -3.0, 2, 1, 0.0),
            ),
            (
                leak(format!("{prefix}_pickaxe")),
                tool(WeaponClass::Pickaxe, 1.0, -2.8, 2, 1, 0.0),
            ),
            (
                leak(format!("{prefix}_axe")),
                tool(WeaponClass::Axe, axe_damage, axe_speed, 2, 1, 5.0),
            ),
            (
                leak(format!("{prefix}_hoe")),
                tool(WeaponClass::Hoe, hoe_damage, hoe_speed, 2, 1, 0.0),
            ),
        ];
        out.extend(names);
    }
    out.push((
        "trident",
        WeaponStats {
            class: WeaponClass::Trident,
            attack_damage: BASE_ATTACK_DAMAGE + 8.0,
            attack_speed: BASE_ATTACK_SPEED - 2.9,
            wear_per_attack: 1,
            wear_per_block: 2,
            disables_shield_seconds: 0.0,
        },
    ));
    out.push((
        "mace",
        WeaponStats {
            class: WeaponClass::Mace,
            attack_damage: BASE_ATTACK_DAMAGE + 5.0,
            attack_speed: BASE_ATTACK_SPEED - 3.4,
            wear_per_attack: 1,
            wear_per_block: 0,
            disables_shield_seconds: 0.0,
        },
    ));
    out
}

/// Los nombres se forman una sola vez al llenar la tabla perezosa.
fn leak(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

#[cfg(test)]
mod tests {
    use super::super::item;
    use super::*;

    #[test]
    fn swords_and_axes_match_vanilla() {
        let diamond_sword = weapon_stats(item("diamond_sword"));
        assert_eq!(diamond_sword.attack_damage, 7.0);
        assert!((diamond_sword.attack_speed - 1.6).abs() < 1e-5);
        assert_eq!(diamond_sword.wear_per_attack, 1);
        assert_eq!(diamond_sword.wear_per_block, 2);
        assert!((diamond_sword.cooldown_ticks() - 12.5).abs() < 1e-3);

        let stone_axe = weapon_stats(item("stone_axe"));
        assert_eq!(stone_axe.attack_damage, 9.0);
        assert!((stone_axe.attack_speed - 0.8).abs() < 1e-5);
        assert_eq!(stone_axe.disables_shield_seconds, 5.0);
        assert_eq!(weapon_stats(item("netherite_axe")).attack_damage, 10.0);
        assert_eq!(weapon_stats(item("wooden_sword")).attack_damage, 4.0);
        assert_eq!(weapon_stats(item("iron_pickaxe")).attack_damage, 4.0);
        assert_eq!(weapon_stats(item("netherite_hoe")).attack_damage, 1.0);
        assert_eq!(weapon_stats(item("netherite_hoe")).attack_speed, 4.0);
    }

    #[test]
    fn anything_else_hits_like_a_fist() {
        assert_eq!(weapon_stats(item("stone")), WeaponStats::HAND);
        assert_eq!(weapon_stats(0).cooldown_ticks(), 5.0);
    }
}
