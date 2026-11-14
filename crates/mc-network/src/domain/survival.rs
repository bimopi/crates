use std::time::Duration;

use super::block_items;
use super::flat_world::MIN_Y;

pub const ITEM_ENTITY_TYPE: i32 = 72;
pub const MAX_HEALTH: f32 = 20.0;
pub const MAX_FOOD: i32 = 20;
pub const SAFE_FALL_DISTANCE: f32 = 3.0;
pub const VOID_DAMAGE_PER_TICK: f32 = 4.0;
/// Tiempo que se tarda en comer, como el uso de comida de vanilla.
pub const EAT_DURATION: Duration = Duration::from_millis(1600);

/// Vida y hambre de un jugador. El agotamiento baja primero la saturación y después la comida.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vitals {
    pub health: f32,
    pub food: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub timer: i32,
}

impl Vitals {
    pub const FULL: Self = Self {
        health: MAX_HEALTH,
        food: MAX_FOOD,
        saturation: 5.0,
        exhaustion: 0.0,
        timer: 0,
    };
}

/// Segundos aproximados para romper con la mano. La roca madre no se rompe.
/// El resto de los bloques que no están en la paleta tarda un segundo y medio.
pub fn break_time(state: i32) -> Option<Duration> {
    if state == 0 || state == 88 {
        return None;
    }
    let millis = match state {
        9 | 10 | 121 => 750,
        661 | 8686 => 450,
        15 | 140 | 2409 => 3_000,
        3830 | 6865 => 5_000,
        1 | 14 | 677 | 3832 | 8667 | 14760 => 7_500,
        4925 => 15_000,
        _ => 1_500,
    };
    Some(Duration::from_millis(millis))
}

pub fn dropped_item(state: i32) -> Option<i32> {
    if break_time(state).is_none() {
        return None;
    }
    block_items::item_for_state(state)
}

/// Daño en puntos de vida al aterrizar. Tres bloques son gratis; cada bloque de más es medio corazón.
pub fn fall_damage(distance: f32) -> f32 {
    let damage = (distance - SAFE_FALL_DISTANCE).ceil();
    if damage > 0.0 {
        damage
    } else {
        0.0
    }
}

/// Suma la bajada y, si ya hay suelo, devuelve el daño y pone la cuenta a cero.
pub fn step_fall(distance: f32, descended: f32, supported: bool) -> (f32, f32) {
    let distance = if descended > 0.0 {
        distance + descended
    } else {
        distance
    };
    if supported {
        (0.0, fall_damage(distance))
    } else {
        (distance, 0.0)
    }
}

/// Por debajo del mundo, 64 bloques más abajo del mínimo, como el vacío de vanilla.
pub fn in_void(y: f64) -> bool {
    y < f64::from(MIN_Y) - 64.0
}

pub fn add_exhaustion(vitals: &mut Vitals, amount: f32, difficulty: i32) {
    if amount <= 0.0 {
        return;
    }
    vitals.exhaustion = (vitals.exhaustion + amount).min(40.0);
    let peaceful = difficulty == 0;
    while vitals.exhaustion > 4.0 {
        vitals.exhaustion -= 4.0;
        if vitals.saturation > 0.0 {
            vitals.saturation = (vitals.saturation - 1.0).max(0.0);
        } else if !peaceful {
            vitals.food = (vitals.food - 1).max(0);
        }
    }
}

/// Se puede comer si la comida siempre se puede comer o si falta comida.
pub fn can_eat(vitals: &Vitals, always_edible: bool) -> bool {
    always_edible || vitals.food < MAX_FOOD
}

/// Aplica la comida, como `FoodData.eat`: primero sube la comida y después la
/// saturación, que queda limitada por la comida nueva.
pub fn eat(vitals: &mut Vitals, nutrition: i32, saturation_modifier: f32) {
    vitals.food = (vitals.food + nutrition).min(MAX_FOOD);
    vitals.saturation =
        (vitals.saturation + nutrition as f32 * saturation_modifier * 2.0).min(vitals.food as f32);
}

pub fn tick_vitals(vitals: &mut Vitals, ticks: i32, difficulty: i32) {
    for _ in 0..ticks.max(0) {
        tick_one(vitals, difficulty);
    }
}

