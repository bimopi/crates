use std::collections::HashSet;

use super::context::{BlockSnapshot, LootContext};
use super::entity::{self, EntityPredicate, EntityTarget, LinearLevel};
use super::number::{IntBound, NumberProvider};
use crate::ports::LootRandom;

/// Valor que se le pide a una propiedad del estado: exacto o un rango numérico.
#[derive(Debug, Clone, PartialEq)]
pub enum StateMatch {
    Exact(String),
    Range(IntBound),
}

impl StateMatch {
    fn matches(&self, value: &str) -> bool {
        match self {
            Self::Exact(expected) => expected == value,
            Self::Range(bound) => value
                .parse::<i32>()
                .is_ok_and(|value| bound.contains(value)),
        }
    }
}

/// `match_block` y el bloque de `location_check`: nombres (con tags ya resueltos)
/// y propiedades del estado.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BlockPredicate {
    pub blocks: Option<HashSet<String>>,
    pub state: Vec<(String, StateMatch)>,
}

impl BlockPredicate {
    pub fn matches(&self, block: &BlockSnapshot) -> bool {
        if let Some(blocks) = &self.blocks {
            if !blocks.contains(&block.name) {
                return false;
            }
        }
        // Una propiedad que el bloque no tiene no casa, como en `StatePropertiesPredicate`.
        self.state.iter().all(|(key, expected)| {
            block
                .property(key)
                .is_some_and(|value| expected.matches(value))
        })
    }
}

/// Encantamientos que debe llevar la herramienta (`minecraft:enchantments`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EnchantmentPredicate {
    /// `None`: cualquier encantamiento.
    pub enchantments: Option<HashSet<String>>,
    pub levels: IntBound,
}

/// `match_tool`: objetos aceptados (tags resueltos) y encantamientos.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolPredicate {
    pub items: Option<HashSet<String>>,
    pub enchantments: Vec<EnchantmentPredicate>,
}

impl ToolPredicate {
    /// ¿La herramienta del contexto cumple el predicado? (También para el arma de una entidad.)
    pub fn matches_tool(&self, context: &LootContext) -> bool {
        self.matches(context)
    }

    fn matches(&self, context: &LootContext) -> bool {
        let Some(tool) = context.tool else {
            return false;
        };
        if let Some(items) = &self.items {
            if !items.contains(&tool.item) {
                return false;
            }
        }
        self.enchantments.iter().all(|wanted| {
            tool.enchantments.iter().any(|(name, level)| {
                *level > 0
                    && wanted
                        .enchantments
                        .as_ref()
                        .is_none_or(|names| names.contains(name))
                    && wanted.levels.contains(*level)
            })
        })
    }
}

/// Condición de una tabla, grupo, entrada o modificador (`predicates`).
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    AllOf(Vec<Condition>),
    AnyOf(Vec<Condition>),
    Inverted(Box<Condition>),
    /// `survives_explosion`: con explosión, sobrevive con probabilidad `1 / radio`.
    SurvivesExplosion,
    /// `table_bonus`: la probabilidad sale de la tabla según el nivel del encantamiento.
    TableBonus {
        enchantment: String,
        chances: Vec<f32>,
    },
    RandomChance(NumberProvider),
    MatchTool(ToolPredicate),
    MatchBlock(BlockPredicate),
    /// `location_check` limitado al bloque en una posición relativa.
    LocationCheck {
        offset: (i32, i32, i32),
        block: Option<BlockPredicate>,
    },
    /// `entity_properties` con `entity: this` y predicado vacío: basta con que exista.
    EntityPresent,
    /// `killed_by_player`: la mató un jugador (o la golpeó en los últimos 5 s).
    KilledByPlayer,
    /// `random_chance_with_enchanted_bonus`: con el encantamiento en el arma del
    /// atacante la probabilidad sube por nivel (Saqueo).
    RandomChanceWithEnchantedBonus {
        enchantment: String,
        unenchanted: f32,
        enchanted: LinearLevel,
    },
    /// `entity_properties` con predicado: llamas, cría, tipo, componentes y arma.
    EntityProperties {
        target: EntityTarget,
        predicate: EntityPredicate,
    },
    /// Tipo o predicado que aún no se porta. Nunca se cumple: es más seguro no soltar
    /// un objeto de más que inventarlo. El nombre queda para el aviso de carga.
    Unsupported(String),
}

