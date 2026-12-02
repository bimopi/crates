//! Tick aleatorio de los bloques (`randomTick`): hierba y micelio, cultivos, tallos
//! de melón y calabaza, caña de azúcar, cactus, bambú, retoños, hojas que se pudren,
//! hielo y nieve que se derriten, tierra de cultivo y el fuego que prende la lava.
//!
//! También la supervivencia de las plantas que dependen del bloque de debajo, que
//! vanilla revisa en `updateShape` con un tick de un tic.

use std::sync::OnceLock;

use super::block_state::{self, tag};
use super::facing::{facing_of, Facing};
use super::fire;
use super::flat_world::BLOCK_STATE_AIR;
use super::fluid;
use super::level::BlockLevel;
use super::light;
use super::scheduled_ticks::priority;
use super::trees;
use super::BlockCoord;

/// Ticks aleatorios por sección y tic (`randomTickSpeed` por defecto).
pub const RANDOM_TICK_SPEED: usize = 3;
/// Distancia de las hojas sin tronco: a 7 se pudren.
const MAX_LEAF_DISTANCE: i32 = 7;
/// Altura máxima de la caña y el cactus, y del bambú.
const MAX_PLANT_HEIGHT: i32 = 3;
const MAX_BAMBOO_HEIGHT: i32 = 16;

/// ¿Tiene tick aleatorio este estado? (`isRandomlyTicking`). Se calcula una vez para
/// todos los estados, así el bucle de ticks descarta la piedra o el aire sin buscar.
pub fn is_randomly_ticking(state: i32) -> bool {
    static TABLE: OnceLock<Vec<bool>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let last = block_state::block_count_states();
        (0..last).map(compute_ticking).collect()
    });
    usize::try_from(state)
        .ok()
        .and_then(|index| table.get(index))
        .copied()
        .unwrap_or(false)
}

fn compute_ticking(state: i32) -> bool {
    let name = block_state::name(state);
    match name {
        "grass_block" | "mycelium" | "sugar_cane" | "cactus" | "bamboo_sapling" | "melon_stem"
        | "pumpkin_stem" | "ice" | "snow" | "farmland" => true,
        "wheat" | "carrots" | "potatoes" | "beetroots" => {
            block_state::get_int(state, "age") < Some(crop_max_age(name))
        }
        "bamboo" => block_state::get_int(state, "stage") == Some(0),
        _ if name.ends_with("_sapling") => true,
        _ if block_state::in_tag(state, tag::LEAVES) => {
            block_state::get_bool(state, "persistent") == Some(false)
                && block_state::get_int(state, "distance") == Some(MAX_LEAF_DISTANCE)
        }
        _ => fluid::is_lava(state),
    }
}

fn crop_max_age(name: &str) -> i32 {
    if name == "beetroots" {
        3
    } else {
        7
    }
}

/// Opacidad de un estado para la luz (la que usa el cálculo de luz del servidor).
fn dampening(state: i32) -> u8 {
    light::state_light(state).1
}

/// Un tick aleatorio en `position`.
pub fn random_tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let name = block_state::name(state);
    match name {
        "grass_block" | "mycelium" => spread_grass(level, position, state),
        "wheat" | "carrots" | "potatoes" => grow_crop(level, position, state, name),
        "beetroots" => {
            if level.random().next_int(3) != 0 {
                grow_crop(level, position, state, name);
            }
        }
        "melon_stem" | "pumpkin_stem" => grow_stem(level, position, state, name),
        "sugar_cane" => grow_cane(level, position, state),
        "cactus" => grow_cactus(level, position, state),
        "bamboo" => grow_bamboo_stalk(level, position, state),
        "bamboo_sapling" => {
            let above = position.offset((0, 1, 0));
            if level.random().next_int(3) == 0
                && level.is_empty(above)
                && level.raw_brightness(above, 0) >= 9
            {
                let bamboo =
                    block_state::with(block_state::default_state("bamboo"), "leaves", "small");
                level.set(above, bamboo);
            }
        }
        "ice" => {
            // El hielo es translúcido: en vanilla frena la luz en 1 (`getLightDampening`).
            let (_, block) = level.light(position);
            if i32::from(block) > 11 - 1 {
                level.set(position, fluid::WATER);
            }
        }
        "snow" => {
            let (_, block) = level.light(position);
            if block > 11 {
                level.destroy(position, true);
            }
        }
        "farmland" => tick_farmland(level, position, state),
        _ if name.ends_with("_sapling") => {
            if level.max_local_raw_brightness(position.offset((0, 1, 0))) >= 9
                && level.random().next_int(7) == 0
            {
                if block_state::get_int(state, "stage") == Some(0) {
                    level.set(position, block_state::with_int(state, "stage", 1));
                } else {
                    trees::grow(level, position, state);
                }
            }
        }
        _ if block_state::in_tag(state, tag::LEAVES) => {
            if block_state::get_bool(state, "persistent") == Some(false)
                && block_state::get_int(state, "distance") == Some(MAX_LEAF_DISTANCE)
            {
                level.destroy(position, true);
            }
        }
        _ if fluid::is_lava(state) => lava_sets_fire(level, position),
        _ => {}
    }
}