fn tick_one(vitals: &mut Vitals, difficulty: i32) {
    if vitals.saturation > 0.0 && vitals.health < MAX_HEALTH && vitals.food >= MAX_FOOD {
        vitals.timer += 1;
        if vitals.timer >= 10 {
            let spent = vitals.saturation.min(6.0);
            vitals.health = (vitals.health + spent / 6.0).min(MAX_HEALTH);
            add_exhaustion(vitals, spent, difficulty);
            vitals.timer = 0;
        }
        return;
    }
    if vitals.food >= 18 && vitals.health < MAX_HEALTH {
        vitals.timer += 1;
        if vitals.timer >= 80 {
            vitals.health = (vitals.health + 1.0).min(MAX_HEALTH);
            add_exhaustion(vitals, 6.0, difficulty);
            vitals.timer = 0;
        }
        return;
    }
    if vitals.food <= 0 {
        vitals.timer += 1;
        if vitals.timer >= 80 {
            let starve = match difficulty {
                0 => false,
                3 => vitals.health > 0.0,
                2 => vitals.health > 1.0,
                _ => vitals.health > 10.0,
            };
            if starve {
                vitals.health = (vitals.health - 1.0).max(0.0);
            }
            vitals.timer = 0;
        }
        return;
    }
    vitals.timer = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhaustion_spends_saturation_before_food() {
        let mut vitals = Vitals::FULL;
        add_exhaustion(&mut vitals, 4.1, 2);
        assert_eq!(vitals.food, 20);
        assert_eq!(vitals.saturation, 4.0);
        assert!((vitals.exhaustion - 0.1).abs() < 0.001);

        vitals.saturation = 0.0;
        vitals.exhaustion = 0.0;
        add_exhaustion(&mut vitals, 4.01, 2);
        assert_eq!(vitals.food, 19);

        vitals.food = 10;
        vitals.exhaustion = 0.0;
        add_exhaustion(&mut vitals, 4.01, 0);
        assert_eq!(vitals.food, 10);
    }

    #[test]
    fn starvation_follows_the_difficulty() {
        let mut normal = Vitals::FULL;
        normal.food = 0;
        normal.saturation = 0.0;
        tick_vitals(&mut normal, 80, 2);
        assert_eq!(normal.health, 19.0);

        let mut almost_dead = normal;
        almost_dead.health = 1.0;
        tick_vitals(&mut almost_dead, 80, 2);
        assert_eq!(almost_dead.health, 1.0);

        tick_vitals(&mut almost_dead, 80, 3);
        assert_eq!(almost_dead.health, 0.0);
    }

    #[test]
    fn bedrock_does_not_break_and_stone_drops_its_item() {
        assert_eq!(break_time(88), None);
        assert_eq!(break_time(0), None);
        assert_eq!(break_time(10), Some(Duration::from_millis(750)));
        assert_eq!(dropped_item(1), Some(2));
        assert_eq!(dropped_item(88), None);
    }

    #[test]
    fn falling_three_blocks_is_safe_and_the_void_starts_below_the_world() {
        assert_eq!(fall_damage(3.0), 0.0);
        assert_eq!(fall_damage(4.0), 1.0);
        assert_eq!(fall_damage(5.5), 3.0);
        assert_eq!(step_fall(0.0, 2.0, true), (0.0, 0.0));
        assert_eq!(step_fall(0.0, 5.0, true), (0.0, 2.0));
        assert_eq!(step_fall(4.0, 1.0, false), (5.0, 0.0));
        assert_eq!(step_fall(4.5, 0.0, true), (0.0, 2.0));
        assert!(!in_void(-128.0));
        assert!(in_void(-128.1));
        assert!(!in_void(64.0));
    }

    #[test]
    fn eating_at_full_food_only_fills_saturation_up_to_the_cap() {
        let mut vitals = Vitals::FULL;
        vitals.saturation = 19.0;
        eat(&mut vitals, 4, 0.3);
        assert_eq!(vitals.food, MAX_FOOD);
        assert!((vitals.saturation - 20.0).abs() < 0.001);
    }

    #[test]
    fn eating_bread_raises_food_and_saturation() {
        let mut vitals = Vitals::FULL;
        vitals.food = 10;
        vitals.saturation = 0.0;
        eat(&mut vitals, 5, 0.6);
        assert_eq!(vitals.food, 15);
        assert!((vitals.saturation - 6.0).abs() < 0.001);
    }

    #[test]
    fn cannot_eat_at_full_food_unless_always_edible() {
        let mut vitals = Vitals::FULL;
        assert!(!can_eat(&vitals, false));
        assert!(can_eat(&vitals, true));
        vitals.food = MAX_FOOD - 1;
        assert!(can_eat(&vitals, false));
    }
}
