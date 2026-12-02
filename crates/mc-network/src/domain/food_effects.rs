//! Efectos que da comer ciertas comidas (`Foods` y `Consumables` de 26.3): las manzanas
//! de oro, la carne podrida, el ojo de araña, el pollo crudo, el pez globo y la patata
//! venenosa. La probabilidad se tira fuera: aquí solo están los datos.

use super::effects::{Effect, EffectInstance};

/// Efecto con la probabilidad de que salga al comer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoodEffect {
    pub effect: EffectInstance,
    pub chance: f32,
}

fn with(effect: Effect, duration: i32, amplifier: i32, chance: f32) -> FoodEffect {
    FoodEffect {
        effect: EffectInstance::new(effect, duration, amplifier),
        chance,
    }
}

/// Efectos de la comida `item_name` (sin `minecraft:`).
pub fn food_effects(item_name: &str) -> Vec<FoodEffect> {
    let nausea = Effect(8);
    match item_name {
        "golden_apple" => vec![
            with(Effect::REGENERATION, 100, 1, 1.0),
            with(Effect::ABSORPTION, 2400, 0, 1.0),
        ],
        "enchanted_golden_apple" => vec![
            with(Effect::REGENERATION, 400, 1, 1.0),
            with(Effect::RESISTANCE, 6000, 0, 1.0),
            with(Effect::FIRE_RESISTANCE, 6000, 0, 1.0),
            with(Effect::ABSORPTION, 2400, 3, 1.0),
        ],
        "rotten_flesh" => vec![with(Effect::HUNGER, 600, 0, 0.8)],
        "spider_eye" => vec![with(Effect::POISON, 100, 0, 1.0)],
        "chicken" => vec![with(Effect::HUNGER, 600, 0, 0.3)],
        "poisonous_potato" => vec![with(Effect::POISON, 100, 0, 0.6)],
        "pufferfish" => vec![
            with(Effect::POISON, 1200, 1, 1.0),
            with(Effect::HUNGER, 300, 2, 1.0),
            with(nausea, 300, 0, 1.0),
        ],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_apples_regenerate_and_absorb() {
        let apple = food_effects("golden_apple");
        assert_eq!(apple.len(), 2);
        assert_eq!(apple[0].effect.effect, Effect::REGENERATION);
        assert_eq!(apple[0].effect.amplifier, 1);
        assert_eq!(
            food_effects("enchanted_golden_apple")[3].effect.amplifier,
            3
        );
        assert_eq!(food_effects("rotten_flesh")[0].chance, 0.8);
        assert!(food_effects("bread").is_empty());
    }
}