/// ¿La hierba sigue viva? Nada opaco encima ni agua llena (`canStayAlive`).
fn grass_can_stay_alive<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    let above = level.state(position.offset((0, 1, 0)));
    if block_state::is(above, "snow") && block_state::get_int(above, "layers") == Some(1) {
        return true;
    }
    if fluid::is_source(above) || block_state::get_bool(above, "waterlogged") == Some(true) {
        return false;
    }
    dampening(above) < 15
}

fn is_snowy_setting(state: i32) -> bool {
    matches!(
        block_state::name(state),
        "snow" | "snow_block" | "powder_snow"
    )
}

/// `SpreadingSnowyBlock.randomTick`.
fn spread_grass<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    if !grass_can_stay_alive(level, position) {
        level.set(position, block_state::default_state("dirt"));
        return;
    }
    if level.max_local_raw_brightness(position.offset((0, 1, 0))) < 9 {
        return;
    }
    let spread = block_state::block(state).map_or(state, |block| block.default);
    for _ in 0..4 {
        let dx = level.random().next_int(3) - 1;
        let dy = level.random().next_int(5) - 3;
        let dz = level.random().next_int(3) - 1;
        let target = position.offset((dx, dy, dz));
        if !block_state::is(level.state(target), "dirt") || !grass_can_stay_alive(level, target) {
            continue;
        }
        let above = level.state(target.offset((0, 1, 0)));
        if fluid::is_water(above) || block_state::get_bool(above, "waterlogged") == Some(true) {
            continue;
        }
        level.set(
            target,
            block_state::with_bool(spread, "snowy", is_snowy_setting(above)),
        );
    }
}

/// `CropBlock.getGrowthSpeed`: más rápido sobre tierra de cultivo húmeda, más lento
/// con cultivos iguales alrededor en las dos direcciones o en diagonal.
pub fn growth_speed<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, name: &str) -> f32 {
    let mut speed = 1.0f32;
    let below = position.offset((0, -1, 0));
    for dx in -1..=1 {
        for dz in -1..=1 {
            let soil = level.state(below.offset((dx, 0, dz)));
            let mut block_speed = 0.0;
            if block_state::in_tag(soil, tag::GROWS_CROPS) {
                block_speed = if block_state::get_int(soil, "moisture").unwrap_or(0) > 0 {
                    3.0
                } else {
                    1.0
                };
            }
            if dx != 0 || dz != 0 {
                block_speed /= 4.0;
            }
            speed += block_speed;
        }
    }
    let is_same =
        |delta: (i32, i32, i32)| block_state::name(level.state(position.offset(delta))) == name;
    let horizontal = is_same((-1, 0, 0)) || is_same((1, 0, 0));
    let vertical = is_same((0, 0, -1)) || is_same((0, 0, 1));
    let diagonal =
        is_same((-1, 0, -1)) || is_same((1, 0, -1)) || is_same((1, 0, 1)) || is_same((-1, 0, 1));
    if (horizontal && vertical) || diagonal {
        speed /= 2.0;
    }
    speed
}

/// ¿Toca crecer este tic? `nextInt((int)(25 / velocidad) + 1) == 0`.
fn growth_roll<L: BlockLevel + ?Sized>(level: &mut L, speed: f32) -> bool {
    let bound = (25.0 / speed) as i32 + 1;
    level.random().next_int(bound) == 0
}

