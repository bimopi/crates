use std::time::Duration;

use super::block_breaking::{self, ToolKind};
use super::block_items;
use super::flat_world::MIN_Y;

pub const ITEM_ENTITY_TYPE: i32 = 72;
pub const MAX_HEALTH: f32 = 20.0;
pub const MAX_FOOD: i32 = 20;
pub const SAFE_FALL_DISTANCE: f32 = 3.0;
pub const VOID_DAMAGE_PER_TICK: f32 = 4.0;
/// Reserva de aire, en tics. 300 son 15 segundos.
pub const MAX_AIR: i32 = 300;
/// Aire que se recupera cada tic con la cabeza fuera del agua.
pub const AIR_REGEN: i32 = 4;
/// Dos puntos de vida al agotar el aire, como el ahogo de vanilla.
pub const DROWN_DAMAGE: f32 = 2.0;
/// Cuatro puntos cada medio segundo dentro de la lava.
pub const LAVA_DAMAGE: f32 = 4.0;
/// Un punto por segundo mientras quedan tics de fuego.
pub const FIRE_DAMAGE: f32 = 1.0;
/// Hueco entre golpes de lava: 10 tics, el tramo en que vanilla deja pegar otra vez.
pub const LAVA_INTERVAL: i32 = 10;
pub const FIRE_INTERVAL: i32 = 20;
/// Quince segundos ardiendo al entrar en lava.
pub const LAVA_FIRE_TICKS: i32 = 15 * 20;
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

/// Indica si la herramienta permite soltar el objeto del bloque. Sin herramienta
/// obligatoria cualquier cosa vale; si el bloque la exige, hay que llevar una del
/// tipo correcto y con nivel suficiente.
pub fn can_harvest(state: i32, held_item: Option<i32>) -> bool {
    let Some(block) = block_breaking::block_breaking(state) else {
        return false;
    };
    if !block.requires_tool {
        return true;
    }
    let Some(tool) = held_item.and_then(block_breaking::tool_for_item) else {
        return false;
    };
    block.kind != ToolKind::None && tool.kind == block.kind && tool.tier >= block.min_tier
}

/// Velocidad de minado: la herramienta acelera solo si es del tipo del bloque.
fn mining_speed(block: &block_breaking::BlockBreaking, held_item: Option<i32>) -> f32 {
    if block.kind == ToolKind::None {
        return 1.0;
    }
    match held_item.and_then(block_breaking::tool_for_item) {
        Some(tool) if tool.kind == block.kind => tool.speed,
        _ => 1.0,
    }
}

/// Lo que lleva la mano al picar. `break_time` usa eficiencia 0 y suelo seco,
/// para que las duraciones ya medidas no cambien.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dig {
    pub item: Option<i32>,
    pub efficiency: i32,
    /// Ojos en el agua y sin tocar el suelo: vanilla baja la velocidad a un quinto.
    pub underwater: bool,
    pub aqua_affinity: i32,
}

impl Dig {
    pub fn bare(item: Option<i32>) -> Self {
        Self {
            item,
            efficiency: 0,
            underwater: false,
            aqua_affinity: 0,
        }
    }
}

/// Tiempo para romper el bloque. La mano tarda `dureza * 100` ticks y una
/// herramienta correcta `dureza * 30 / velocidad`, a 50 ms por tick. Los bloques
/// con dureza cero son instantáneos y los de dureza negativa son irrompibles.
pub fn break_time(state: i32, held_item: Option<i32>) -> Option<Duration> {
    break_time_of(state, Dig::bare(held_item))
}

