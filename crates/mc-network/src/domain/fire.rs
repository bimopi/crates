//! Fuego (`FireBlock`, `SoulFireBlock` y `BaseFireBlock`): dónde se puede poner,
//! cómo se propaga y consume los bloques inflamables con las probabilidades de
//! `FireBlock.bootStrap`, cómo lo apaga la lluvia y cuánto quema al jugador.

use super::block_state::{self, tag};
use super::facing::Facing;
use super::flat_world::BLOCK_STATE_AIR;
use super::level::BlockLevel;
use super::redstone::signal::is_sturdy_top;
use super::scheduled_ticks::priority;
use super::survival::Breath;
use super::tnt;
use super::BlockCoord;

/// Edad máxima del fuego.
const MAX_AGE: i32 = 15;
/// Daño por tic dentro del fuego (`BaseFireBlock.fireDamage`): 1 el normal, 2 el de almas.
pub const FIRE_DAMAGE: f32 = 1.0;
pub const SOUL_FIRE_DAMAGE: f32 = 2.0;
/// Tics entre golpes: la invulnerabilidad de 10 tics tras recibir daño.
const HURT_COOLDOWN: i32 = 10;
/// Ocho segundos ardiendo al salir (`igniteForSeconds(8)` al tocar el fuego).
const IGNITE_TICKS: i32 = 8 * 20;

pub fn is_fire(state: i32) -> bool {
    matches!(block_state::name(state), "fire" | "soul_fire")
}

fn waterlogged(state: i32) -> bool {
    block_state::get_bool(state, "waterlogged") == Some(true)
}

/// `igniteOdds` del bloque: lo fácil que prende al tener fuego al lado.
pub fn ignite_odds(state: i32) -> i32 {
    if waterlogged(state) {
        return 0;
    }
    block_state::block(state).map_or(0, |block| i32::from(block.ignite))
}

/// `burnOdds` del bloque: lo fácil que se consume.
pub fn burn_odds(state: i32) -> i32 {
    if waterlogged(state) {
        return 0;
    }
    block_state::block(state).map_or(0, |block| i32::from(block.burn))
}

pub fn can_burn(state: i32) -> bool {
    ignite_odds(state) > 0
}

/// ¿Algún vecino puede arder? (`isValidFireLocation`)
fn valid_fire_location(state_at: &impl Fn(BlockCoord) -> i32, position: BlockCoord) -> bool {
    Facing::ALL
        .into_iter()
        .any(|dir| can_burn(state_at(dir.step(position))))
}

/// Fuego que corresponde a la casilla (`BaseFireBlock.getState`): el de almas sobre
/// arena o tierra de almas; si no, fuego normal pegado a los lados que arden cuando
/// el suelo no lo aguanta.
pub fn fire_state_for(state_at: &impl Fn(BlockCoord) -> i32, position: BlockCoord) -> i32 {
    let below = state_at(position.offset((0, -1, 0)));
    if block_state::in_tag(below, tag::SOUL_FIRE_BASE_BLOCKS) {
        return block_state::default_state("soul_fire");
    }
    let mut fire = block_state::default_state("fire");
    if !can_burn(below) && !is_sturdy_top(below) {
        for dir in [
            Facing::North,
            Facing::East,
            Facing::South,
            Facing::West,
            Facing::Up,
        ] {
            fire = block_state::with_bool(fire, dir.name(), can_burn(state_at(dir.step(position))));
        }
    }
    fire
}

fn state_with_age(state_at: &impl Fn(BlockCoord) -> i32, position: BlockCoord, age: i32) -> i32 {
    let fire = fire_state_for(state_at, position);
    if block_state::is(fire, "fire") {
        block_state::with_int(fire, "age", age)
    } else {
        fire
    }
}