fn grow_crop<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32, name: &str) {
    if level.raw_brightness(position, 0) < 9 {
        return;
    }
    let age = block_state::get_int(state, "age").unwrap_or(0);
    if age >= crop_max_age(name) {
        return;
    }
    let speed = growth_speed(level, position, name);
    if growth_roll(level, speed) {
        level.set(position, block_state::with_int(state, "age", age + 1));
    }
}

/// `StemBlock.randomTick`: crece hasta 7 y luego pone el fruto a un lado.
fn grow_stem<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32, name: &str) {
    if level.raw_brightness(position, 0) < 9 {
        return;
    }
    let speed = growth_speed(level, position, name);
    if !growth_roll(level, speed) {
        return;
    }
    let age = block_state::get_int(state, "age").unwrap_or(0);
    if age < 7 {
        level.set(position, block_state::with_int(state, "age", age + 1));
        return;
    }
    let (fruit, attached, support) = if name == "melon_stem" {
        (
            "melon",
            "attached_melon_stem",
            tag::SUPPORTS_MELON_STEM_FRUIT,
        )
    } else {
        (
            "pumpkin",
            "attached_pumpkin_stem",
            tag::SUPPORTS_PUMPKIN_STEM_FRUIT,
        )
    };
    let direction = Facing::HORIZONTAL[level.random().next_int(4) as usize];
    let target = direction.step(position);
    let below = level.state(target.offset((0, -1, 0)));
    if level.is_empty(target) && block_state::in_tag(below, support) {
        level.set(target, block_state::default_state(fruit));
        let stem = block_state::with(
            block_state::default_state(attached),
            "facing",
            direction.name(),
        );
        level.set(position, stem);
    }
}

/// Alto de la columna del mismo bloque por debajo de `position`, contándolo a él.
fn column_height<L: BlockLevel + ?Sized>(
    level: &L,
    position: BlockCoord,
    name: &str,
    cap: i32,
) -> i32 {
    let mut height = 1;
    while height < cap + 1
        && block_state::name(level.state(position.offset((0, -height, 0)))) == name
    {
        height += 1;
    }
    height
}

/// `SugarCaneBlock.randomTick`.
fn grow_cane<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let above = position.offset((0, 1, 0));
    if !level.is_empty(above)
        || column_height(level, position, "sugar_cane", MAX_PLANT_HEIGHT) >= MAX_PLANT_HEIGHT
    {
        return;
    }
    let age = block_state::get_int(state, "age").unwrap_or(0);
    if age == 15 {
        level.set(above, block_state::default_state("sugar_cane"));
        level.set(position, block_state::with_int(state, "age", 0));
    } else {
        level.set(position, block_state::with_int(state, "age", age + 1));
    }
}

/// `CactusBlock.randomTick`, con la flor de cactus de 26.3.
fn grow_cactus<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let above = position.offset((0, 1, 0));
    if !level.is_empty(above) {
        return;
    }
    let age = block_state::get_int(state, "age").unwrap_or(0);
    let mut height = 1;
    while block_state::is(level.state(position.offset((0, -height, 0))), "cactus") {
        height += 1;
        if height == 3 && age == 15 {
            return;
        }
    }
    if age == 8 && cactus_can_survive(level, above) {
        let chance = if height >= 3 { 0.25 } else { 0.1 };
        if level.random().next_double() <= chance {
            level.set(above, block_state::default_state("cactus_flower"));
        }
    } else if age == 15 && height < 3 {
        level.set(above, block_state::default_state("cactus"));
        level.set(position, block_state::with_int(state, "age", 0));
        return;
    }
    if age < 15 {
        level.set(position, block_state::with_int(state, "age", age + 1));
    }
}

