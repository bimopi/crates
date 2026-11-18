use super::entity::EntitySnapshot;
use crate::ports::WorldView;

/// Herramienta con la que se rompe: nombre del objeto y nivel de cada encantamiento.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolSnapshot {
    pub item: String,
    pub enchantments: Vec<(String, i32)>,
}

impl ToolSnapshot {
    pub fn plain(item: impl Into<String>) -> Self {
        Self {
            item: item.into(),
            enchantments: Vec::new(),
        }
    }

    /// Nivel del encantamiento, 0 si no lo tiene.
    pub fn level(&self, enchantment: &str) -> i32 {
        self.enchantments
            .iter()
            .find(|(name, _)| name == enchantment)
            .map_or(0, |(_, level)| *level)
    }
}

/// Bloque por nombre y propiedades de su estado (`blocks.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BlockSnapshot {
    pub name: String,
    pub properties: Vec<(String, String)>,
}

impl BlockSnapshot {
    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

/// Parámetros de una tirada (`LootParams`). Lo que falta vale como en vanilla
/// cuando el parámetro no está: sin herramienta no hay encantamientos, sin radio
/// de explosión todo sobrevive.
#[derive(Clone, Copy, Default)]
pub struct LootContext<'a> {
    pub tool: Option<&'a ToolSnapshot>,
    pub block: Option<&'a BlockSnapshot>,
    pub explosion_radius: Option<f32>,
    /// Hay una entidad que provoca la tirada (`this`): el jugador que rompe.
    pub has_entity: bool,
    pub world: Option<&'a dyn WorldView>,
    pub luck: f32,
    /// La criatura que muere (`this` en las tablas de entidades).
    pub this_entity: Option<&'a EntitySnapshot>,
    /// Quien la mató (`attacker` y `direct_attacker`).
    pub attacker: Option<&'a EntitySnapshot>,
    /// La mató un jugador o la golpeó hace poco (`killed_by_player`).
    pub killed_by_player: bool,
}

impl<'a> LootContext<'a> {
    pub fn enchantment_level(&self, enchantment: &str) -> i32 {
        self.tool.map_or(0, |tool| tool.level(enchantment))
    }
}