/// ¿Aguanta el fuego `state` en la casilla? (`canSurvive`)
pub fn can_survive(
    state_at: &impl Fn(BlockCoord) -> i32,
    position: BlockCoord,
    state: i32,
) -> bool {
    let below = state_at(position.offset((0, -1, 0)));
    if block_state::is(state, "soul_fire") {
        return block_state::in_tag(below, tag::SOUL_FIRE_BASE_BLOCKS);
    }
    is_sturdy_top(below) || valid_fire_location(state_at, position)
}

/// Fuego que pondría un mechero en la casilla vacía `position`, si puede estar ahí
/// (`BaseFireBlock.canBePlacedAt`, sin portales).
pub fn placement(state_at: &impl Fn(BlockCoord) -> i32, position: BlockCoord) -> Option<i32> {
    if !super::heightmap::is_air(state_at(position)) {
        return None;
    }
    let fire = fire_state_for(state_at, position);
    can_survive(state_at, position, fire).then_some(fire)
}

/// `getFireTickDelay`: entre 30 y 39 tics.
fn tick_delay<L: BlockLevel + ?Sized>(level: &mut L) -> i32 {
    30 + level.random().next_int(10)
}

/// El fuego recién puesto programa su primer tick (`onPlace`).
pub fn placed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) -> bool {
    let state = level.state(position);
    if !is_fire(state) {
        return false;
    }
    if block_state::is(state, "fire") && !level.is_scheduled(position) {
        let delay = tick_delay(level);
        level.schedule(position, delay, priority::NORMAL);
    }
    true
}

/// Un vecino cambió (`updateShape`): el fuego sin apoyo se apaga y el que sigue
/// recoloca sus lados.
pub fn neighbor_changed<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    from: Option<BlockCoord>,
) -> bool {
    let state = level.state(position);
    if !is_fire(state) {
        return false;
    }
    if from.is_none() {
        return true;
    }
    let state_at = |cell: BlockCoord| level.state(cell);
    if !can_survive(&state_at, position, state) {
        level.set(position, BLOCK_STATE_AIR);
    } else if block_state::is(state, "fire") {
        let age = block_state::get_int(state, "age").unwrap_or(0);
        let next = state_with_age(&state_at, position, age);
        level.set(position, next);
    }
    true
}

/// ¿Llueve en la casilla o en alguna de sus cuatro vecinas? (`isNearRain`)
fn near_rain<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    level.raining_at(position)
        || Facing::HORIZONTAL
            .into_iter()
            .any(|dir| level.raining_at(dir.step(position)))
}

/// `getIgniteOdds(level, pos)`: una casilla vacía prende según su vecino más inflamable.
fn ignite_odds_at<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> i32 {
    if !level.is_empty(position) {
        return 0;
    }
    Facing::ALL
        .into_iter()
        .map(|dir| ignite_odds(level.state(dir.step(position))))
        .max()
        .unwrap_or(0)
}

/// `checkBurnOut`: el vecino se consume (y a veces prende); el TNT se enciende.
fn check_burn_out<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    chance: i32,
    age: i32,
) {
    let old = level.state(position);
    let odds = burn_odds(old);
    if level.random().next_int(chance) >= odds {
        return;
    }
    if level.random().next_int(age + 10) < 5 && !level.raining_at(position) {
        let new_age = (age + level.random().next_int(5) / 4).min(MAX_AGE);
        let state_at = |cell: BlockCoord| level.state(cell);
        let fire = state_with_age(&state_at, position, new_age);
        level.set(position, fire);
    } else {
        level.set(position, BLOCK_STATE_AIR);
    }
    if tnt::is_tnt(old) && level.tnt_explodes() {
        level.sim().primed.push((position, tnt::PRIMED_FUSE_TICKS));
    }
}

