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
        "chorus_flower" => block_state::get_int(state, "age") < Some(5),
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
        "chorus_flower" => grow_chorus_flower(level, position, state),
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
            // En el Nether el agua se evapora al derretirse (`IceBlock.melt`).
            let (_, block) = level.light(position);
            if i32::from(block) > 11 - 1 {
                let melted = if level.dimension() == super::dimensions::Dimension::Nether {
                    BLOCK_STATE_AIR
                } else {
                    fluid::WATER
                };
                level.set(position, melted);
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
include!("random_tick/grow_bamboo_stalk_to_scheduled_tick.rs");
include!("random_tick/at_to_lava_sets_nearby_wood.rs");
