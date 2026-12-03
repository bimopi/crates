//! Árboles, pasto, flores y el resto de la vegetación de cada bioma.
//!
//! Se calcula con la semilla, igual que el terreno, y se guarda en la caché del
//! chunk: no pasa por `set_block_state`, así que no ensucia `world-overrides.txt`.
//! Un árbol en el borde se genera desde su raíz, aunque la raíz esté en el chunk
//! de al lado, y solo se escriben los bloques que caen dentro.

use std::collections::HashMap;

use super::block_state;
use super::flat_world::{BLOCK_STATE_AIR, MIN_Y, WORLD_HEIGHT};
use super::fluid;
use super::terrain::{self, block_in_column, Biome, Column, SEA_LEVEL};

/// Troncos verticales: el estado por defecto es el eje X y el siguiente es el eje Y.
const OAK_LOG: i32 = 141;
const SPRUCE_LOG: i32 = 144;
const BIRCH_LOG: i32 = 147;
const JUNGLE_LOG: i32 = 150;
const ACACIA_LOG: i32 = 153;
const CHERRY_LOG: i32 = 156;
const DARK_OAK_LOG: i32 = 159;
const PALE_OAK_LOG: i32 = 162;
const MANGROVE_LOG: i32 = 165;

const OAK_LEAVES: i32 = 294;
const SPRUCE_LEAVES: i32 = 322;
const BIRCH_LEAVES: i32 = 350;
const JUNGLE_LEAVES: i32 = 378;
const ACACIA_LEAVES: i32 = 406;
const CHERRY_LEAVES: i32 = 434;
const DARK_OAK_LEAVES: i32 = 462;
const PALE_OAK_LEAVES: i32 = 490;
const MANGROVE_LEAVES: i32 = 518;

pub const SHORT_GRASS: i32 = 2363;
const FERN: i32 = 2364;
const DEAD_BUSH: i32 = 2365;
const MOSS_CARPET: i32 = 33663;
const PINK_PETALS: i32 = 33664;
const DANDELION: i32 = 3813;
const POPPY: i32 = 3816;
const BLUE_ORCHID: i32 = 3817;
const ALLIUM: i32 = 3818;
const AZURE_BLUET: i32 = 3819;
const RED_TULIP: i32 = 3820;
const ORANGE_TULIP: i32 = 3821;
const WHITE_TULIP: i32 = 3822;
const PINK_TULIP: i32 = 3823;
const OXEYE_DAISY: i32 = 3824;
const CORNFLOWER: i32 = 3825;
const LILY_OF_THE_VALLEY: i32 = 3827;
const TORCHFLOWER: i32 = 3815;
const BROWN_MUSHROOM: i32 = 3828;
const RED_MUSHROOM: i32 = 3829;
const AZALEA: i32 = 33661;
const FLOWERING_AZALEA: i32 = 33662;
const FIREFLY_BUSH: i32 = 35722;
const LEAF_LITTER: i32 = 33696;
const WILDFLOWERS: i32 = 33680;

/// La mitad de abajo es el estado por defecto; la de arriba es el anterior.
const TALL_GRASS: i32 = 14771;
const LARGE_FERN: i32 = 14773;
const SUNFLOWER: i32 = 14763;
const LILAC: i32 = 14765;
const ROSE_BUSH: i32 = 14767;
const PEONY: i32 = 14769;

const CACTUS: i32 = 8599;
const CACTUS_FLOWER: i32 = 8615;
const SUGAR_CANE: i32 = 8617;
const BAMBOO: i32 = 18636;
const SNOW_LAYER: i32 = 8589;
const PUMPKIN: i32 = 10066;
const MELON: i32 = 10067;
const PACKED_ICE: i32 = 14761;
const BLUE_ICE: i32 = 18632;
const MUSHROOM_STEM: i32 = 9628;
const RED_MUSHROOM_BLOCK: i32 = 9564;
const BROWN_MUSHROOM_BLOCK: i32 = 9500;

const FLOWERS: [i32; 12] = [
    DANDELION,
    POPPY,
    ALLIUM,
    AZURE_BLUET,
    RED_TULIP,
    ORANGE_TULIP,
    WHITE_TULIP,
    PINK_TULIP,
    OXEYE_DAISY,
    CORNFLOWER,
    LILY_OF_THE_VALLEY,
    TORCHFLOWER,
];