/// Tick programado del fuego (`FireBlock.tick`).
pub fn tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) -> bool {
    let state = level.state(position);
    if !block_state::is(state, "fire") {
        return is_fire(state);
    }
    let delay = tick_delay(level);
    level.schedule(position, delay, priority::NORMAL);
    if !level.can_spread_fire_around(position) {
        return true;
    }
    {
        let state_at = |cell: BlockCoord| level.state(cell);
        if !can_survive(&state_at, position, state) {
            // Vanilla quita el bloque y sigue propagando desde un fuego que ya no
            // existe; aquí se para.
            level.set(position, BLOCK_STATE_AIR);
            return true;
        }
    }
    let below = level.state(position.offset((0, -1, 0)));
    let infiniburn = block_state::in_tag(below, tag::INFINIBURN_OVERWORLD)
        || (level.dimension() == super::dimensions::Dimension::End
            && block_state::is(below, "bedrock"));
    let age = block_state::get_int(state, "age").unwrap_or(0);
    if !infiniburn
        && level.is_raining()
        && near_rain(level, position)
        && level.random().next_float() < 0.2 + age as f32 * 0.03
    {
        level.set(position, BLOCK_STATE_AIR);
        return true;
    }
    let new_age = (age + level.random().next_int(3) / 2).min(MAX_AGE);
    if new_age != age {
        level.set(position, block_state::with_int(state, "age", new_age));
    }
    if !infiniburn {
        let state_at = |cell: BlockCoord| level.state(cell);
        if !valid_fire_location(&state_at, position) {
            if !is_sturdy_top(below) || age > 3 {
                level.set(position, BLOCK_STATE_AIR);
            }
            return true;
        }
        if age == MAX_AGE && level.random().next_int(4) == 0 && !can_burn(below) {
            level.set(position, BLOCK_STATE_AIR);
            return true;
        }
    }
    let increased = level.increased_fire_burnout(position);
    let extra = if increased { -50 } else { 0 };
    check_burn_out(level, Facing::East.step(position), 300 + extra, age);
    check_burn_out(level, Facing::West.step(position), 300 + extra, age);
    check_burn_out(level, Facing::Down.step(position), 250 + extra, age);
    check_burn_out(level, Facing::Up.step(position), 250 + extra, age);
    check_burn_out(level, Facing::North.step(position), 300 + extra, age);
    check_burn_out(level, Facing::South.step(position), 300 + extra, age);

    let difficulty = level.difficulty();
    for dx in -1..=1 {
        for dz in -1..=1 {
            for dy in -1..=4 {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                let rate = if dy > 1 { 100 + (dy - 1) * 100 } else { 100 };
                let target = position.offset((dx, dy, dz));
                let ignite = ignite_odds_at(level, target);
                if ignite <= 0 {
                    continue;
                }
                let mut odds = (ignite + 40 + difficulty * 7) / (age + 30);
                if increased {
                    odds /= 2;
                }
                if odds > 0
                    && level.random().next_int(rate) <= odds
                    && (!level.is_raining() || !near_rain(level, target))
                {
                    let spread_age = (age + level.random().next_int(5) / 4).min(MAX_AGE);
                    let state_at = |cell: BlockCoord| level.state(cell);
                    let fire = state_with_age(&state_at, target, spread_age);
                    level.set(target, fire);
                }
            }
        }
    }
    true
}

/// Un tic del jugador dentro del fuego (`BaseFireBlock.entityInside`): daño con la
/// pausa de invulnerabilidad y ocho segundos ardiendo. Devuelve el daño de este tic.
/// Comparte la pausa con la lava (`lava_cooldown`): es la misma invulnerabilidad.
pub fn step_in_fire(breath: &mut Breath, damage: f32) -> Option<f32> {
    breath.fire_ticks = breath.fire_ticks.max(IGNITE_TICKS);
    if breath.lava_cooldown > 0 {
        return None;
    }
    breath.lava_cooldown = HURT_COOLDOWN;
    Some(damage)
}

#[cfg(test)]
mod tests {
    use super::super::block_update;
    use super::super::level::test_level::TestLevel;
    use super::*;

