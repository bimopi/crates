//! Árboles, pasto, flores y el resto de la vegetación de cada bioma.
//!
//! Se calcula con la semilla, igual que el terreno, y se guarda en la caché del
//! chunk: no pasa por `set_block_state`, así que no ensucia `world-overrides.txt`.
//! Un árbol en el borde se genera desde su raíz, aunque la raíz esté en el chunk
//! de al lado, y solo se escriben los bloques que caen dentro.

use std::collections::HashMap;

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
const TALL_GRASS_TOP: i32 = TALL_GRASS - 1;
const LARGE_FERN_TOP: i32 = LARGE_FERN - 1;
const SUNFLOWER_TOP: i32 = SUNFLOWER - 1;
const LILAC_TOP: i32 = LILAC - 1;
const ROSE_BUSH_TOP: i32 = ROSE_BUSH - 1;
const PEONY_TOP: i32 = PEONY - 1;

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
/// Sin troncos junto al origen: el jugador no aparece dentro de un árbol.
const CLEARING: i64 = 12 * 12;

/// ¿El jugador lo atraviesa? Hojas, pasto, flores y nieve. El tronco y el cactus, no.
pub fn passes_through(state: i32) -> bool {
    is_leaves(state) || is_plant(state) || state == SNOW_LAYER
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

fn is_plant(state: i32) -> bool {
    matches!(
        state,
        SHORT_GRASS
            | FERN
            | DEAD_BUSH
            | MOSS_CARPET
            | PINK_PETALS
            | DANDELION
            | POPPY
            | BLUE_ORCHID
            | ALLIUM
            | AZURE_BLUET
            | RED_TULIP
            | ORANGE_TULIP
            | WHITE_TULIP
            | PINK_TULIP
            | OXEYE_DAISY
            | CORNFLOWER
            | LILY_OF_THE_VALLEY
            | TORCHFLOWER
            | BROWN_MUSHROOM
            | RED_MUSHROOM
            | AZALEA
            | FLOWERING_AZALEA
            | FIREFLY_BUSH
            | LEAF_LITTER
            | WILDFLOWERS
            | SUGAR_CANE
            | BAMBOO
            | CACTUS_FLOWER
    ) || is_double(state)
}

fn is_double(state: i32) -> bool {
    matches!(
        state,
        TALL_GRASS | TALL_GRASS_TOP
            | LARGE_FERN | LARGE_FERN_TOP
            | SUNFLOWER | SUNFLOWER_TOP
            | LILAC | LILAC_TOP
            | ROSE_BUSH | ROSE_BUSH_TOP
            | PEONY | PEONY_TOP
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
    Blob { log: i32, leaves: i32, min: i32, extra: i32 },
    Cone { log: i32, leaves: i32, min: i32, extra: i32 },
    Acacia,
    Jungle,
    DarkOak,
    Mangrove,
    Pale,
    Mushroom { cap: i32 },
    Cactus,
    Bamboo,
    IceSpike,
}

/// Decoración de un chunk: bloques sueltos (índice local z·16+x, y) y la altura
/// máxima de cada columna, para no tratar el bosque como cielo abierto.
pub fn decorate(
    chunk_x: i32,
    chunk_z: i32,
    columns: &[Column; 256],
) -> (HashMap<(u8, i32), i32>, [i32; 256]) {
    let mut blocks: HashMap<(u8, i32), i32> = HashMap::new();
    let mut sky = columns.map(|column| column.sky_top);
    grow_features(chunk_x, chunk_z, &mut blocks, &mut sky);
    grow_cover(chunk_x, chunk_z, columns, &mut blocks, &mut sky);
    (blocks, sky)
}

fn grow_features(
    chunk_x: i32,
    chunk_z: i32,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    let min_x = chunk_x * 16 - MARGIN;
    let max_x = chunk_x * 16 + 16 + MARGIN;
    let min_z = chunk_z * 16 - MARGIN;
    let max_z = chunk_z * 16 + 16 + MARGIN;
    for x in min_x..max_x {
        for z in min_z..max_z {
            if clearing(x, z) {
                continue;
            }
            let column = terrain::column(x, z);
            let roll = terrain::mix(x, z, 40);
            for feature in features(column.biome).into_iter().flatten() {
                if is_origin(x, z, feature.spacing, feature.salt) {
                    stamp(chunk_x, chunk_z, x, z, column, feature.shape, roll, blocks, sky);
                }
            }
        }
    }
}

fn features(biome: Biome) -> [Option<Feature>; 2] {
    let one = |spacing, salt, shape| [Some(Feature { spacing, salt, shape }), None];
    match biome {
        Biome::Plains | Biome::SunflowerPlains | Biome::Meadow => {
            one(24, 1, Shape::Blob { log: OAK_LOG, leaves: OAK_LEAVES, min: 4, extra: 2 })
        }
        Biome::Forest | Biome::WindsweptForest => {
            one(8, 2, Shape::Blob { log: OAK_LOG, leaves: OAK_LEAVES, min: 4, extra: 2 })
        }
        Biome::FlowerForest => {
            one(14, 3, Shape::Blob { log: OAK_LOG, leaves: OAK_LEAVES, min: 4, extra: 2 })
        }
        Biome::BirchForest => {
            one(8, 4, Shape::Blob { log: BIRCH_LOG, leaves: BIRCH_LEAVES, min: 5, extra: 2 })
        }
        Biome::OldGrowthBirchForest => {
            one(7, 5, Shape::Blob { log: BIRCH_LOG, leaves: BIRCH_LEAVES, min: 7, extra: 3 })
        }
        Biome::DarkForest => one(7, 6, Shape::DarkOak),
        Biome::PaleGarden => one(11, 7, Shape::Pale),
        Biome::CherryGrove => {
            one(9, 8, Shape::Blob { log: CHERRY_LOG, leaves: CHERRY_LEAVES, min: 5, extra: 2 })
        }
        Biome::Savanna | Biome::SavannaPlateau | Biome::WindsweptSavanna => one(15, 9, Shape::Acacia),
        Biome::Jungle => one(10, 10, Shape::Jungle),
        Biome::SparseJungle => one(16, 11, Shape::Jungle),
        Biome::BambooJungle => [
            Some(Feature { spacing: 5, salt: 12, shape: Shape::Bamboo }),
            Some(Feature { spacing: 18, salt: 13, shape: Shape::Jungle }),
        ],
        Biome::Taiga | Biome::SnowyTaiga | Biome::Grove | Biome::SnowySlopes => {
            one(9, 14, Shape::Cone { log: SPRUCE_LOG, leaves: SPRUCE_LEAVES, min: 6, extra: 3 })
        }
        Biome::OldGrowthSpruceTaiga | Biome::OldGrowthPineTaiga => {
            one(8, 15, Shape::Cone { log: SPRUCE_LOG, leaves: SPRUCE_LEAVES, min: 10, extra: 6 })
        }
        Biome::Swamp => {
            one(13, 16, Shape::Blob { log: OAK_LOG, leaves: OAK_LEAVES, min: 5, extra: 2 })
        }
        Biome::MangroveSwamp => one(8, 17, Shape::Mangrove),
        Biome::WoodedBadlands => {
            one(12, 18, Shape::Blob { log: OAK_LOG, leaves: OAK_LEAVES, min: 4, extra: 2 })
        }
        Biome::Desert => one(9, 19, Shape::Cactus),
        Biome::IceSpikes => one(8, 20, Shape::IceSpike),
        Biome::MushroomFields => [
            Some(Feature { spacing: 9, salt: 21, shape: Shape::Mushroom { cap: RED_MUSHROOM_BLOCK } }),
            Some(Feature { spacing: 11, salt: 22, shape: Shape::Mushroom { cap: BROWN_MUSHROOM_BLOCK } }),
        ],
        _ => [None, None],
    }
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

fn stamp(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    column: Column,
    shape: Shape,
    roll: u64,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    let floor = column.height;
    match shape {
        Shape::Blob { log, leaves, min, extra } => {
            let height = min + (roll % (extra as u64 + 1)) as i32;
            trunk(chunk_x, chunk_z, x, z, floor, height, log, blocks, sky);
            blob(chunk_x, chunk_z, x, z, floor + height, 2, leaves, blocks, sky);
        }
        Shape::Cone { log, leaves, min, extra } => {
            let height = min + (roll % (extra as u64 + 1)) as i32;
            trunk(chunk_x, chunk_z, x, z, floor, height, log, blocks, sky);
            cone(chunk_x, chunk_z, x, z, floor, height, leaves, blocks, sky);
        }
        Shape::Acacia => acacia(chunk_x, chunk_z, x, z, floor, roll, blocks, sky),
        Shape::Jungle => {
            let height = 9 + (roll % 5) as i32;
            trunk(chunk_x, chunk_z, x, z, floor, height, JUNGLE_LOG, blocks, sky);
            canopy(chunk_x, chunk_z, x, z, floor + height, 3, 3, JUNGLE_LEAVES, blocks, sky);
        }
        Shape::DarkOak => dark_oak(chunk_x, chunk_z, x, z, floor, blocks, sky),
        Shape::Mangrove => mangrove(chunk_x, chunk_z, x, z, floor, roll, blocks, sky),
        Shape::Pale => {
            let height = 5 + (roll % 3) as i32;
            trunk(chunk_x, chunk_z, x, z, floor, height, PALE_OAK_LOG, blocks, sky);
            blob(chunk_x, chunk_z, x, z, floor + height, 2, PALE_OAK_LEAVES, blocks, sky);
        }
        Shape::Mushroom { cap } => mushroom(chunk_x, chunk_z, x, z, floor, cap, roll, blocks, sky),
        Shape::Cactus => cactus(chunk_x, chunk_z, x, z, column, roll, blocks, sky),
        Shape::Bamboo => {
            let height = 6 + (roll % 8) as i32;
            trunk(chunk_x, chunk_z, x, z, floor, height, BAMBOO, blocks, sky);
        }
        Shape::IceSpike => ice_spike(chunk_x, chunk_z, x, z, floor, roll, blocks, sky),
    }
}

fn trunk(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    floor: i32,
    height: i32,
    state: i32,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    for dy in 1..=height {
        put(chunk_x, chunk_z, x, floor + dy, z, state, true, blocks, sky);
    }
}

fn blob(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    top: i32,
    radius: i32,
    leaves: i32,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    for dy in -2..=1 {
        let reach = if dy >= 1 { 1 } else { radius };
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                if dx == 0 && dz == 0 && dy <= 0 {
                    continue;
                }
                if dx.abs() + dz.abs() > reach + 1 {
                    continue;
                }
                put(chunk_x, chunk_z, x + dx, top + dy, z + dz, leaves, false, blocks, sky);
            }
        }
    }
}

fn cone(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    floor: i32,
    height: i32,
    leaves: i32,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    let mut radius: i32 = 0;
    for dy in (1..=height).rev() {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx == 0 && dz == 0 {
                    continue;
                }
                if dx.abs() + dz.abs() > radius + 1 {
                    continue;
                }
                put(chunk_x, chunk_z, x + dx, floor + dy, z + dz, leaves, false, blocks, sky);
            }
        }
        if dy % 2 == 0 {
            radius = (radius + 1).min(3);
        }
    }
    put(chunk_x, chunk_z, x, floor + height + 1, z, leaves, false, blocks, sky);
}

