//! Logros del data pack (`advancement/*.json`): criterios con su disparador,
//! requisitos, recompensas y lo que se enseña en la pantalla de logros.

/// Rango de cantidad de un predicado (`MinMaxBounds.Ints`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bounds {
    pub min: Option<i32>,
    pub max: Option<i32>,
}

impl Bounds {
    pub fn matches(self, value: i32) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }
}

/// Predicado de objeto (`ItemPredicate`): qué objetos y cuántos. Si el predicado del
/// data pack pide algo que aquí no se entiende (componentes, encantamientos...),
/// `unsupported` queda a verdadero y nunca se cumple.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemPredicate {
    /// Ids de objeto admitidos (ya con los tags expandidos); `None` es cualquiera.
    pub items: Option<Vec<i32>>,
    pub count: Bounds,
    pub unsupported: bool,
}

impl ItemPredicate {
    pub fn matches(&self, item_id: i32, count: i32) -> bool {
        !self.unsupported
            && self
                .items
                .as_ref()
                .is_none_or(|items| items.binary_search(&item_id).is_ok())
            && self.count.matches(count)
    }
}

/// Disparadores que el servidor sabe detectar. El resto (`Unsupported`) nunca se cumple
/// hasta que exista su sistema (criaturas, dimensiones...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    InventoryChanged { items: Vec<ItemPredicate> },
    RecipeUnlocked { recipe: String },
    RecipeCrafted { recipe: String, ingredients: Vec<ItemPredicate> },
    PlacedBlock { blocks: Option<Vec<String>> },
    ConsumeItem { item: Option<ItemPredicate> },
    EnchantedItem { item: Option<ItemPredicate>, levels: Bounds },
    FilledBucket { item: Option<ItemPredicate> },
    BrewedPotion { potion: Option<String> },
    Tick,
    Impossible,
    Unsupported(String),
}