/// `BambooStalkBlock.randomTick` y `growBamboo`.
fn grow_bamboo_stalk<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    if block_state::get_int(state, "stage") != Some(0) {
        return;
    }
    let above = position.offset((0, 1, 0));
    if level.random().next_int(3) != 0
        || !level.is_empty(above)
        || level.raw_brightness(above, 0) < 9
    {
        return;
    }
    let mut below_height = 0;
    while below_height < MAX_BAMBOO_HEIGHT
        && block_state::is(
            level.state(position.offset((0, -(below_height + 1), 0))),
            "bamboo",
        )
    {
        below_height += 1;
    }
    let height = below_height + 1;
    if height >= MAX_BAMBOO_HEIGHT {
        return;
    }
    let below_pos = position.offset((0, -1, 0));
    let below = level.state(below_pos);
    let two_below_pos = position.offset((0, -2, 0));
    let two_below = level.state(two_below_pos);
    let mut leaves = "none";
    if height >= 1 {
        let below_is_bamboo = block_state::is(below, "bamboo");
        if !below_is_bamboo || block_state::get(below, "leaves") == Some("none") {
            leaves = "small";
        } else {
            leaves = "large";
            if block_state::is(two_below, "bamboo") {
                level.set(below_pos, block_state::with(below, "leaves", "small"));
                level.set(
                    two_below_pos,
                    block_state::with(two_below, "leaves", "none"),
                );
            }
        }
    }
    let age =
        if block_state::get_int(state, "age") != Some(1) && !block_state::is(two_below, "bamboo") {
            0
        } else {
            1
        };
    let stage = if (height < 11 || level.random().next_float() >= 0.25) && height != 15 {
        0
    } else {
        1
    };
    let grown = block_state::with_int(
        block_state::with(
            block_state::with_int(block_state::default_state("bamboo"), "age", age),
            "leaves",
            leaves,
        ),
        "stage",
        stage,
    );
    level.set(above, grown);
}

/// ¿Hay agua a 4 bloques en horizontal, a su altura o uno más arriba? (`isNearWater`)
fn near_water<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    for dx in -4..=4 {
        for dy in 0..=1 {
            for dz in -4..=4 {
                let state = level.state(position.offset((dx, dy, dz)));
                if fluid::is_water(state)
                    || block_state::get_bool(state, "waterlogged") == Some(true)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// `FarmlandBlock.randomTick`: se hidrata con agua o lluvia y se seca sin ellas.
fn tick_farmland<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let moisture = block_state::get_int(state, "moisture").unwrap_or(0);
    let above = position.offset((0, 1, 0));
    if !near_water(level, position) && !level.raining_at(above) {
        if moisture > 0 {
            level.set(
                position,
                block_state::with_int(state, "moisture", moisture - 1),
            );
        } else if !block_state::in_tag(level.state(above), tag::MAINTAINS_FARMLAND) {
            level.set(position, block_state::default_state("dirt"));
        }
    } else if moisture < 7 {
        level.set(position, block_state::with_int(state, "moisture", 7));
    }
}

/// ¿Puede prender por la lava? Aproxima `ignitedByLava` con la tabla del fuego.
fn lava_flammable<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    level.in_world(position) && fire::can_burn(level.state(position))
}

/// `LavaFluid.randomTick`: la lava prende fuego cerca de lo inflamable.
fn lava_sets_fire<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) {
    let passes = level.random().next_int(3);
    if passes > 0 {
        let mut target = position;
        for _ in 0..passes {
            let dx = level.random().next_int(3) - 1;
            let dz = level.random().next_int(3) - 1;
            target = target.offset((dx, 1, dz));
            if !level.in_world(target) {
                return;
            }
            let state = level.state(target);
            if state == BLOCK_STATE_AIR {
                let flammable = Facing::ALL
                    .into_iter()
                    .any(|dir| lava_flammable(level, dir.step(target)));
                if flammable {
                    let state_at = |cell: BlockCoord| level.state(cell);
                    let fire = fire::fire_state_for(&state_at, target);
                    level.set(target, fire);
                    return;
                }
            } else if !fluid::is_fluid(state) && dampening(state) == 15 {
                // Un bloque sólido corta la subida (`blocksMotion`).
                return;
            }
        }
    } else {
        for _ in 0..3 {
            let dx = level.random().next_int(3) - 1;
            let dz = level.random().next_int(3) - 1;
            let target = position.offset((dx, 0, dz));
            let above = target.offset((0, 1, 0));
            if level.is_empty(above) && lava_flammable(level, target) {
                let state_at = |cell: BlockCoord| level.state(cell);
                let fire = fire::fire_state_for(&state_at, above);
                level.set(above, fire);
            }
        }
    }
}

/// Distancia de una hoja a partir de un vecino (`getDistanceAt`): 0 junto a un tronco.
fn leaf_distance_at(state: i32) -> i32 {
    if block_state::in_tag(state, tag::PREVENTS_NEARBY_LEAF_DECAY) {
        return 0;
    }
    block_state::get_int(state, "distance").unwrap_or(MAX_LEAF_DISTANCE)
}