/// Igual que `break_time`, con Eficiencia y el castigo de minar bajo el agua.
pub fn break_time_of(state: i32, dig: Dig) -> Option<Duration> {
    let block = block_breaking::block_breaking(state)?;
    if block.hardness < 0.0 {
        return None;
    }
    if block.hardness == 0.0 {
        return Some(Duration::ZERO);
    }
    let mut speed = mining_speed(block, dig.item);
    if speed > 1.0 {
        speed += super::combat::enchantments::efficiency_bonus(dig.efficiency);
    }
    speed *= super::combat::enchantments::mining_water_factor(dig.underwater, dig.aqua_affinity);
    let factor = if can_harvest(state, dig.item) {
        30.0
    } else {
        100.0
    };
    let ticks = (block.hardness * factor / speed).ceil();
    Some(Duration::from_millis((ticks as u64) * 50))
}

/// Objeto que suelta el bloque al romperse. Los bloques irrompibles no sueltan
/// nada y el resto solo si la herramienta permite cosecharlos.
pub fn dropped_item(state: i32, held_item: Option<i32>) -> Option<i32> {
    let block = block_breaking::block_breaking(state)?;
    if block.hardness < 0.0 || !can_harvest(state, held_item) {
        return None;
    }
    block_items::item_for_state(state).or_else(|| super::neighbor_updates::door_drop_item(state))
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

/// Qué ha hecho daño este tic. Si coinciden, gana la lava, luego el ahogo y al final el fuego.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hazard {
    Drown,
    Lava,
    Fire,
}

/// Aire y fuego del jugador. No se guardan: al entrar se empieza fresco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breath {
    pub air: i32,
    pub fire_ticks: i32,
    pub lava_cooldown: i32,
}

impl Breath {
    pub const FRESH: Self = Self {
        air: MAX_AIR,
        fire_ticks: 0,
        lava_cooldown: 0,
    };
}

/// Un tic con la cabeza en el agua, el cuerpo mojado o dentro de la lava.
/// Devuelve el daño de ese tic y la causa que debe salir en el mensaje.
pub fn step_breath(
    breath: &mut Breath,
    eyes_in_water: bool,
    body_in_water: bool,
    in_lava: bool,
) -> Option<(f32, Hazard)> {
    step_breath_scaled(breath, eyes_in_water, body_in_water, in_lava, 1.0, false)
}

