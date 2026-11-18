use super::condition::Condition;
use super::context::LootContext;
use super::entity::{self, SmeltingTable};
use super::number::{IntBound, NumberProvider};
use super::stack::LootStack;
use crate::ports::LootRandom;

/// Fórmula de `apply_bonus` (`ApplyBonusCount`).
#[derive(Debug, Clone, PartialEq)]
pub enum BonusFormula {
    /// Menas: con nivel > 0 multiplica por `max(nextInt(nivel + 2) - 1, 0) + 1`.
    OreDrops,
    /// Suma `nextInt(multiplicador * nivel + 1)`.
    UniformBonusCount { bonus_multiplier: i32 },
    /// `nivel + extra` intentos, cada uno suma uno con probabilidad `p`.
    BinomialWithBonusCount { extra: i32, probability: f32 },
}

impl BonusFormula {
    pub fn apply(&self, random: &mut dyn LootRandom, count: i32, level: i32) -> i32 {
        match *self {
            Self::OreDrops => {
                if level > 0 {
                    let bonus = (random.next_int(level + 2) - 1).max(0);
                    count * (bonus + 1)
                } else {
                    count
                }
            }
            Self::UniformBonusCount { bonus_multiplier } => {
                // `nextInt(0)` lanza en Java; con nivel 0 el límite es 1 y siempre suma 0.
                let bound = (bonus_multiplier * level + 1).max(1);
                count + random.next_int(bound)
            }
            Self::BinomialWithBonusCount { extra, probability } => {
                let mut count = count;
                for _ in 0..(level + extra) {
                    if random.next_float() < probability {
                        count += 1;
                    }
                }
                count
            }
        }
    }
}

/// Qué hace un modificador de objeto (`functions`).
#[derive(Debug, Clone, PartialEq)]
pub enum ModifierKind {
    SetCount {
        count: NumberProvider,
        add: bool,
    },
    ApplyBonus {
        enchantment: String,
        formula: BonusFormula,
    },
    /// Con explosión, cada objeto de la pila sobrevive con probabilidad `1 / radio`.
    ExplosionDecay,
    LimitCount(IntBound),
    /// `enchanted_count_increase`: suma `nivel · count` (redondeado) con el encantamiento
    /// del arma del atacante, hasta `limit` si es mayor que 0 (Saqueo).
    EnchantedCountIncrease {
        enchantment: String,
        count: NumberProvider,
        limit: i32,
    },
    /// `furnace_smelt`: el objeto sale como si pasara por el horno (carne cocinada).
    FurnaceSmelt(SmeltingTable),
    /// Modificadores que tocan componentes (`copy_components`, `copy_state`...). El
    /// servidor aún no guarda componentes en la pila, así que no cambian nada.
    Passthrough(String),
}

/// Modificador con su condición opcional (`LootItemConditionalFunction`).
#[derive(Debug, Clone, PartialEq)]
pub struct Modifier {
    pub condition: Option<Condition>,
    pub kind: ModifierKind,
}

impl Modifier {
    pub fn new(kind: ModifierKind) -> Self {
        Self {
            condition: None,
            kind,
        }
    }

    pub fn apply(
        &self,
        mut stack: LootStack,
        context: &LootContext,
        random: &mut dyn LootRandom,
    ) -> LootStack {
        if let Some(condition) = &self.condition {
            if !condition.test(context, random) {
                return stack;
            }
        }
        match &self.kind {
            ModifierKind::SetCount { count, add } => {
                let base = if *add { stack.count } else { 0 };
                stack.count = base + count.int(random);
            }
            ModifierKind::ApplyBonus {
                enchantment,
                formula,
            } => {
                // Vanilla solo aplica la fórmula si hay herramienta en el contexto.
                if context.tool.is_some() {
                    let level = context.enchantment_level(enchantment);
                    stack.count = formula.apply(random, stack.count, level);
                }
            }
            ModifierKind::ExplosionDecay => {
                if let Some(radius) = context.explosion_radius {
                    let probability = 1.0 / radius;
                    let survivors = (0..stack.count.max(0))
                        .filter(|_| random.next_float() <= probability)
                        .count();
                    stack.count = survivors as i32;
                }
            }
            ModifierKind::LimitCount(bound) => stack.count = bound.clamp(stack.count),
            ModifierKind::EnchantedCountIncrease {
                enchantment,
                count,
                limit,
            } => {
                // Vanilla solo actúa si hay un atacante con el encantamiento.
                let level = entity::attacker_level(context, enchantment);
                if level > 0 {
                    let extra = (level as f32 * count.float(random)).round() as i32;
                    stack.count += extra;
                    if *limit > 0 {
                        stack.count = stack.count.min(*limit);
                    }
                }
            }
            ModifierKind::FurnaceSmelt(table) => {
                if let Some(result) = table.get(&stack.item) {
                    stack.item = result.clone();
                }
            }
            ModifierKind::Passthrough(_) => {}
        }
        stack
    }
}

/// Aplica una lista de modificadores en orden (`SequenceFunction`).
pub fn apply_all(
    modifiers: &[Modifier],
    stack: LootStack,
    context: &LootContext,
    random: &mut dyn LootRandom,
) -> LootStack {
    modifiers.iter().fold(stack, |stack, modifier| {
        modifier.apply(stack, context, random)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::JavaRandom;
    use crate::domain::ToolSnapshot;

    #[test]
    fn ore_drops_without_fortune_keeps_the_count() {
        let mut random = JavaRandom::new(5);
        assert_eq!(BonusFormula::OreDrops.apply(&mut random, 1, 0), 1);
    }

    #[test]
    fn ore_drops_with_fortune_three_multiplies_up_to_four() {
        let mut random = JavaRandom::new(5);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..1000 {
            seen.insert(BonusFormula::OreDrops.apply(&mut random, 1, 3));
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), vec![1, 2, 3, 4]);
    }

    #[test]
    fn apply_bonus_needs_a_tool_in_the_context() {
        let modifier = Modifier::new(ModifierKind::ApplyBonus {
            enchantment: "minecraft:fortune".into(),
            formula: BonusFormula::UniformBonusCount {
                bonus_multiplier: 1,
            },
        });
        let mut random = JavaRandom::new(1);
        let stack = modifier.apply(
            LootStack::new("minecraft:redstone", 4),
            &LootContext::default(),
            &mut random,
        );
        assert_eq!(stack.count, 4);
        let tool = ToolSnapshot::plain("minecraft:iron_pickaxe");
        let context = LootContext {
            tool: Some(&tool),
            ..LootContext::default()
        };
        let stack = modifier.apply(
            LootStack::new("minecraft:redstone", 4),
            &context,
            &mut random,
        );
        assert_eq!(stack.count, 4, "sin fortuna el límite es 1 y suma 0");
    }

    #[test]
    fn explosion_decay_only_acts_with_an_explosion() {
        let modifier = Modifier::new(ModifierKind::ExplosionDecay);
        let mut random = JavaRandom::new(9);
        let stack = modifier.apply(
            LootStack::new("minecraft:dirt", 64),
            &LootContext::default(),
            &mut random,
        );
        assert_eq!(stack.count, 64);
        let blast = LootContext {
            explosion_radius: Some(1.0),
            ..LootContext::default()
        };
        let stack = modifier.apply(LootStack::new("minecraft:dirt", 64), &blast, &mut random);
        assert_eq!(stack.count, 64, "radio 1: probabilidad 1");
    }
}