fn canopy(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    top: i32,
    radius: i32,
    depth: i32,
    leaves: i32,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    for dy in 0..depth {
        let reach = if dy == 0 { radius - 1 } else { radius };
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                if dx == 0 && dz == 0 && dy > 0 {
                    continue;
                }
                if dx * dx + dz * dz > reach * reach + 1 {
                    continue;
                }
                put(chunk_x, chunk_z, x + dx, top - dy, z + dz, leaves, false, blocks, sky);
            }
        }
    }
}

fn acacia(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    floor: i32,
    roll: u64,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    let dx: i32 = if roll & 1 == 0 { 2 } else { -2 };
    let dz: i32 = if roll & 2 == 0 { 1 } else { -1 };
    trunk(chunk_x, chunk_z, x, z, floor, 4, ACACIA_LOG, blocks, sky);
    put(chunk_x, chunk_z, x + dx.signum(), floor + 4, z, ACACIA_LOG, true, blocks, sky);
    put(chunk_x, chunk_z, x + dx, floor + 5, z + dz.signum(), ACACIA_LOG, true, blocks, sky);
    canopy(chunk_x, chunk_z, x + dx, z + dz, floor + 6, 3, 2, ACACIA_LEAVES, blocks, sky);
}

fn dark_oak(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    floor: i32,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    for dx in 0..2 {
        for dz in 0..2 {
            trunk(chunk_x, chunk_z, x + dx, z + dz, floor, 6, DARK_OAK_LOG, blocks, sky);
        }
    }
    canopy(chunk_x, chunk_z, x, z, floor + 7, 3, 4, DARK_OAK_LEAVES, blocks, sky);
    canopy(chunk_x, chunk_z, x + 1, z + 1, floor + 7, 3, 3, DARK_OAK_LEAVES, blocks, sky);
}

