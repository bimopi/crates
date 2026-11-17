//! Reglas de juego de 26.3 (`net.minecraft.world.level.gamerules.GameRules`): nombre,
//! tipo, valor por defecto y límites. Los nombres son los nuevos de 26.x
//! (`keep_inventory`), y `/gamerule` acepta también `minecraft:keep_inventory`.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleValue {
    Bool(bool),
    Int(i32),
}

impl RuleValue {
    /// Como `GameRule.serialize`: `true`/`false` o el número.
    pub fn serialize(&self) -> String {
        match self {
            RuleValue::Bool(value) => value.to_string(),
            RuleValue::Int(value) => value.to_string(),
        }
    }

    /// Resultado del comando (`GameRule.getCommandResult`): 1/0 o el número.
    pub fn command_result(&self) -> i32 {
        match self {
            RuleValue::Bool(value) => i32::from(*value),
            RuleValue::Int(value) => *value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameRuleSpec {
    pub id: &'static str,
    pub default: RuleValue,
    /// Límites de una regla entera.
    pub min: i32,
    pub max: i32,
}

const fn boolean(id: &'static str, default: bool) -> GameRuleSpec {
    GameRuleSpec {
        id,
        default: RuleValue::Bool(default),
        min: 0,
        max: 1,
    }
}

const fn integer(id: &'static str, default: i32, min: i32, max: i32) -> GameRuleSpec {
    GameRuleSpec {
        id,
        default: RuleValue::Int(default),
        min,
        max,
    }
}

/// Todas las reglas, en el orden de `GameRules.java`. `max_minecart_speed` depende de
/// una característica experimental y no se incluye.
pub const GAME_RULES: [GameRuleSpec; 58] = [
    boolean("advance_time", true),
    boolean("advance_weather", true),
    boolean("allow_entering_nether_using_portals", true),
    boolean("block_drops", true),
    boolean("block_explosion_drop_decay", true),
    boolean("command_blocks_work", true),
    boolean("command_block_output", true),
    boolean("drowning_damage", true),
    boolean("elytra_movement_check", true),
    boolean("ender_pearls_vanish_on_death", true),
    boolean("entity_drops", true),
    boolean("fall_damage", true),
    boolean("fire_damage", true),
    integer("fire_spread_radius_around_player", 128, -1, i32::MAX),
    boolean("forgive_dead_players", true),
    boolean("freeze_damage", true),
    boolean("global_sound_events", true),
    boolean("immediate_respawn", false),
    boolean("keep_inventory", false),
    boolean("lava_source_conversion", false),
    boolean("limited_crafting", false),
    boolean("locator_bar", true),
    boolean("log_admin_commands", true),
    integer("max_block_modifications", 32768, 1, i32::MAX),
    integer("max_command_forks", 65536, 0, i32::MAX),
    integer("max_command_sequence_length", 65536, 0, i32::MAX),
    integer("max_entity_cramming", 24, 0, i32::MAX),
    integer("max_snow_accumulation_height", 1, 0, 8),
    boolean("mob_drops", true),
    boolean("mob_explosion_drop_decay", true),
    boolean("mob_griefing", true),
    boolean("natural_health_regeneration", true),
    boolean("player_movement_check", true),
    integer("players_nether_portal_creative_delay", 0, 0, i32::MAX),
    integer("players_nether_portal_default_delay", 80, 0, i32::MAX),
    integer("players_sleeping_percentage", 100, 0, i32::MAX),
    boolean("projectiles_can_break_blocks", true),
    boolean("pvp", true),
    boolean("raids", true),
    integer("random_tick_speed", 3, 0, i32::MAX),
    boolean("reduced_debug_info", false),
    integer("respawn_radius", 10, 0, i32::MAX),
    boolean("send_command_feedback", true),
    boolean("show_advancement_messages", true),
    boolean("show_death_messages", true),
    boolean("spawner_blocks_work", true),
    boolean("spawn_mobs", true),
    boolean("spawn_monsters", true),
    boolean("spawn_patrols", true),
    boolean("spawn_phantoms", true),
    boolean("spawn_wandering_traders", true),
    boolean("spawn_wardens", true),
    boolean("spectators_generate_chunks", true),
    boolean("spread_vines", true),
    boolean("tnt_explodes", true),
    boolean("tnt_explosion_drop_decay", false),
    boolean("universal_anger", false),
    boolean("water_source_conversion", true),
];

pub fn spec(id: &str) -> Option<&'static GameRuleSpec> {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    GAME_RULES.iter().find(|rule| rule.id == id)
}

/// Valores actuales de las reglas. Solo se guardan las que se cambiaron.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameRules {
    values: BTreeMap<&'static str, RuleValue>,
}

impl GameRules {
    pub fn get(&self, id: &str) -> Option<RuleValue> {
        let spec = spec(id)?;
        Some(self.values.get(spec.id).copied().unwrap_or(spec.default))
    }

    pub fn bool(&self, id: &str) -> bool {
        matches!(self.get(id), Some(RuleValue::Bool(true)))
    }

    pub fn int(&self, id: &str) -> i32 {
        match self.get(id) {
            Some(RuleValue::Int(value)) => value,
            _ => 0,
        }
    }

    /// Cambia una regla. Devuelve falso si no existe o el valor es de otro tipo.
    pub fn set(&mut self, id: &str, value: RuleValue) -> bool {
        let Some(spec) = spec(id) else {
            return false;
        };
        let valid = match (spec.default, value) {
            (RuleValue::Bool(_), RuleValue::Bool(_)) => true,
            (RuleValue::Int(_), RuleValue::Int(number)) => number >= spec.min && number <= spec.max,
            _ => false,
        };
        if !valid {
            return false;
        }
        if value == spec.default {
            self.values.remove(spec.id);
        } else {
            self.values.insert(spec.id, value);
        }
        true
    }

    /// Las reglas cambiadas como `id=valor`, una por línea.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (id, value) in &self.values {
            out.push_str(id);
            out.push('=');
            out.push_str(&value.serialize());
            out.push('\n');
        }
        out
    }

    /// Lee el formato de `to_text`; lo que no se entiende se ignora.
    pub fn from_text(text: &str) -> Self {
        let mut rules = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((id, value)) = line.split_once('=') else {
                continue;
            };
            let value = match value.trim() {
                "true" => RuleValue::Bool(true),
                "false" => RuleValue::Bool(false),
                number => match number.parse() {
                    Ok(number) => RuleValue::Int(number),
                    Err(_) => continue,
                },
            };
            rules.set(id.trim(), value);
        }
        rules
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_changes_round_trip_through_text() {
        let mut rules = GameRules::default();
        assert!(!rules.bool("keep_inventory"));
        assert_eq!(rules.int("random_tick_speed"), 3);
        assert!(rules.set("minecraft:keep_inventory", RuleValue::Bool(true)));
        assert!(rules.set("random_tick_speed", RuleValue::Int(10)));
        assert!(!rules.set("random_tick_speed", RuleValue::Bool(true)));
        assert!(!rules.set("max_snow_accumulation_height", RuleValue::Int(9)));
        assert!(!rules.set("no_existe", RuleValue::Bool(true)));
        let text = rules.to_text();
        assert_eq!(GameRules::from_text(&text), rules);
        assert!(GameRules::from_text(&text).bool("keep_inventory"));
    }

    #[test]
    fn every_vanilla_rule_is_known() {
        assert!(spec("players_sleeping_percentage").is_some());
        assert!(spec("show_tags").is_none());
        assert_eq!(GAME_RULES.len(), 58);
    }
}