/// Distancia que le toca a la hoja según sus seis vecinos (`updateDistance`).
fn leaf_distance<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> i32 {
    let mut distance = MAX_LEAF_DISTANCE;
    for dir in Facing::ALL {
        distance = distance.min(leaf_distance_at(level.state(dir.step(position))) + 1);
        if distance == 1 {
            break;
        }
    }
    distance
}

fn cane_can_survive<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    let below_pos = position.offset((0, -1, 0));
    let below = level.state(below_pos);
    if block_state::is(below, "sugar_cane") {
        return true;
    }
    if !block_state::in_tag(below, tag::SUPPORTS_SUGAR_CANE) {
        return false;
    }
    Facing::HORIZONTAL.into_iter().any(|dir| {
        let side = level.state(dir.step(below_pos));
        fluid::is_water(side)
            || block_state::get_bool(side, "waterlogged") == Some(true)
            || block_state::in_tag(side, tag::SUPPORTS_SUGAR_CANE_ADJACENTLY)
    })
}

fn cactus_can_survive<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    for dir in Facing::HORIZONTAL {
        let side = level.state(dir.step(position));
        if side != BLOCK_STATE_AIR && !fluid::is_fluid(side) && dampening(side) == 15 {
            return false;
        }
        if fluid::is_lava(side) {
            return false;
        }
    }
    let below = level.state(position.offset((0, -1, 0)));
    (block_state::is(below, "cactus") || block_state::in_tag(below, tag::SUPPORTS_CACTUS))
        && !fluid::is_lava(level.state(position.offset((0, 1, 0))))
}

fn bamboo_can_survive<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    block_state::in_tag(
        level.state(position.offset((0, -1, 0))),
        tag::SUPPORTS_BAMBOO,
    )
}

/// Un vecino directo cambió: las hojas recalculan su distancia y las plantas sin
/// apoyo se rompen. Devuelve `false` si el bloque no es de este módulo.
pub fn neighbor_changed<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    from: Option<BlockCoord>,
) -> bool {
    let state = level.state(position);
    let name = block_state::name(state);
    let Some(from) = from else {
        return false;
    };
    match name {
        "sugar_cane" | "cactus" | "bamboo" | "bamboo_sapling" => {
            if !level.is_scheduled(position) {
                level.schedule(position, 1, priority::NORMAL);
            }
        }
        "attached_melon_stem" | "attached_pumpkin_stem" => {
            let fruit = if name == "attached_melon_stem" {
                "melon"
            } else {
                "pumpkin"
            };
            let stem = if name == "attached_melon_stem" {
                "melon_stem"
            } else {
                "pumpkin_stem"
            };
            if let Some(facing) = facing_of(state) {
                if facing.step(position) == from && !block_state::is(level.state(from), fruit) {
                    level.set(
                        position,
                        block_state::with_int(block_state::default_state(stem), "age", 7),
                    );
                }
            }
        }
        _ if name.ends_with("_sapling") => {
            if !block_state::in_tag(
                level.state(position.offset((0, -1, 0))),
                tag::SUPPORTS_VEGETATION,
            ) {
                level.destroy(position, true);
            }
        }
        _ if block_state::in_tag(state, tag::LEAVES) => {
            let through = leaf_distance_at(level.state(from)) + 1;
            if (through != 1 || block_state::get_int(state, "distance") != Some(through))
                && !level.is_scheduled(position)
            {
                level.schedule(position, 1, priority::NORMAL);
            }
        }
        _ => return false,
    }
    true
}

/// Unas hojas recién puestas (no las del jugador) calculan su distancia.
pub fn placed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) -> bool {
    let state = level.state(position);
    if !block_state::in_tag(state, tag::LEAVES) {
        return false;
    }
    if block_state::get_bool(state, "persistent") == Some(false)
        && leaf_distance(level, position) != block_state::get_int(state, "distance").unwrap_or(0)
        && !level.is_scheduled(position)
    {
        level.schedule(position, 1, priority::NORMAL);
    }
    true
}