fn mangrove(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    floor: i32,
    roll: u64,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    let height = 4 + (roll % 3) as i32;
    trunk(chunk_x, chunk_z, x, z, floor, height, MANGROVE_LOG, blocks, sky);
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        put(chunk_x, chunk_z, x + dx, floor + 1, z + dz, MANGROVE_LOG, true, blocks, sky);
    }
    blob(chunk_x, chunk_z, x, z, floor + height, 2, MANGROVE_LEAVES, blocks, sky);
}

fn mushroom(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    floor: i32,
    cap: i32,
    roll: u64,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    let height = 4 + (roll % 3) as i32;
    trunk(chunk_x, chunk_z, x, z, floor, height, MUSHROOM_STEM, blocks, sky);
    for dx in -2i32..=2 {
        for dz in -2i32..=2 {
            if dx.abs() == 2 && dz.abs() == 2 {
                continue;
            }
            put(chunk_x, chunk_z, x + dx, floor + height, z + dz, cap, true, blocks, sky);
            if dx.abs() <= 1 && dz.abs() <= 1 {
                put(chunk_x, chunk_z, x + dx, floor + height + 1, z + dz, cap, true, blocks, sky);
            }
        }
    }
}

fn cactus(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    column: Column,
    roll: u64,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    if column.biome != Biome::Desert {
        return;
    }
    let height = 1 + (roll % 3) as i32;
    trunk(chunk_x, chunk_z, x, z, column.height, height, CACTUS, blocks, sky);
    if roll % 2 == 0 {
        put(
            chunk_x,
            chunk_z,
            x,
            column.height + height + 1,
            z,
            CACTUS_FLOWER,
            false,
            blocks,
            sky,
        );
    }
}

