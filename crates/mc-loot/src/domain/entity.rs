//! Botín de criaturas: la entidad que muere, su atacante y los predicados de entidad
//! (`EntityPredicate` reducido a lo que usan las tablas de 26.3).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::condition::ToolPredicate;
use super::context::{LootContext, ToolSnapshot};

/// Una entidad tal como la ve el botín.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EntitySnapshot {
    /// Id del tipo, con espacio de nombres (`minecraft:zombie`).
    pub entity_type: String,
    pub on_fire: bool,
    pub baby: bool,
    /// Componentes de la entidad (`minecraft:sheep/color` → `white`).
    pub components: Vec<(String, String)>,
    /// Oveja esquilada (`type_specific/sheep`), si es una oveja.
    pub sheared: Option<bool>,
    /// Lo que lleva en la mano principal (el arma del que mata).
    pub mainhand: Option<ToolSnapshot>,
}

/// A quién mira la condición (`LootContext.EntityTarget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityTarget {
    This,
    Attacker,
    DirectAttacker,
    AttackingPlayer,
}

impl EntityTarget {
    pub fn parse(name: &str) -> Option<EntityTarget> {
        match name {
            "this" => Some(Self::This),
            "attacker" => Some(Self::Attacker),
            "direct_attacker" => Some(Self::DirectAttacker),
            "attacking_player" | "last_damage_player" => Some(Self::AttackingPlayer),
            _ => None,
        }
    }

    pub fn resolve<'a>(self, context: &LootContext<'a>) -> Option<&'a EntitySnapshot> {
        match self {
            Self::This => context.this_entity,
            Self::Attacker | Self::DirectAttacker => context.attacker,
            Self::AttackingPlayer => {
                if context.killed_by_player {
                    context.attacker
                } else {
                    None
                }
            }
        }
    }
}

/// Predicado de entidad: solo lo que aparece en las tablas de vanilla. Lo que no se
/// porta (montura, variantes de rana...) hace que no se cumpla.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EntityPredicate {
    pub entity_types: Option<HashSet<String>>,
    pub on_fire: Option<bool>,
    pub baby: Option<bool>,
    pub components: Vec<(String, String)>,
    pub sheared: Option<bool>,
    pub mainhand: Option<ToolPredicate>,
    pub unsupported: bool,
}

impl EntityPredicate {
    pub fn matches(&self, entity: &EntitySnapshot) -> bool {
        if self.unsupported {
            return false;
        }
        if let Some(types) = &self.entity_types {
            if !types.contains(&entity.entity_type) {
                return false;
            }
        }
        if self.on_fire.is_some_and(|wanted| wanted != entity.on_fire)
            || self.baby.is_some_and(|wanted| wanted != entity.baby)
        {
            return false;
        }
        if let Some(wanted) = self.sheared {
            if entity.sheared != Some(wanted) {
                return false;
            }
        }
        let components_match = self.components.iter().all(|(key, value)| {
            entity
                .components
                .iter()
                .any(|(have_key, have)| have_key == key && have == value)
        });
        if !components_match {
            return false;
        }
        match &self.mainhand {
            None => true,
            Some(predicate) => {
                let held = LootContext {
                    tool: entity.mainhand.as_ref(),
                    ..LootContext::default()
                };
                predicate.matches_tool(&held)
            }
        }
    }
}

/// `LevelBasedValue.linear`: `base + por_nivel · (nivel - 1)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearLevel {
    pub base: f32,
    pub per_level_above_first: f32,
}

impl LinearLevel {
    pub fn at(self, level: i32) -> f32 {
        self.base + self.per_level_above_first * (level - 1) as f32
    }
}

/// Recetas de horno para `furnace_smelt`: ingrediente → resultado.
pub type SmeltingTable = Arc<HashMap<String, String>>;

/// Nivel de un encantamiento en el arma del atacante (`EnchantmentHelper.getEnchantmentLevel`).
pub fn attacker_level(context: &LootContext, enchantment: &str) -> i32 {
    context
        .attacker
        .and_then(|attacker| attacker.mainhand.as_ref())
        .map_or(0, |weapon| weapon.level(enchantment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_types_and_components_must_match() {
        let zombie = EntitySnapshot {
            entity_type: "minecraft:zombie".into(),
            on_fire: true,
            ..EntitySnapshot::default()
        };
        let burning = EntityPredicate {
            on_fire: Some(true),
            ..EntityPredicate::default()
        };
        assert!(burning.matches(&zombie));
        assert!(!burning.matches(&EntitySnapshot::default()));
        let sheep = EntityPredicate {
            components: vec![("minecraft:sheep/color".into(), "white".into())],
            sheared: Some(false),
            ..EntityPredicate::default()
        };
        let white = EntitySnapshot {
            entity_type: "minecraft:sheep".into(),
            components: vec![("minecraft:sheep/color".into(), "white".into())],
            sheared: Some(false),
            ..EntitySnapshot::default()
        };
        assert!(sheep.matches(&white));
        assert!(!sheep.matches(&zombie));
        let unported = EntityPredicate {
            unsupported: true,
            ..EntityPredicate::default()
        };
        assert!(!unported.matches(&white));
        assert_eq!(LinearLevel { base: 0.035, per_level_above_first: 0.01 }.at(3), 0.055);
    }
}