/// Radio, en bloques, que una copa puede invadir el chunk vecino.
const MARGIN: i32 = 10;
/// Radio de suelo que tiene que ser del mismo bioma y casi plano bajo un árbol.
const GROUND_RADIUS: i32 = 3;
/// Sin troncos junto al origen: el jugador no aparece dentro de un árbol.
const CLEARING: i64 = 12 * 12;

/// ¿El jugador lo atraviesa? Hojas, pasto, flores y nieve. El tronco y el cactus, no.
pub fn passes_through(state: i32) -> bool {
    is_leaves(state) || is_plant(state) || state == SNOW_LAYER
}

/// Bloques que deben desaparecer al perder su apoyo inferior.
/// Las hojas usan su distancia a los troncos y se revisan por separado.
pub fn needs_neighbor_support(state: i32) -> bool {
    is_plant(state)
        || block_state::is(state, "snow")
        || block_state::is(state, "cactus")
        || sits_on_top(block_state::name(state))
}

/// Alfombras, placas y el polvo de redstone se apoyan en la cara de abajo.
fn sits_on_top(name: &str) -> bool {
    name.ends_with("_carpet")
        || name.ends_with("_pressure_plate")
        || matches!(
            name,
            "redstone_wire"
                | "repeater"
                | "comparator"
                | "rail"
                | "powered_rail"
                | "detector_rail"
                | "activator_rail"
        )
}

/// Comprueba el bloque inmediatamente inferior para plantas que dependen del suelo.
pub fn has_support(state: i32, below: i32) -> bool {
    if is_double_upper(state) {
        return block_state::same_block(below, state)
            && block_state::get(below, "half") == Some("lower");
    }

    let name = block_state::name(state);
    match name {
        "bamboo" | "bamboo_sapling" => {
            block_state::is(below, "bamboo")
                || block_state::in_tag(below, block_state::tag::SUPPORTS_BAMBOO)
        }
        "sugar_cane" => {
            block_state::is(below, "sugar_cane")
                || block_state::in_tag(below, block_state::tag::SUPPORTS_SUGAR_CANE)
        }
        "cactus" => {
            block_state::is(below, "cactus")
                || block_state::in_tag(below, block_state::tag::SUPPORTS_CACTUS)
        }
        "cactus_flower" => block_state::is(below, "cactus"),
        "moss_carpet" | "pale_moss_carpet" | "leaf_litter" | "pink_petals" | "wildflowers"
        | "brown_mushroom" | "red_mushroom" | "snow" | "seagrass" => {
            below != BLOCK_STATE_AIR && !fluid::is_fluid(below) && !passes_through(below)
        }
        "dead_bush" | "short_dry_grass" | "tall_dry_grass" => {
            let ground = block_state::name(below);
            block_state::in_tag(below, block_state::tag::SUPPORTS_VEGETATION)
                || matches!(
                    ground,
                    "sand" | "red_sand" | "terracotta" | "mud" | "coarse_dirt" | "rooted_dirt"
                )
                || ground.ends_with("_terracotta")
        }
        name if sits_on_top(name) => {
            below != BLOCK_STATE_AIR && !fluid::is_fluid(below) && !passes_through(below)
        }
        _ => block_state::in_tag(below, block_state::tag::SUPPORTS_VEGETATION),
    }
}

fn is_double(state: i32) -> bool {
    matches!(
        block_state::name(state),
        "tall_grass" | "large_fern" | "sunflower" | "lilac" | "rose_bush" | "peony"
    )
}

pub fn is_double_upper(state: i32) -> bool {
    block_state::get(state, "half") == Some("upper")
        && matches!(
            block_state::name(state),
            "tall_grass"
                | "large_fern"
                | "sunflower"
                | "lilac"
                | "rose_bush"
                | "peony"
                | "tall_seagrass"
        )
}

/// Cuánto frena la luz del cielo. Las hojas restan uno; el pasto no resta.
pub fn opacity(state: i32) -> u8 {
    if state == BLOCK_STATE_AIR {
        0
    } else if fluid::is_water(state) {
        2
    } else if is_leaves(state) {
        1
    } else if passes_through(state) {
        0
    } else {
        15
    }
}

