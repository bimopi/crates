//! Barras de jefe personalizadas (`CustomBossEvents` y `CustomBossEvent`): las que crea
//! `/bossbar`. Cada una tiene id, título, valor/máximo, color, estilo, visibilidad y los
//! jugadores que la ven.

use std::collections::BTreeMap;

use super::text::Text;

/// `BossEvent.BossBarColor`, en orden de id.
pub const BOSSBAR_COLORS: [&str; 7] = ["pink", "blue", "red", "green", "yellow", "purple", "white"];
/// `BossEvent.BossBarOverlay`, en orden de id.
pub const BOSSBAR_STYLES: [&str; 5] = ["progress", "notched_6", "notched_10", "notched_12", "notched_20"];

#[derive(Debug, Clone, PartialEq)]
pub struct BossBar {
    pub id: String,
    /// UUID de la barra en el paquete `BossEvent` (derivado del id).
    pub uuid: u128,
    pub name: Text,
    pub value: i32,
    pub max: i32,
    pub color: u8,
    pub style: u8,
    pub visible: bool,
    /// UUID de los jugadores que la ven.
    pub players: Vec<u128>,
}

impl BossBar {
    /// Progreso de 0 a 1 (`CustomBossEvent.getProgress`).
    pub fn progress(&self) -> f32 {
        if self.max <= 0 {
            0.0
        } else {
            (self.value as f32 / self.max as f32).clamp(0.0, 1.0)
        }
    }

    /// `CustomBossEvent.getDisplayName`: el título entre corchetes con su id al pasar el ratón.
    pub fn display_name(&self) -> Text {
        Text::literal("[")
            .append(self.name.clone())
            .append(Text::literal("]"))
            .on_hover(Text::literal(self.id.clone()))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BossBars {
    bars: BTreeMap<String, BossBar>,
}

/// UUID estable para una barra: la misma id da la misma barra tras reiniciar.
pub fn uuid_for(id: &str) -> u128 {
    // FNV-1a de 128 bits, con los bits de versión 4 y variante IETF.
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in id.bytes() {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    (hash & !(0xf << 76) | (0x4 << 76)) & !(0x3 << 62) | (0x2 << 62)
}

impl BossBars {
    pub fn get(&self, id: &str) -> Option<&BossBar> {
        self.bars.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut BossBar> {
        self.bars.get_mut(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &BossBar> {
        self.bars.values()
    }

    pub fn ids(&self) -> Vec<String> {
        self.bars.keys().cloned().collect()
    }

    pub fn add(&mut self, id: &str, name: Text) -> Option<&BossBar> {
        if self.bars.contains_key(id) {
            return None;
        }
        self.bars.insert(
            id.to_owned(),
            BossBar {
                id: id.to_owned(),
                uuid: uuid_for(id),
                name,
                value: 0,
                max: 100,
                color: 6,
                style: 0,
                visible: true,
                players: Vec::new(),
            },
        );
        self.bars.get(id)
    }

    pub fn remove(&mut self, id: &str) -> Option<BossBar> {
        self.bars.remove(id)
    }

    /// Barras que ve un jugador (para mandárselas al entrar).
    pub fn visible_to(&self, player: u128) -> Vec<&BossBar> {
        self.bars
            .values()
            .filter(|bar| bar.visible && bar.players.contains(&player))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_start_like_vanilla_and_report_progress() {
        let mut bars = BossBars::default();
        let bar = bars.add("minecraft:jefe", Text::literal("Jefe")).unwrap();
        assert_eq!((bar.value, bar.max, bar.color, bar.style, bar.visible), (0, 100, 6, 0, true));
        assert!(bars.add("minecraft:jefe", Text::literal("Otro")).is_none());
        let bar = bars.get_mut("minecraft:jefe").unwrap();
        bar.value = 25;
        assert_eq!(bar.progress(), 0.25);
        assert_eq!(uuid_for("minecraft:jefe"), uuid_for("minecraft:jefe"));
        assert_ne!(uuid_for("minecraft:jefe"), uuid_for("minecraft:otro"));
        assert_eq!((uuid_for("x") >> 76) & 0xf, 4);
    }
}