fn ice_spike(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    z: i32,
    floor: i32,
    roll: u64,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    let height = 8 + (roll % 10) as i32;
    for dy in 1..=height {
        let state = if dy > height - 3 { PACKED_ICE } else { BLUE_ICE };
        put(chunk_x, chunk_z, x, floor + dy, z, state, true, blocks, sky);
        if dy < height / 2 {
            put(chunk_x, chunk_z, x + 1, floor + dy, z, PACKED_ICE, true, blocks, sky);
            put(chunk_x, chunk_z, x, floor + dy, z + 1, PACKED_ICE, true, blocks, sky);
        }
    }
}

/// `solid` sustituye agua (raíces, tronco). Las hojas solo ocupan aire y no tapan un tronco.
fn put(
    chunk_x: i32,
    chunk_z: i32,
    x: i32,
    y: i32,
    z: i32,
    state: i32,
    solid: bool,
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    if !(MIN_Y..MIN_Y + WORLD_HEIGHT as i32).contains(&y) {
        return;
    }
    let lx = x - chunk_x * 16;
    let lz = z - chunk_z * 16;
    if !(0..16).contains(&lx) || !(0..16).contains(&lz) {
        return;
    }
    let local = (lz * 16 + lx) as u8;
    let key = (local, y);
    if blocks.contains_key(&key) && !solid {
        return;
    }
    let ground = block_in_column(terrain::column(x, z), y);
    let free = ground == BLOCK_STATE_AIR || (solid && fluid::is_water(ground));
    if !free {
        return;
    }
    if !solid && blocks.contains_key(&key) {
        return;
    }
    blocks.insert(key, state);
    let cell = local as usize;
    if y > sky[cell] {
        sky[cell] = y;
    }
}