    fn at(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new(x, y, z)
    }

    #[test]
    fn fire_needs_a_floor_or_something_that_burns() {
        let level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let state_at = |cell: BlockCoord| level.state(cell);
        assert!(placement(&state_at, at(0, 1, 0)).is_some(), "sobre piedra");
        assert!(placement(&state_at, at(0, 5, 0)).is_none(), "en el aire");
        assert!(
            placement(&state_at, at(0, 0, 0)).is_none(),
            "dentro de la piedra"
        );
        let mut level = TestLevel::default();
        level.named(at(1, 5, 0), "oak_planks");
        let state_at = |cell: BlockCoord| level.state(cell);
        let fire = placement(&state_at, at(0, 5, 0)).expect("junto a la madera");
        assert_eq!(block_state::get_bool(fire, "east"), Some(true));
        assert_eq!(block_state::get_bool(fire, "west"), Some(false));
        let mut level = TestLevel::default();
        level.named(at(0, 4, 0), "soul_sand");
        let state_at = |cell: BlockCoord| level.state(cell);
        assert!(block_state::is(
            placement(&state_at, at(0, 5, 0)).unwrap(),
            "soul_fire"
        ));
    }

    #[test]
    fn fire_spreads_through_planks_and_burns_them_away() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        for x in -3..=3 {
            for z in -3..=3 {
                level.named(at(x, 1, z), "oak_planks");
            }
        }
        let start = at(0, 2, 0);
        let state_at = |cell: BlockCoord| level.state(cell);
        let fire = placement(&state_at, start).unwrap();
        level.set(start, fire);
        for _ in 0..2400 {
            block_update::run_tick(&mut level);
        }
        let planks_left = (-3..=3)
            .flat_map(|x| (-3..=3).map(move |z| (x, z)))
            .filter(|&(x, z)| block_state::is(level.state(at(x, 1, z)), "oak_planks"))
            .count();
        assert!(
            planks_left < 49,
            "el fuego consumió madera: quedan {planks_left}"
        );
        let spread = level
            .writes
            .iter()
            .filter(|(cell, state)| *cell != start && is_fire(*state))
            .count();
        assert!(spread > 0, "se propagó");
    }

    #[test]
    fn rain_puts_out_fire_and_stone_does_not_burn() {
        let mut level = TestLevel {
            floor: 1,
            raining: true,
            ..TestLevel::default()
        };
        let start = at(0, 1, 0);
        let state_at = |cell: BlockCoord| level.state(cell);
        let fire = placement(&state_at, start).unwrap();
        level.set(start, fire);
        for _ in 0..600 {
            block_update::run_tick(&mut level);
        }
        assert_eq!(level.state(start), BLOCK_STATE_AIR);
    }

    #[test]
    fn fire_on_planks_primes_tnt_next_to_it_eventually() {
        let mut found = false;
        for seed in 0..20u64 {
            let mut level = TestLevel::default();
            level.sim.random = super::super::scheduled_ticks::TickRandom::new(seed + 1);
            level.floor = 1;
            level.named(at(1, 1, 0), "tnt");
            level.named(at(0, 0, 0), "netherrack");
            let start = at(0, 1, 0);
            level.set(start, block_state::default_state("fire"));
            for _ in 0..1200 {
                block_update::run_tick(&mut level);
            }
            if !level.sim.primed.is_empty() {
                found = true;
                break;
            }
        }
        assert!(found, "la TNT junto al fuego acaba encendida");
    }

    #[test]
    fn standing_in_fire_hurts_every_ten_ticks_and_sets_the_player_alight() {
        let mut breath = Breath::FRESH;
        assert_eq!(step_in_fire(&mut breath, FIRE_DAMAGE), Some(1.0));
        assert_eq!(breath.fire_ticks, IGNITE_TICKS);
        assert_eq!(step_in_fire(&mut breath, FIRE_DAMAGE), None);
    }
}
