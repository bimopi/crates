//! Estadísticas del jugador (`ServerStatsCounter`): cada una es un tipo (minado,
//! fabricado, usado...) y un valor del registro correspondiente, o una de las
//! personalizadas (`custom`: tiempo jugado, saltos, cofres abiertos...).

use std::collections::BTreeMap;

/// Tipos de estadística en orden de registro (`Stats.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StatType {
    Mined,
    Crafted,
    Used,
    Broken,
    PickedUp,
    Dropped,
    Killed,
    KilledBy,
    Custom,
}

impl StatType {
    pub const ALL: [StatType; 9] = [
        Self::Mined,
        Self::Crafted,
        Self::Used,
        Self::Broken,
        Self::PickedUp,
        Self::Dropped,
        Self::Killed,
        Self::KilledBy,
        Self::Custom,
    ];

    /// Id del registro `stat_type`.
    pub fn id(self) -> i32 {
        Self::ALL.iter().position(|kind| *kind == self).unwrap_or(0) as i32
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Mined => "mined",
            Self::Crafted => "crafted",
            Self::Used => "used",
            Self::Broken => "broken",
            Self::PickedUp => "picked_up",
            Self::Dropped => "dropped",
            Self::Killed => "killed",
            Self::KilledBy => "killed_by",
            Self::Custom => "custom",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.name() == name)
    }
}

/// Estadísticas personalizadas en orden de registro (`custom_stat`).
pub const CUSTOM_STATS: &[&str] = &[
    "leave_game", "play_time", "total_world_time", "time_since_death", "time_since_rest",
    "sneak_time", "walk_one_cm", "crouch_one_cm", "sprint_one_cm", "walk_on_water_one_cm",
    "fall_one_cm", "climb_one_cm", "fly_one_cm", "walk_under_water_one_cm", "minecart_one_cm",
    "boat_one_cm", "pig_one_cm", "happy_ghast_one_cm", "horse_one_cm", "aviate_one_cm",
    "swim_one_cm", "strider_one_cm", "nautilus_one_cm", "jump", "drop", "damage_dealt",
    "damage_dealt_absorbed", "damage_dealt_resisted", "damage_taken", "damage_blocked_by_shield",
    "damage_absorbed", "damage_resisted", "deaths", "mob_kills", "animals_bred", "player_kills",
    "fish_caught", "talked_to_villager", "traded_with_villager", "eat_cake_slice",
    "fill_cauldron", "use_cauldron", "clean_armor", "clean_banner", "clean_shulker_box",
    "interact_with_brewingstand", "interact_with_beacon", "inspect_dropper", "inspect_hopper",
    "inspect_dispenser", "play_noteblock", "tune_noteblock", "pot_flower",
    "trigger_trapped_chest", "open_enderchest", "enchant_item", "play_record",
    "interact_with_furnace", "interact_with_crafting_table", "open_chest", "sleep_in_bed",
    "sleep_in_straw_bed", "open_shulker_box", "open_barrel", "interact_with_blast_furnace",
    "interact_with_smoker", "interact_with_lectern", "interact_with_campfire",
    "interact_with_cartography_table", "interact_with_loom", "interact_with_stonecutter",
    "bell_ring", "raid_trigger", "raid_win", "interact_with_anvil", "interact_with_grindstone",
    "target_hit", "interact_with_smithing_table",
];

/// Id de red de una estadística personalizada.
pub fn custom_stat_id(name: &str) -> Option<i32> {
    let name = name.strip_prefix("minecraft:").unwrap_or(name);
    CUSTOM_STATS.iter().position(|stat| *stat == name).map(|index| index as i32)
}

/// Una estadística: tipo y el id de red de lo que cuenta (objeto, bloque o
/// estadística personalizada).
pub type StatKey = (StatType, i32);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    values: BTreeMap<StatKey, i32>,
    /// Cambiadas desde el último envío al cliente.
    dirty: Vec<StatKey>,
}

impl Stats {
    pub fn get(&self, key: StatKey) -> i32 {
        self.values.get(&key).copied().unwrap_or(0)
    }

    pub fn set(&mut self, key: StatKey, value: i32) {
        self.values.insert(key, value);
        if !self.dirty.contains(&key) {
            self.dirty.push(key);
        }
    }

    /// `awardStat`: suma sin desbordar.
    pub fn add(&mut self, key: StatKey, amount: i32) {
        if amount == 0 {
            return;
        }
        let value = self.get(key).saturating_add(amount);
        self.set(key, value);
    }

    pub fn add_custom(&mut self, name: &str, amount: i32) {
        if let Some(id) = custom_stat_id(name) {
            self.add((StatType::Custom, id), amount);
        }
    }

    pub fn all(&self) -> impl Iterator<Item = (StatKey, i32)> + '_ {
        self.values.iter().map(|(key, value)| (*key, *value))
    }

    /// Lo cambiado desde la última vez (para `AwardStats`), y lo deja limpio.
    pub fn take_dirty(&mut self) -> Vec<(StatKey, i32)> {
        let keys = std::mem::take(&mut self.dirty);
        keys.into_iter().map(|key| (key, self.get(key))).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_follow_the_registry() {
        assert_eq!(StatType::Mined.id(), 0);
        assert_eq!(StatType::Custom.id(), 8);
        assert_eq!(custom_stat_id("leave_game"), Some(0));
        assert_eq!(custom_stat_id("minecraft:play_time"), Some(1));
        assert_eq!(custom_stat_id("open_chest"), Some(59));
        assert_eq!(custom_stat_id("interact_with_smithing_table"), Some(77));
    }

    #[test]
    fn stats_add_and_report_their_changes() {
        let mut stats = Stats::default();
        stats.add_custom("jump", 1);
        stats.add_custom("jump", 2);
        stats.add((StatType::Crafted, 10), 4);
        let dirty = stats.take_dirty();
        assert_eq!(dirty.len(), 2);
        assert!(dirty.contains(&((StatType::Custom, 23), 3)));
        assert!(stats.take_dirty().is_empty());
        assert_eq!(stats.get((StatType::Crafted, 10)), 4);
    }
}