fn grow_cover(
    chunk_x: i32,
    chunk_z: i32,
    columns: &[Column; 256],
    blocks: &mut HashMap<(u8, i32), i32>,
    sky: &mut [i32; 256],
) {
    for index in 0..256 {
        let x = chunk_x * 16 + (index % 16) as i32;
        let z = chunk_z * 16 + (index / 16) as i32;
        let column = columns[index];
        let y = column.height + 1;
        if blocks.contains_key(&(index as u8, y)) {
            continue;
        }
        if block_in_column(column, y) != BLOCK_STATE_AIR {
            continue;
        }
        if column.biome.snowy() {
            plant(index, y, SNOW_LAYER, blocks, sky);
            continue;
        }
        let roll = terrain::mix(x, z, 80);
        if let Some(state) = cover_plant(column.biome, roll) {
            if is_double(state) {
                if block_in_column(column, y + 1) == BLOCK_STATE_AIR
                    && !blocks.contains_key(&(index as u8, y + 1))
                {
                    plant(index, y, state, blocks, sky);
                    plant(index, y + 1, state - 1, blocks, sky);
                }
            } else {
                plant(index, y, state, blocks, sky);
            }
        }
        if roll % 11 == 0 && cane_spot(x, z, column) {
            let height = 2 + (roll % 2) as i32;
            for dy in 0..height {
                let cell_y = y + dy;
                // Una hoja o un tronco ya puestos no se sustituyen. El pasto sí:
                // la caña crece en la misma celda.
                if blocks
                    .get(&(index as u8, cell_y))
                    .is_some_and(|state| !is_plant(*state))
                {
                    break;
                }
                if block_in_column(column, cell_y) == BLOCK_STATE_AIR {
                    plant(index, cell_y, SUGAR_CANE, blocks, sky);
                }
            }
        }
    }
}

fn plant(index: usize, y: i32, state: i32, blocks: &mut HashMap<(u8, i32), i32>, sky: &mut [i32; 256]) {
    blocks.insert((index as u8, y), state);
    if y > sky[index] {
        sky[index] = y;
    }
}