/// Ticks programados de este módulo: distancia de las hojas y plantas sin apoyo.
pub fn scheduled_tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) -> bool {
    let state = level.state(position);
    let name = block_state::name(state);
    let survives = match name {
        "sugar_cane" => cane_can_survive(level, position),
        "cactus" => cactus_can_survive(level, position),
        "bamboo" | "bamboo_sapling" => bamboo_can_survive(level, position),
        _ if block_state::in_tag(state, tag::LEAVES) => {
            let distance = leaf_distance(level, position);
            level.set(position, block_state::with_int(state, "distance", distance));
            return true;
        }
        _ => return false,
    };
    if !survives {
        level.destroy(position, true);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::block_update;
    use super::super::level::test_level::TestLevel;
    use super::*;

    fn at(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new(x, y, z)
    }

    /// Repite ticks aleatorios sobre una casilla, como si el azar la eligiera siempre.
    fn tick_times(level: &mut TestLevel, position: BlockCoord, times: usize) {
        for _ in 0..times {
            let state = level.state(position);
            if is_randomly_ticking(state) {
                random_tick(level, position, state);
            }
            block_update::run_tick(level);
        }
    }

    #[test]
    fn only_growing_blocks_tick() {
        assert!(is_randomly_ticking(block_state::default_state(
            "grass_block"
        )));
        assert!(is_randomly_ticking(block_state::default_state("wheat")));
        let ripe = block_state::with_int(block_state::default_state("wheat"), "age", 7);
        assert!(!is_randomly_ticking(ripe));
        assert!(!is_randomly_ticking(block_state::default_state("stone")));
        assert!(!is_randomly_ticking(BLOCK_STATE_AIR));
        let leaves = block_state::default_state("oak_leaves");
        assert!(
            is_randomly_ticking(leaves),
            "por defecto distancia 7 y no persistentes"
        );
        assert!(!is_randomly_ticking(block_state::with_bool(
            leaves,
            "persistent",
            true
        )));
        assert!(is_randomly_ticking(fluid::LAVA));
    }

    #[test]
    fn grass_spreads_to_lit_dirt_and_dies_under_a_block() {
        let mut level = TestLevel::default();
        let grass = at(0, 5, 0);
        level.named(grass, "grass_block");
        for (x, z) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            level.named(at(x, 5, z), "dirt");
        }
        tick_times(&mut level, grass, 200);
        let converted = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .filter(|&(x, z)| block_state::is(level.state(at(x, 5, z)), "grass_block"))
            .count();
        assert!(converted >= 3, "se extendió a {converted}");
        // Sin luz no se extiende.
        let mut dark = TestLevel {
            sky: 0,
            ..TestLevel::default()
        };
        dark.named(grass, "grass_block");
        dark.named(at(1, 5, 0), "dirt");
        tick_times(&mut dark, grass, 200);
        assert!(block_state::is(dark.state(at(1, 5, 0)), "dirt"));
        // Con un bloque opaco encima, muere.
        level.named(at(0, 6, 0), "stone");
        tick_times(&mut level, grass, 1);
        assert!(block_state::is(level.state(grass), "dirt"));
    }

    #[test]
    fn crops_grow_with_light_and_faster_on_wet_farmland() {
        let mut level = TestLevel::default();
        let wet = block_state::with_int(block_state::default_state("farmland"), "moisture", 7);
        let dry = block_state::default_state("farmland");
        level.put(at(0, 4, 0), wet);
        level.put(at(10, 4, 0), dry);
        assert!(
            growth_speed(&level, at(0, 5, 0), "wheat")
                > growth_speed(&level, at(10, 5, 0), "wheat")
        );
        let wheat = at(0, 5, 0);
        level.named(wheat, "wheat");
        tick_times(&mut level, wheat, 400);
        assert_eq!(block_state::get_int(level.state(wheat), "age"), Some(7));
        let mut dark = TestLevel {
            sky: 5,
            ..TestLevel::default()
        };
        dark.put(at(0, 4, 0), wet);
        dark.named(wheat, "wheat");
        tick_times(&mut dark, wheat, 400);
        assert_eq!(block_state::get_int(dark.state(wheat), "age"), Some(0));
    }

    #[test]
    fn a_ripe_stem_places_its_fruit_and_reverts_when_it_is_taken() {
        let mut level = TestLevel {
            floor: 5,
            ..TestLevel::default()
        };
        let stem = at(0, 5, 0);
        level.put(at(0, 4, 0), block_state::default_state("farmland"));
        level.put(
            stem,
            block_state::with_int(block_state::default_state("pumpkin_stem"), "age", 7),
        );
        for x in -1..=1 {
            for z in -1..=1 {
                if (x, z) != (0, 0) {
                    level.named(at(x, 4, z), "dirt");
                }
            }
        }
        tick_times(&mut level, stem, 600);
        let state = level.state(stem);
        assert!(
            block_state::is(state, "attached_pumpkin_stem"),
            "{}",
            block_state::name(state)
        );
        let facing = facing_of(state).unwrap();
        assert!(block_state::is(level.state(facing.step(stem)), "pumpkin"));
        level.set(facing.step(stem), BLOCK_STATE_AIR);
        block_update::run_tick(&mut level);
        assert!(block_state::is(level.state(stem), "pumpkin_stem"));
    }

    #[test]
    fn sugar_cane_and_cactus_grow_three_high() {
        let mut level = TestLevel::default();
        let cane = at(0, 5, 0);
        level.named(at(0, 4, 0), "sand");
        level.put(at(1, 4, 0), fluid::WATER);
        level.named(cane, "sugar_cane");
        for _ in 0..200 {
            for y in 5..=7 {
                let cell = at(0, y, 0);
                tick_times(&mut level, cell, 1);
            }
        }
        assert!(block_state::is(level.state(at(0, 7, 0)), "sugar_cane"));
        assert_eq!(level.state(at(0, 8, 0)), BLOCK_STATE_AIR);

        let mut level = TestLevel::default();
        let cactus = at(0, 5, 0);
        level.named(at(0, 4, 0), "sand");
        level.named(cactus, "cactus");
        for _ in 0..300 {
            for y in 5..=7 {
                tick_times(&mut level, at(0, y, 0), 1);
            }
        }
        // Crece o le sale una flor (a la edad 8, que corta el crecimiento como en vanilla).
        let second = level.state(at(0, 6, 0));
        assert!(block_state::is(second, "cactus") || block_state::is(second, "cactus_flower"));
        assert!(
            !block_state::is(level.state(at(0, 8, 0)), "cactus"),
            "tres de alto como mucho"
        );
        // La caña sin agua al lado se rompe.
        let mut dry = TestLevel::default();
        dry.named(at(0, 4, 0), "sand");
        dry.named(at(0, 5, 0), "sugar_cane");
        dry.sim.note_change(at(0, 4, 0));
        block_update::run_tick(&mut dry);
        block_update::run_tick(&mut dry);
        assert_eq!(dry.state(at(0, 5, 0)), BLOCK_STATE_AIR);
    }

    #[test]
    fn bamboo_grows_up_from_a_sapling() {
        let mut level = TestLevel::default();
        level.named(at(0, 4, 0), "dirt");
        level.named(at(0, 5, 0), "bamboo_sapling");
        tick_times(&mut level, at(0, 5, 0), 100);
        assert!(block_state::is(level.state(at(0, 6, 0)), "bamboo"));
        for _ in 0..200 {
            for y in 6..=12 {
                tick_times(&mut level, at(0, y, 0), 1);
            }
        }
        assert!(block_state::is(level.state(at(0, 8, 0)), "bamboo"));
    }

    #[test]
    fn leaves_far_from_logs_decay_and_near_ones_stay() {
        let mut level = TestLevel::default();
        let log = at(0, 5, 0);
        level.named(log, "oak_log");
        let near = at(1, 5, 0);
        let far = at(2, 5, 0);
        level.set(near, block_state::default_state("oak_leaves"));
        level.set(far, block_state::default_state("oak_leaves"));
        for _ in 0..3 {
            block_update::run_tick(&mut level);
        }
        assert_eq!(block_state::get_int(level.state(near), "distance"), Some(1));
        assert_eq!(block_state::get_int(level.state(far), "distance"), Some(2));
        assert!(!is_randomly_ticking(level.state(near)));
        // Sin el tronco, la distancia sube a 7 y se pudren soltando su botín.
        level.set(log, BLOCK_STATE_AIR);
        for _ in 0..10 {
            block_update::run_tick(&mut level);
        }
        assert_eq!(block_state::get_int(level.state(near), "distance"), Some(7));
        tick_times(&mut level, near, 1);
        tick_times(&mut level, far, 1);
        assert_eq!(level.state(near), BLOCK_STATE_AIR);
        assert_eq!(level.state(far), BLOCK_STATE_AIR);
        assert_eq!(level.sim.broken.len(), 2);
        // Las del jugador (persistentes) no se pudren.
        let mut placed = TestLevel::default();
        let leaves =
            block_state::with_bool(block_state::default_state("oak_leaves"), "persistent", true);
        placed.set(near, leaves);
        tick_times(&mut placed, near, 5);
        assert_eq!(placed.state(near), leaves);
    }

    #[test]
    fn ice_and_snow_melt_next_to_bright_light() {
        let mut level = TestLevel::default();
        level.named(at(0, 5, 0), "ice");
        level.named(at(2, 5, 0), "snow");
        level.block_light = 10;
        tick_times(&mut level, at(0, 5, 0), 1);
        tick_times(&mut level, at(2, 5, 0), 1);
        assert!(block_state::is(level.state(at(0, 5, 0)), "ice"));
        assert!(block_state::is(level.state(at(2, 5, 0)), "snow"));
        level.block_light = 14;
        tick_times(&mut level, at(0, 5, 0), 1);
        tick_times(&mut level, at(2, 5, 0), 1);
        assert_eq!(level.state(at(0, 5, 0)), fluid::WATER);
        assert_eq!(level.state(at(2, 5, 0)), BLOCK_STATE_AIR);
    }

    #[test]
    fn farmland_dries_without_water_and_wets_with_it() {
        let mut level = TestLevel::default();
        let farmland = at(0, 5, 0);
        level.put(
            farmland,
            block_state::with_int(block_state::default_state("farmland"), "moisture", 2),
        );
        tick_times(&mut level, farmland, 2);
        assert_eq!(
            block_state::get_int(level.state(farmland), "moisture"),
            Some(0)
        );
        tick_times(&mut level, farmland, 1);
        assert!(block_state::is(level.state(farmland), "dirt"));
        let mut wet = TestLevel::default();
        wet.named(farmland, "farmland");
        wet.put(at(3, 5, 0), fluid::WATER);
        tick_times(&mut wet, farmland, 1);
        assert_eq!(
            block_state::get_int(wet.state(farmland), "moisture"),
            Some(7)
        );
        // Con un cultivo encima no vuelve a tierra aunque se seque.
        let mut crop = TestLevel::default();
        crop.named(farmland, "farmland");
        crop.named(at(0, 6, 0), "wheat");
        tick_times(&mut crop, farmland, 3);
        assert!(block_state::is(crop.state(farmland), "farmland"));
    }

    #[test]
    fn saplings_grow_into_a_tree() {
        let mut level = TestLevel {
            floor: 5,
            ..TestLevel::default()
        };
        let sapling = at(0, 5, 0);
        level.named(at(0, 4, 0), "dirt");
        level.named(sapling, "oak_sapling");
        tick_times(&mut level, sapling, 400);
        assert!(block_state::is(level.state(sapling), "oak_log"));
        assert!(block_state::is(level.state(at(0, 8, 0)), "oak_log"));
        let leaves = (-2..=2)
            .flat_map(|x| (-2..=2).flat_map(move |z| (6..=12).map(move |y| at(x, y, z))))
            .filter(|&cell| block_state::is(level.state(cell), "oak_leaves"))
            .count();
        assert!(leaves > 20, "copa de {leaves} hojas");
        // Las hojas del árbol no se pudren: todas quedan a menos de 7 del tronco.
        for _ in 0..3 {
            block_update::run_tick(&mut level);
        }
        let decaying = (-2..=2)
            .flat_map(|x| (-2..=2).flat_map(move |z| (6..=12).map(move |y| at(x, y, z))))
            .filter(|&cell| {
                let state = level.state(cell);
                block_state::is(state, "oak_leaves") && is_randomly_ticking(state)
            })
            .count();
        assert_eq!(decaying, 0);
    }

    #[test]
    fn lava_sets_nearby_wood_on_fire() {
        let mut lit = false;
        for seed in 1..40u64 {
            let mut level = TestLevel::default();
            level.sim.random = super::super::scheduled_ticks::TickRandom::new(seed);
            let lava = at(0, 5, 0);
            level.put(lava, fluid::LAVA);
            for x in -2..=2 {
                for z in -2..=2 {
                    level.named(at(x, 7, z), "oak_planks");
                    if (x, z) != (0, 0) {
                        level.named(at(x, 5, z), "oak_planks");
                    }
                }
            }
            for _ in 0..20 {
                random_tick(&mut level, lava, fluid::LAVA);
            }
            if level.writes.iter().any(|(_, state)| fire::is_fire(*state)) {
                lit = true;
                break;
            }
        }
        assert!(lit);
    }
}