impl Condition {
    pub fn test(&self, context: &LootContext, random: &mut dyn LootRandom) -> bool {
        match self {
            // Cortocircuito igual que vanilla: el orden importa por la aleatoriedad.
            Self::AllOf(terms) => terms.iter().all(|term| term.test(context, random)),
            Self::AnyOf(terms) => terms.iter().any(|term| term.test(context, random)),
            Self::Inverted(term) => !term.test(context, random),
            Self::SurvivesExplosion => match context.explosion_radius {
                Some(radius) => random.next_float() <= 1.0 / radius,
                None => true,
            },
            Self::TableBonus {
                enchantment,
                chances,
            } => {
                if chances.is_empty() {
                    return false;
                }
                let level = context.enchantment_level(enchantment).max(0) as usize;
                let chance = chances[level.min(chances.len() - 1)];
                random.next_float() < chance
            }
            Self::RandomChance(chance) => {
                let chance = chance.float(random);
                random.next_float() < chance
            }
            Self::MatchTool(predicate) => predicate.matches(context),
            Self::MatchBlock(predicate) => {
                context.block.is_some_and(|block| predicate.matches(block))
            }
            Self::LocationCheck { offset, block } => {
                let Some(world) = context.world else {
                    return false;
                };
                match block {
                    None => true,
                    Some(predicate) => world
                        .block_at_offset(offset.0, offset.1, offset.2)
                        .is_some_and(|found| predicate.matches(&found)),
                }
            }
            Self::EntityPresent => context.has_entity || context.this_entity.is_some(),
            Self::KilledByPlayer => context.killed_by_player,
            Self::RandomChanceWithEnchantedBonus {
                enchantment,
                unenchanted,
                enchanted,
            } => {
                let level = entity::attacker_level(context, enchantment);
                let chance = if level > 0 { enchanted.at(level) } else { *unenchanted };
                random.next_float() < chance
            }
            Self::EntityProperties { target, predicate } => target
                .resolve(context)
                .is_some_and(|entity| predicate.matches(entity)),
            Self::Unsupported(_) => false,
        }
    }

    /// Nombres de los tipos sin portar dentro de esta condición.
    pub fn unsupported(&self, out: &mut Vec<String>) {
        match self {
            Self::AllOf(terms) | Self::AnyOf(terms) => {
                terms.iter().for_each(|term| term.unsupported(out))
            }
            Self::Inverted(term) => term.unsupported(out),
            Self::Unsupported(name) => out.push(name.clone()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::JavaRandom;
    use crate::domain::ToolSnapshot;

    fn names(list: &[&str]) -> HashSet<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn silk_touch() -> Condition {
        Condition::MatchTool(ToolPredicate {
            items: None,
            enchantments: vec![EnchantmentPredicate {
                enchantments: Some(names(&["minecraft:silk_touch"])),
                levels: IntBound {
                    min: Some(1),
                    max: None,
                },
            }],
        })
    }

    #[test]
    fn silk_touch_needs_the_enchantment() {
        let mut random = JavaRandom::new(1);
        let plain = ToolSnapshot::plain("minecraft:diamond_pickaxe");
        let mut enchanted = plain.clone();
        enchanted
            .enchantments
            .push(("minecraft:silk_touch".to_owned(), 1));
        let with = LootContext {
            tool: Some(&enchanted),
            ..LootContext::default()
        };
        let without = LootContext {
            tool: Some(&plain),
            ..LootContext::default()
        };
        assert!(silk_touch().test(&with, &mut random));
        assert!(!silk_touch().test(&without, &mut random));
        assert!(!silk_touch().test(&LootContext::default(), &mut random));
    }

    #[test]
    fn match_block_checks_name_and_state() {
        let predicate = BlockPredicate {
            blocks: Some(names(&["minecraft:wheat"])),
            state: vec![("age".to_owned(), StateMatch::Exact("7".to_owned()))],
        };
        let ripe = BlockSnapshot {
            name: "minecraft:wheat".to_owned(),
            properties: vec![("age".to_owned(), "7".to_owned())],
        };
        let green = BlockSnapshot {
            properties: vec![("age".to_owned(), "3".to_owned())],
            ..ripe.clone()
        };
        assert!(predicate.matches(&ripe));
        assert!(!predicate.matches(&green));
    }

    #[test]
    fn survives_explosion_without_explosion_always_passes() {
        let mut random = JavaRandom::new(3);
        assert!(Condition::SurvivesExplosion.test(&LootContext::default(), &mut random));
        let blast = LootContext {
            explosion_radius: Some(4.0),
            ..LootContext::default()
        };
        let survived = (0..4000)
            .filter(|_| Condition::SurvivesExplosion.test(&blast, &mut random))
            .count();
        assert!((800..1200).contains(&survived), "aprox. 1/4: {survived}");
    }

    #[test]
    fn unsupported_never_passes_and_is_reported() {
        let mut random = JavaRandom::new(0);
        let condition = Condition::Inverted(Box::new(Condition::Unsupported("x".into())));
        assert!(condition.test(&LootContext::default(), &mut random));
        let mut out = Vec::new();
        condition.unsupported(&mut out);
        assert_eq!(out, vec!["x".to_owned()]);
    }
}
