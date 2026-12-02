//! Botín de criaturas (`minecraft:entities/*`) y experiencia de las menas, sobre las
//! mismas tablas cargadas para los bloques. Implementa el puerto `EntityDrops`.

use mc_loot::domain::{EntitySnapshot, LootContext, ToolSnapshot};
use mc_network::domain::ItemStack;
use mc_network::ports::{EntityDeath, EntityDrops};
use mc_registry::domain::item_registry;

use crate::loot_drops::LootBlockDrops;

/// Experiencia de las menas rotas a mano (`DropExperienceBlock` y `RedStoneOreBlock`).
pub fn ore_experience(block: &str) -> Option<(i32, i32)> {
    let bare = block.strip_prefix("minecraft:").unwrap_or(block);
    let bare = bare.strip_prefix("deepslate_").unwrap_or(bare);
    match bare {
        "coal_ore" => Some((0, 2)),
        "diamond_ore" | "emerald_ore" => Some((3, 7)),
        "lapis_ore" | "nether_quartz_ore" => Some((2, 5)),
        "redstone_ore" => Some((1, 5)),
        "nether_gold_ore" => Some((0, 1)),
        _ => None,
    }
}

impl EntityDrops for LootBlockDrops {
    fn drops(&self, death: &EntityDeath) -> Option<Vec<ItemStack>> {
        let table = format!("minecraft:entities/{}", death.entity_type);
        if !self.tables.contains(&table) {
            return None;
        }
        let mut this = EntitySnapshot {
            entity_type: format!("minecraft:{}", death.entity_type),
            on_fire: death.on_fire,
            baby: death.baby,
            ..EntitySnapshot::default()
        };
        if death.entity_type == "sheep" {
            // Las ovejas del servidor son blancas y nadie las esquila aún.
            this.components.push(("minecraft:sheep/color".into(), "white".into()));
            this.sheared = Some(false);
        }
        let attacker = death.direct_attacker.map(|kind| EntitySnapshot {
            entity_type: format!("minecraft:{kind}"),
            mainhand: death.weapon.and_then(weapon_snapshot),
            ..EntitySnapshot::default()
        });
        let context = LootContext {
            this_entity: Some(&this),
            attacker: attacker.as_ref(),
            killed_by_player: death.killed_by_player,
            has_entity: true,
            ..LootContext::default()
        };
        let stacks = {
            let mut random = self
                .random
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.tables.roll(&table, &context, &mut *random)?
        };
        Some(
            stacks
                .into_iter()
                .filter_map(|stack| {
                    item_registry::item_id(&stack.item).map(|item_id| ItemStack::new(item_id, stack.count))
                })
                .collect(),
        )
    }
}

/// Arma del atacante para la tabla: nombre y encantamientos (`minecraft:looting`...).
fn weapon_snapshot(stack: ItemStack) -> Option<ToolSnapshot> {
    let name = item_registry::item_name(stack.item_id)?;
    Some(ToolSnapshot {
        item: format!("minecraft:{name}"),
        enchantments: stack.enchantments().0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn drops() -> Option<LootBlockDrops> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../original/src/data/minecraft");
        root.is_dir().then(|| LootBlockDrops::load(&root).expect("carga").0)
    }

    fn death<'a>(kind: &'a str, by_player: bool, on_fire: bool) -> EntityDeath<'a> {
        EntityDeath {
            entity_type: kind,
            killed_by_player: by_player,
            weapon: None,
            on_fire,
            baby: false,
            damage_type: "minecraft:player_attack",
            direct_attacker: by_player.then_some("player"),
        }
    }

    #[test]
    fn mobs_drop_their_vanilla_loot() {
        let Some(drops) = drops() else { return };
        let bone = item_registry::item_id("bone").unwrap();
        let arrow = item_registry::item_id("arrow").unwrap();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..50 {
            for stack in drops.drops(&death("skeleton", true, false)).unwrap() {
                seen.insert(stack.item_id);
            }
        }
        assert!(seen.contains(&bone) && seen.contains(&arrow));
        let cooked = item_registry::item_id("cooked_porkchop").unwrap();
        let burnt: Vec<i32> = (0..20)
            .flat_map(|_| EntityDrops::drops(&drops, &death("pig", false, true)).unwrap())
            .map(|stack| stack.item_id)
            .collect();
        assert!(burnt.contains(&cooked));
        let wool = item_registry::item_id("white_wool").unwrap();
        let sheep = EntityDrops::drops(&drops, &death("sheep", false, false)).unwrap();
        assert!(sheep.iter().any(|stack| stack.item_id == wool));
        assert!(EntityDrops::drops(&drops, &death("dragon_of_nowhere", true, false)).is_none());
    }

    #[test]
    fn looting_on_the_weapon_adds_rotten_flesh() {
        let Some(drops) = drops() else { return };
        let flesh = item_registry::item_id("rotten_flesh").unwrap();
        let sword = item_registry::item_id("diamond_sword").unwrap();
        let mut enchantments = mc_network::domain::components::Enchantments::default();
        enchantments.set("looting", 3);
        let mut plain = death("zombie", true, false);
        plain.weapon = Some(ItemStack::one(sword));
        let mut with_looting = death("zombie", true, false);
        with_looting.weapon = Some(ItemStack::one(sword).with_enchantments(enchantments));
        let count = |death: &EntityDeath| {
            (0..400)
                .flat_map(|_| EntityDrops::drops(&drops, death).unwrap())
                .filter(|stack| stack.item_id == flesh)
                .map(|stack| stack.count)
                .sum::<i32>()
        };
        let bare = count(&plain);
        let extra = count(&with_looting);
        assert!(extra > bare + bare / 2, "sin saqueo {bare}, con saqueo III {extra}");
    }

    #[test]
    fn ores_give_their_experience_range() {
        assert_eq!(ore_experience("minecraft:diamond_ore"), Some((3, 7)));
        assert_eq!(ore_experience("minecraft:deepslate_coal_ore"), Some((0, 2)));
        assert_eq!(ore_experience("minecraft:iron_ore"), None);
    }
}