/// Igual que `step_breath`. `burn_scale` acorta el fuego de la lava (Protección
/// contra el fuego). `keep_air` es el tiro de Respiración de este tic.
pub fn step_breath_scaled(
    breath: &mut Breath,
    eyes_in_water: bool,
    body_in_water: bool,
    in_lava: bool,
    burn_scale: f32,
    keep_air: bool,
) -> Option<(f32, Hazard)> {
    let mut damage = 0.0;
    let mut cause = None;

    if eyes_in_water {
        if !keep_air {
            breath.air -= 1;
        }
        if breath.air == -20 {
            breath.air = 0;
            damage += DROWN_DAMAGE;
            cause = Some(Hazard::Drown);
        }
    } else if breath.air < MAX_AIR {
        breath.air = (breath.air + AIR_REGEN).min(MAX_AIR);
    }

    if in_lava && breath.lava_cooldown == 0 {
        breath.lava_cooldown = LAVA_INTERVAL;
        breath.fire_ticks = (LAVA_FIRE_TICKS as f32 * burn_scale.max(0.0)).round() as i32;
        damage += LAVA_DAMAGE;
        cause = Some(Hazard::Lava);
    }
    if breath.lava_cooldown > 0 {
        breath.lava_cooldown -= 1;
    }

    if body_in_water {
        breath.fire_ticks = 0;
    } else if breath.fire_ticks > 0 {
        if breath.fire_ticks % FIRE_INTERVAL == 0 {
            damage += FIRE_DAMAGE;
            if cause.is_none() {
                cause = Some(Hazard::Fire);
            }
        }
        breath.fire_ticks -= 1;
    }

    cause.map(|cause| (damage, cause))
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
    fn bedrock_does_not_break_and_stone_needs_a_pickaxe() {
        assert_eq!(break_time(88, None), None);
        assert_eq!(break_time(0, None), None);
        assert_eq!(break_time(10, None), Some(Duration::from_millis(750)));
        assert_eq!(dropped_item(1, None), None);
        assert_eq!(dropped_item(1, Some(1027)), Some(1));
        assert_eq!(dropped_item(88, None), None);
    }

    #[test]
    fn tool_speed_and_tier_change_the_break_time() {
        // Piedra: dureza 1.5 y pico obligatorio de nivel 1.
        assert_eq!(break_time(1, None), Some(Duration::from_millis(7_500)));
        assert_eq!(
            break_time(1, Some(1027)),
            Some(Duration::from_millis(1_150))
        );
        assert_eq!(break_time(1, Some(1052)), Some(Duration::from_millis(300)));
        // Tierra: dureza 0.5 y no exige herramienta.
        assert_eq!(break_time(10, None), Some(Duration::from_millis(750)));
    }

    #[test]
    fn obsidian_needs_a_high_tier_pickaxe() {
        // Obsidiana: dureza 50 y pico de nivel 4.
        assert_eq!(
            break_time(4925, Some(1052)),
            Some(Duration::from_millis(9_400))
        );
        assert_eq!(
            break_time(4925, Some(1047)),
            Some(Duration::from_millis(41_700))
        );
    }

    #[test]
    fn drops_depend_on_the_tool() {
        assert_eq!(dropped_item(1, None), None);
        assert_eq!(dropped_item(1, Some(1027)), Some(1));
        assert_eq!(dropped_item(10, None), Some(55));
        assert_eq!(dropped_item(4925, Some(1052)), Some(394));
        assert_eq!(dropped_item(4925, Some(1047)), None);
    }

    #[test]
    fn can_harvest_checks_the_tool_kind_and_tier() {
        assert!(can_harvest(10, None));
        assert!(!can_harvest(1, None));
        assert!(can_harvest(1, Some(1027)));
        assert!(!can_harvest(1, Some(1028)));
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
    fn air_lasts_fifteen_seconds_then_drowning_hits_every_second() {
        let mut breath = Breath::FRESH;
        for _ in 0..MAX_AIR {
            assert_eq!(step_breath(&mut breath, true, true, false), None);
        }
        assert_eq!(breath.air, 0);
        for _ in 0..19 {
            assert_eq!(step_breath(&mut breath, true, true, false), None);
        }
        assert_eq!(
            step_breath(&mut breath, true, true, false),
            Some((DROWN_DAMAGE, Hazard::Drown))
        );
        assert_eq!(breath.air, 0);
    }

    #[test]
    fn air_comes_back_four_points_a_tick_with_the_head_out() {
        let mut breath = Breath::FRESH;
        breath.air = 1;
        assert_eq!(step_breath(&mut breath, false, true, false), None);
        assert_eq!(breath.air, 5);
        breath.air = MAX_AIR - 1;
        step_breath(&mut breath, false, false, false);
        assert_eq!(breath.air, MAX_AIR);
    }

    #[test]
    fn lava_burns_for_fifteen_seconds_and_water_puts_it_out() {
        let mut breath = Breath::FRESH;
        assert_eq!(
            step_breath(&mut breath, false, false, true),
            Some((LAVA_DAMAGE + FIRE_DAMAGE, Hazard::Lava))
        );
        assert_eq!(breath.fire_ticks, LAVA_FIRE_TICKS - 1);
        for _ in 0..9 {
            let hit = step_breath(&mut breath, false, false, true);
            assert!(hit.is_none() || hit == Some((FIRE_DAMAGE, Hazard::Fire)));
        }
        assert_eq!(
            step_breath(&mut breath, false, false, true).map(|hit| hit.0),
            Some(LAVA_DAMAGE + FIRE_DAMAGE)
        );
        step_breath(&mut breath, false, true, true);
        assert_eq!(breath.fire_ticks, 0);
        assert_eq!(step_breath(&mut breath, false, false, false), None);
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