/// Lo que pasa en el juego y puede cumplir criterios.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressEvent<'a> {
    /// El inventario cambió; van todas las pilas (objeto, cantidad).
    InventoryChanged { items: &'a [(i32, i32)] },
    RecipeUnlocked { recipe: &'a str },
    RecipeCrafted { recipe: &'a str, ingredients: &'a [i32] },
    PlacedBlock { block: &'a str },
    ConsumeItem { item: i32 },
    EnchantedItem { item: i32, levels: i32 },
    FilledBucket { item: i32 },
    BrewedPotion { potion: &'a str },
    Tick,
}

impl Trigger {
    /// ¿Cumple este suceso el criterio?
    pub fn matches(&self, event: &ProgressEvent) -> bool {
        match (self, event) {
            (Self::InventoryChanged { items: wanted }, ProgressEvent::InventoryChanged { items }) => {
                if wanted.is_empty() {
                    return true;
                }
                wanted
                    .iter()
                    .all(|predicate| items.iter().any(|(id, count)| predicate.matches(*id, *count)))
            }
            (Self::RecipeUnlocked { recipe: wanted }, ProgressEvent::RecipeUnlocked { recipe }) => {
                wanted == recipe
            }
            (
                Self::RecipeCrafted {
                    recipe: wanted,
                    ingredients: wanted_ingredients,
                },
                ProgressEvent::RecipeCrafted { recipe, ingredients },
            ) => {
                wanted == recipe
                    && wanted_ingredients
                        .iter()
                        .all(|predicate| ingredients.iter().any(|id| predicate.matches(*id, 1)))
            }
            (Self::PlacedBlock { blocks }, ProgressEvent::PlacedBlock { block }) => blocks
                .as_ref()
                .is_none_or(|blocks| blocks.iter().any(|wanted| wanted == block)),
            (Self::ConsumeItem { item: wanted }, ProgressEvent::ConsumeItem { item }) => wanted
                .as_ref()
                .is_none_or(|predicate| predicate.matches(*item, 1)),
            (Self::EnchantedItem { item: wanted, levels: bounds }, ProgressEvent::EnchantedItem { item, levels }) => {
                wanted
                    .as_ref()
                    .is_none_or(|predicate| predicate.matches(*item, 1))
                    && bounds.matches(*levels)
            }
            (Self::FilledBucket { item: wanted }, ProgressEvent::FilledBucket { item }) => wanted
                .as_ref()
                .is_none_or(|predicate| predicate.matches(*item, 1)),
            (Self::BrewedPotion { potion: wanted }, ProgressEvent::BrewedPotion { potion }) => {
                wanted.as_deref().is_none_or(|wanted| wanted == *potion)
            }
            (Self::Tick, ProgressEvent::Tick) => true,
            _ => false,
        }
    }
}

/// Marco del logro (`AdvancementType`): tarea, meta o desafío.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Frame {
    #[default]
    Task,
    Challenge,
    Goal,
}

impl Frame {
    /// Id de red (`AdvancementType` por ordinal: task, challenge, goal).
    pub fn id(self) -> i32 {
        match self {
            Self::Task => 0,
            Self::Challenge => 1,
            Self::Goal => 2,
        }
    }
}

/// Lo que se ve en la pantalla de logros (`DisplayInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    /// Textos en JSON tal como vienen del data pack (`{"translate": "..."}`).
    pub title: serde_json::Value,
    pub description: serde_json::Value,
    /// Objeto del icono (id de red) y cantidad.
    pub icon: (i32, i32),
    pub frame: Frame,
    pub background: Option<String>,
    pub show_toast: bool,
    pub announce_to_chat: bool,
    pub hidden: bool,
    /// Posición en el árbol (`TreeNodePosition`).
    pub x: f32,
    pub y: f32,
}

/// Recompensas (`AdvancementRewards`): recetas y experiencia.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rewards {
    pub recipes: Vec<String>,
    pub experience: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdvancementDef {
    /// `minecraft:story/mine_stone`.
    pub id: String,
    pub parent: Option<String>,
    pub display: Option<Display>,
    pub criteria: Vec<(String, Trigger)>,
    /// Grupos de criterios: basta uno de cada grupo (`AdvancementRequirements`).
    pub requirements: Vec<Vec<String>>,
    pub rewards: Rewards,
    pub sends_telemetry: bool,
}

impl AdvancementDef {
    /// ¿Está hecho con estos criterios cumplidos?
    pub fn is_done(&self, done: &[String]) -> bool {
        !self.requirements.is_empty()
            && self
                .requirements
                .iter()
                .all(|group| group.iter().any(|criterion| done.contains(criterion)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn predicate(items: Vec<i32>) -> ItemPredicate {
        ItemPredicate {
            items: Some(items),
            ..ItemPredicate::default()
        }
    }

    #[test]
    fn inventory_changed_needs_every_predicate() {
        let trigger = Trigger::InventoryChanged {
            items: vec![predicate(vec![5]), predicate(vec![7, 8])],
        };
        assert!(!trigger.matches(&ProgressEvent::InventoryChanged { items: &[(5, 1)] }));
        assert!(trigger.matches(&ProgressEvent::InventoryChanged {
            items: &[(5, 1), (8, 3)]
        }));
        assert!(!trigger.matches(&ProgressEvent::Tick));
        let unsupported = ItemPredicate {
            unsupported: true,
            ..ItemPredicate::default()
        };
        assert!(!unsupported.matches(5, 1));
    }

    #[test]
    fn requirements_are_and_of_or_groups() {
        let def = AdvancementDef {
            id: "minecraft:test".into(),
            parent: None,
            display: None,
            criteria: Vec::new(),
            requirements: vec![vec!["a".into(), "b".into()], vec!["c".into()]],
            rewards: Rewards::default(),
            sends_telemetry: false,
        };
        assert!(!def.is_done(&["a".into()]));
        assert!(def.is_done(&["b".into(), "c".into()]));
    }
}