fn cover_plant(biome: Biome, roll: u64) -> Option<i32> {
    let pick = roll % 100;
    match biome {
        Biome::Plains | Biome::WindsweptForest => match pick {
            0..=32 => Some(SHORT_GRASS),
            33..=36 => Some(TALL_GRASS),
            37..=40 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            41 => Some(PUMPKIN),
            _ => None,
        },
        Biome::SunflowerPlains => match pick {
            0..=28 => Some(SHORT_GRASS),
            29..=40 => Some(SUNFLOWER),
            41..=46 => Some(DANDELION),
            _ => None,
        },
        Biome::Forest | Biome::BirchForest | Biome::OldGrowthBirchForest => match pick {
            0..=40 => Some(SHORT_GRASS),
            41..=44 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            45..=48 => Some(LEAF_LITTER),
            49 => Some(AZALEA),
            _ => None,
        },
        Biome::FlowerForest => match pick {
            0..=18 => Some(SHORT_GRASS),
            19..=55 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            56..=60 => Some(LILAC),
            61..=64 => Some(ROSE_BUSH),
            65..=67 => Some(PEONY),
            _ => None,
        },
        Biome::DarkForest => match pick {
            0..=24 => Some(SHORT_GRASS),
            25..=32 => Some(BROWN_MUSHROOM),
            33..=38 => Some(RED_MUSHROOM),
            39..=42 => Some(LEAF_LITTER),
            _ => None,
        },
        Biome::PaleGarden => match pick {
            0..=20 => Some(SHORT_GRASS),
            21..=30 => Some(MOSS_CARPET),
            31..=34 => Some(AZALEA),
            _ => None,
        },
        Biome::CherryGrove | Biome::Meadow => match pick {
            0..=24 => Some(SHORT_GRASS),
            25..=45 => Some(PINK_PETALS),
            46..=55 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            56..=60 => Some(WILDFLOWERS),
            _ => None,
        },
        Biome::Desert => match pick {
            0..=8 => Some(DEAD_BUSH),
            _ => None,
        },
        Biome::Savanna | Biome::SavannaPlateau | Biome::WindsweptSavanna => match pick {
            0..=22 => Some(SHORT_GRASS),
            23..=26 => Some(DEAD_BUSH),
            _ => None,
        },
        Biome::Jungle | Biome::SparseJungle | Biome::BambooJungle => match pick {
            0..=36 => Some(SHORT_GRASS),
            37..=42 => Some(FERN),
            43..=46 => Some(MELON),
            47..=50 => Some(MOSS_CARPET),
            51 => Some(PUMPKIN),
            _ => None,
        },
        Biome::Taiga | Biome::OldGrowthSpruceTaiga | Biome::OldGrowthPineTaiga | Biome::Grove => {
            match pick {
                0..=34 => Some(FERN),
                35..=40 => Some(LARGE_FERN),
                41..=44 => Some(BROWN_MUSHROOM),
                45..=47 => Some(RED_MUSHROOM),
                _ => None,
            }
        }
        Biome::Swamp => match pick {
            0..=20 => Some(SHORT_GRASS),
            21..=30 => Some(BLUE_ORCHID),
            31..=33 => Some(FIREFLY_BUSH),
            34..=36 => Some(BROWN_MUSHROOM),
            _ => None,
        },
        Biome::MangroveSwamp => match pick {
            0..=16 => Some(MOSS_CARPET),
            17..=20 => Some(FLOWERING_AZALEA),
            _ => None,
        },
        Biome::MushroomFields => match pick {
            0..=12 => Some(RED_MUSHROOM),
            13..=24 => Some(BROWN_MUSHROOM),
            _ => None,
        },
        Biome::WoodedBadlands | Biome::Badlands | Biome::ErodedBadlands => match pick {
            0..=6 => Some(DEAD_BUSH),
            _ => None,
        },
        _ => None,
    }
}

fn cane_spot(x: i32, z: i32, column: Column) -> bool {
    if column.height < SEA_LEVEL - 2 || column.biome.submerged() {
        return false;
    }
    [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().any(|(dx, dz)| {
        let beside = terrain::column(x + dx, z + dz);
        beside.biome.submerged() && beside.height < SEA_LEVEL
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grass_and_leaves_do_not_block_and_a_trunk_does() {
        assert!(passes_through(SHORT_GRASS));
        assert!(passes_through(OAK_LEAVES));
        assert!(passes_through(SNOW_LAYER));
        assert!(!passes_through(OAK_LOG));
        assert!(!passes_through(CACTUS));
        assert_eq!(opacity(SHORT_GRASS), 0);
        assert_eq!(opacity(OAK_LEAVES), 1);
        assert_eq!(opacity(OAK_LOG), 15);
    }
}