/// Luz de los estados que la tabla general trataría como opacos siendo transparentes.
pub fn light_override(state: i32) -> Option<(u8, u8)> {
    if fluid::is_water(state) {
        Some((0, 2))
    } else if fluid::is_lava(state) {
        Some((15, 15))
    } else if is_leaves(state) {
        Some((0, 1))
    } else if passes_through(state) {
        Some((0, 0))
    } else {
        None
    }
}

fn is_leaves(state: i32) -> bool {
    matches!(
        state,
        OAK_LEAVES
            | SPRUCE_LEAVES
            | BIRCH_LEAVES
            | JUNGLE_LEAVES
            | ACACIA_LEAVES
            | CHERRY_LEAVES
            | DARK_OAK_LEAVES
            | PALE_OAK_LEAVES
            | MANGROVE_LEAVES
    )
}

pub fn is_plant(state: i32) -> bool {
    block_state::in_tag(state, block_state::tag::SAPLINGS) || grounded_plant(block_state::name(state))
}

/// Cualquier estado del bloque, no solo el id por defecto.
fn grounded_plant(name: &str) -> bool {
    matches!(
        name,
        "short_grass"
            | "fern"
            | "dead_bush"
            | "bush"
            | "red_shrub"
            | "short_dry_grass"
            | "tall_dry_grass"
            | "seagrass"
            | "tall_seagrass"
            | "moss_carpet"
            | "pale_moss_carpet"
            | "pink_petals"
            | "wildflowers"
            | "leaf_litter"
            | "firefly_bush"
            | "sugar_cane"
            | "bamboo"
            | "bamboo_sapling"
            | "cactus_flower"
            | "sweet_berry_bush"
            | "tall_grass"
            | "large_fern"
            | "sunflower"
            | "lilac"
            | "rose_bush"
            | "peony"
            | "azalea"
            | "flowering_azalea"
            | "brown_mushroom"
            | "red_mushroom"
            | "dandelion"
            | "poppy"
            | "blue_orchid"
            | "allium"
            | "azure_bluet"
            | "red_tulip"
            | "orange_tulip"
            | "white_tulip"
            | "pink_tulip"
            | "oxeye_daisy"
            | "cornflower"
            | "lily_of_the_valley"
            | "torchflower"
            | "wither_rose"
            | "mangrove_propagule"
    )
}

#[derive(Clone, Copy)]
struct Feature {
    spacing: i32,
    salt: u64,
    shape: Shape,
}

#[derive(Clone, Copy)]
enum Shape {
    Blob {
        log: i32,
        leaves: i32,
        min: i32,
        extra: i32,
    },
    Cone {
        log: i32,
        leaves: i32,
        min: i32,
        extra: i32,
    },
    Acacia,
    Jungle,
    DarkOak,
    Mangrove,
    Pale,
    Mushroom {
        cap: i32,
    },
    Cactus,
    Bamboo,
    IceSpike,
}

/// Lo que se decora de un chunk: los bloques sueltos, la altura de la copa de cada columna
/// y de dónde salen las columnas del terreno (las del lote ya calculadas, o al vuelo).
struct Canvas<'a> {
    chunk_x: i32,
    chunk_z: i32,
    columns: &'a dyn Fn(i32, i32) -> Column,
    blocks: HashMap<(u8, i32), i32>,
    sky: [i32; 256],
}

/// Decoración de un chunk: bloques sueltos (índice local z·16+x, y) y la altura máxima
/// de cada columna, para no tratar el bosque como cielo abierto.
pub fn decorate(
    chunk_x: i32,
    chunk_z: i32,
    columns: &[Column; 256],
    column_at: &dyn Fn(i32, i32) -> Column,
) -> (HashMap<(u8, i32), i32>, [i32; 256]) {
    let mut canvas = Canvas {
        chunk_x,
        chunk_z,
        columns: column_at,
        blocks: HashMap::new(),
        sky: columns.map(|column| column.sky_top),
    };
    grow_features(&mut canvas);
    grow_cover(&mut canvas, columns);
    (canvas.blocks, canvas.sky)
}
fn grow_features(canvas: &mut Canvas) {
    let min_x = canvas.chunk_x * 16 - MARGIN;
    let max_x = canvas.chunk_x * 16 + 16 + MARGIN;
    let min_z = canvas.chunk_z * 16 - MARGIN;
    let max_z = canvas.chunk_z * 16 + 16 + MARGIN;
    for x in min_x..max_x {
        for z in min_z..max_z {
            if clearing(x, z) {
                continue;
            }
            let column = (canvas.columns)(x, z);
            let roll = terrain::mix(x, z, 40);
            for feature in features(column.biome).into_iter().flatten() {
                if is_origin(x, z, feature.spacing, feature.salt) && grounded(canvas, x, z, column)
                {
                    stamp(canvas, x, z, column, feature.shape, roll);
                }
            }
        }
    }
}

