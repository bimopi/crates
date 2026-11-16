use super::condition::Condition;
use super::entry::Entry;
use super::modifier::Modifier;
use super::number::NumberProvider;

/// Grupo de entradas que se tira `rolls` veces (`LootPool`).
#[derive(Debug, Clone, PartialEq)]
pub struct LootPool {
    pub condition: Option<Condition>,
    pub entries: Vec<Entry>,
    pub modifiers: Vec<Modifier>,
    pub rolls: NumberProvider,
    pub bonus_rolls: NumberProvider,
}

/// Tabla de botín: grupos y modificadores que se aplican a todo lo que sale.
#[derive(Debug, Clone, PartialEq)]
pub struct LootTable {
    pub pools: Vec<LootPool>,
    pub modifiers: Vec<Modifier>,
}