/// Un árbol solo nace si su copa cae sobre el mismo bioma y a la misma altura, sin agua
/// encima. Si no, sale flotando, enterrado o copiado en el bioma de al lado.
fn grounded(canvas: &Canvas, x: i32, z: i32, column: Column) -> bool {
    if column.sky_top != column.height {
        return false;
    }
    (-GROUND_RADIUS..=GROUND_RADIUS).all(|dx| {
        (-GROUND_RADIUS..=GROUND_RADIUS).all(|dz| {
            let near = (canvas.columns)(x + dx, z + dz);
            near.biome == column.biome && (near.height - column.height).abs() <= 1
        })
    })
}

fn is_origin(x: i32, z: i32, spacing: i32, salt: u64) -> bool {
    if spacing <= 1 {
        return false;
    }
    let cx = x.div_euclid(spacing);
    let cz = z.div_euclid(spacing);
    let ox = cx * spacing + (terrain::mix(cx, cz, salt) % spacing as u64) as i32;
    let oz = cz * spacing + (terrain::mix(cx, cz, salt.wrapping_add(1)) % spacing as u64) as i32;
    x == ox && z == oz
}

fn clearing(x: i32, z: i32) -> bool {
    let (x, z) = (i64::from(x), i64::from(z));
    x * x + z * z <= CLEARING
}

fn stamp(canvas: &mut Canvas, x: i32, z: i32, column: Column, shape: Shape, roll: u64) {
    let floor = column.height;
    match shape {
        Shape::Blob {
            log,
            leaves,
            min,
            extra,
        } => {
            let height = min + (roll % (extra as u64 + 1)) as i32;
            trunk(canvas, x, z, floor, height, log);
            blob(canvas, x, z, floor + height, 2, leaves);
        }
        Shape::Cone {
            log,
            leaves,
            min,
            extra,
        } => {
            let height = min + (roll % (extra as u64 + 1)) as i32;
            trunk(canvas, x, z, floor, height, log);
            cone(canvas, x, z, floor, height, leaves);
        }
        Shape::Acacia => acacia(canvas, x, z, floor, roll),
        Shape::Jungle => {
            let height = 9 + (roll % 5) as i32;
            trunk(canvas, x, z, floor, height, JUNGLE_LOG);
            canopy(canvas, x, z, floor + height, 3, 3, JUNGLE_LEAVES);
        }
        Shape::DarkOak => dark_oak(canvas, x, z, floor),
        Shape::Mangrove => mangrove(canvas, x, z, floor, roll),
        Shape::Pale => {
            let height = 5 + (roll % 3) as i32;
            trunk(canvas, x, z, floor, height, PALE_OAK_LOG);
            blob(canvas, x, z, floor + height, 2, PALE_OAK_LEAVES);
        }
        Shape::Mushroom { cap } => mushroom(canvas, x, z, floor, cap, roll),
        Shape::Cactus => cactus(canvas, x, z, column, roll),
        Shape::Bamboo => {
            let height = 6 + (roll % 8) as i32;
            trunk(canvas, x, z, floor, height, BAMBOO);
        }
        Shape::IceSpike => ice_spike(canvas, x, z, floor, roll),
    }
}

fn trunk(canvas: &mut Canvas, x: i32, z: i32, floor: i32, height: i32, state: i32) {
    for dy in 1..=height {
        put(canvas, x, floor + dy, z, state, true);
    }
}
include!("foliage/features_to_plant.rs");
include!("foliage/cover_plant_to_grass_and_leaves_do.rs");
