//! Más características de vanilla: enredaderas (`vines`), setas gigantes, liquen
//! (`multiface_growth`), la piedra luminosa del Nether (`random_neighbor_spread`) y los
//! pilares de un bloque (`single_block_pillar`, el basalto).

use std::sync::Arc;

use super::model::{BlockPredicate, BlockSet, Ctx, PlacedFeature, StateProvider};
use super::random::BitRandom;

type Pos = (i32, i32, i32);

/// `Direction.values()`: abajo, arriba, norte, sur, oeste, este.
const DIRECTIONS: [(i32, i32, i32, &str); 6] = [
    (0, -1, 0, "down"),
    (0, 1, 0, "up"),
    (0, 0, -1, "north"),
    (0, 0, 1, "south"),
    (-1, 0, 0, "west"),
    (1, 0, 0, "east"),
];

/// `VinesFeature`: una enredadera pegada a la primera cara sólida (menos el suelo).
pub fn place_vines(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
    if !ctx.is_air(ctx.get(origin.0, origin.1, origin.2)) {
        return false;
    }
    let Some(vine) = ctx.blocks.default_state("minecraft:vine") else {
        return false;
    };
    for (dx, dy, dz, face) in DIRECTIONS.iter().skip(1) {
        let neighbor = ctx.get(origin.0 + dx, origin.1 + dy, origin.2 + dz);
        // `VineBlock.isAcceptableNeighbour`: una cara completa (aproximado con sólido).
        if ctx.is_solid(neighbor) && !ctx.blocks.in_tag(neighbor, "minecraft:leaves") {
            if let Some(state) = ctx.blocks.with_property(vine, face, "true") {
                ctx.set(origin.0, origin.1, origin.2, state);
                return true;
            }
        }
    }
    false
}

/// `RandomNeighborSpreadFeature`: un bloque y, alrededor, más del mismo donde toque
/// exactamente a un vecino aceptado (los racimos de piedra luminosa).
#[allow(clippy::too_many_arguments)]
pub fn place_neighbor_spread(
    ctx: &mut Ctx<'_, '_>,
    block: &StateProvider,
    accepted: &BlockSet,
    can_replace: &BlockPredicate,
    attempts: &super::model::IntProvider,
    xz_offset: &super::model::IntProvider,
    y_offset: &super::model::IntProvider,
    origin: Pos,
) -> bool {
    if let Some(state) = block.state(ctx, origin.0, origin.1, origin.2) {
        ctx.set(origin.0, origin.1, origin.2, state);
    }
    let attempts = attempts.sample(ctx.random);
    for _ in 0..attempts {
        let x = origin.0 + xz_offset.sample(ctx.random);
        let y = origin.1 + y_offset.sample(ctx.random);
        let z = origin.2 + xz_offset.sample(ctx.random);
        if !can_replace.test(ctx, x, y, z) {
            continue;
        }
        let mut neighbours = 0;
        for (dx, dy, dz, _) in DIRECTIONS {
            if accepted.contains(ctx.get(x + dx, y + dy, z + dz), ctx.blocks) {
                neighbours += 1;
            }
            if neighbours > 1 {
                break;
            }
        }
        if neighbours == 1 {
            if let Some(state) = block.state(ctx, x, y, z) {
                ctx.set(x, y, z, state);
            }
        }
    }
    true
}

/// `SingleBlockPillarFeature`: una columna mientras se pueda reemplazar y la tirada
/// lo permita, y su remate.
pub fn place_pillar(
    ctx: &mut Ctx<'_, '_>,
    block: &StateProvider,
    can_replace: &BlockPredicate,
    chance: f32,
    direction: Pos,
    cap: Option<&Arc<PlacedFeature>>,
    origin: Pos,
) -> bool {
    let mut pos = origin;
    while can_replace.test(ctx, pos.0, pos.1, pos.2)
        && ctx.random.next_float() < chance
        && !ctx.region.outside_build_height(pos.1)
    {
        if let Some(state) = block.state(ctx, pos.0, pos.1, pos.2) {
            ctx.set(pos.0, pos.1, pos.2, state);
        }
        pos = (
            pos.0 + direction.0,
            pos.1 + direction.1,
            pos.2 + direction.2,
        );
    }
    pos = (
        pos.0 - direction.0,
        pos.1 - direction.1,
        pos.2 - direction.2,
    );
    if let Some(cap) = cap {
        super::features::place_placed(ctx, cap, pos, false);
    }
    true
}

/// `AbstractHugeMushroomFeature` y sus dos sombreros.
pub fn place_huge_mushroom(
    ctx: &mut Ctx<'_, '_>,
    red: bool,
    cap: &StateProvider,
    stem: &StateProvider,
    radius: i32,
    can_place_on: &BlockPredicate,
    origin: Pos,
) -> bool {
    let mut height = ctx.random.next_int_bounded(3) + 4;
    if ctx.random.next_int_bounded(12) == 0 {
        height *= 2;
    }
    if origin.1 < ctx.region.min_y() + 1 || origin.1 + height + 1 > ctx.region.top_y() - 1 {
        return false;
    }
    if !can_place_on.test(ctx, origin.0, origin.1 - 1, origin.2) {
        return false;
    }
    // `isValidPosition` pide el radio con altura -1: solo la columna del tallo.
    for dy in 0..=height {
        let r = if red || dy <= 3 { 0 } else { radius };
        for dx in -r..=r {
            for dz in -r..=r {
                let state = ctx.get(origin.0 + dx, origin.1 + dy, origin.2 + dz);
                if !ctx.is_air(state) && !ctx.blocks.in_tag(state, "minecraft:leaves") {
                    return false;
                }
            }
        }
    }
    let place = |ctx: &mut Ctx<'_, '_>, pos: Pos, state: i32| {
        let current = ctx.get(pos.0, pos.1, pos.2);
        if ctx.is_air(current)
            || ctx
                .blocks
                .in_tag(current, "minecraft:replaceable_by_mushrooms")
        {
            ctx.set(pos.0, pos.1, pos.2, state);
        }
    };
    let flag = |value: bool| if value { "true" } else { "false" };
    let with = |ctx: &Ctx<'_, '_>, state: i32, props: &[(&str, bool)]| {
        props.iter().fold(state, |state, (key, value)| {
            ctx.blocks
                .with_property(state, key, flag(*value))
                .unwrap_or(state)
        })
    };
    if red {
        for dy in height - 3..=height {
            let r = if dy < height { radius } else { radius - 1 };
            let center = radius - 2;
            for dx in -r..=r {
                for dz in -r..=r {
                    let x_edge = dx == -r || dx == r;
                    let z_edge = dz == -r || dz == r;
                    if dy >= height || x_edge != z_edge {
                        let Some(state) = cap.state(ctx, origin.0, origin.1, origin.2) else {
                            continue;
                        };
                        let state = with(
                            ctx,
                            state,
                            &[
                                ("up", dy >= height - 1),
                                ("west", dx < -center),
                                ("east", dx > center),
                                ("north", dz < -center),
                                ("south", dz > center),
                            ],
                        );
                        place(ctx, (origin.0 + dx, origin.1 + dy, origin.2 + dz), state);
                    }
                }
            }
        }
    } else {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let (min_x, max_x, min_z, max_z) =
                    (dx == -radius, dx == radius, dz == -radius, dz == radius);
                let x_edge = min_x || max_x;
                let z_edge = min_z || max_z;
                if x_edge && z_edge {
                    continue;
                }
                let Some(state) = cap.state(ctx, origin.0, origin.1, origin.2) else {
                    continue;
                };
                let state = with(
                    ctx,
                    state,
                    &[
                        ("west", min_x || z_edge && dx == 1 - radius),
                        ("east", max_x || z_edge && dx == radius - 1),
                        ("north", min_z || x_edge && dz == 1 - radius),
                        ("south", max_z || x_edge && dz == radius - 1),
                    ],
                );
                place(
                    ctx,
                    (origin.0 + dx, origin.1 + height, origin.2 + dz),
                    state,
                );
            }
        }
    }
    for dy in 0..height {
        if let Some(state) = stem.state(ctx, origin.0, origin.1, origin.2) {
            place(ctx, (origin.0, origin.1 + dy, origin.2), state);
        }
    }
    true
}

/// La configuración de `multiface_growth` (liquen luminoso y parecidos).
#[derive(Debug)]
pub struct MultifaceConfig {
    pub block: i32,
    pub search_range: i32,
    pub floor: bool,
    pub ceiling: bool,
    pub wall: bool,
    pub spreading_chance: f32,
    pub can_be_placed_on: BlockSet,
}

/// `Util.shuffle`.
fn shuffle<T>(items: &mut [T], random: &mut impl BitRandom) {
    let mut i = items.len();
    while i > 1 {
        let swap = random.next_int_bounded(i as i32) as usize;
        items.swap(i - 1, swap);
        i -= 1;
    }
}

impl MultifaceConfig {
    fn directions(&self) -> Vec<(i32, i32, i32, &'static str)> {
        let mut out = Vec::new();
        if self.ceiling {
            out.push(DIRECTIONS[1]);
        }
        if self.floor {
            out.push(DIRECTIONS[0]);
        }
        if self.wall {
            out.extend([DIRECTIONS[2], DIRECTIONS[5], DIRECTIONS[3], DIRECTIONS[4]]);
        }
        out
    }
}

fn air_or_water(ctx: &Ctx<'_, '_>, state: i32) -> bool {
    ctx.is_air(state) || ctx.is_water_source(state) && ctx.blocks.is(state, "minecraft:water")
}

/// `MultifaceGrowthFeature.place` (sin la expansión posterior, que es un tick).
pub fn place_multiface(ctx: &mut Ctx<'_, '_>, config: &MultifaceConfig, origin: Pos) -> bool {
    if !air_or_water(ctx, ctx.get(origin.0, origin.1, origin.2)) {
        return false;
    }
    let mut directions = config.directions();
    shuffle(&mut directions, ctx.random);
    if grow(ctx, config, origin, &directions) {
        return true;
    }
    for search in directions.clone() {
        let opposite = (-search.0, -search.1, -search.2);
        let mut placement: Vec<_> = config
            .directions()
            .into_iter()
            .filter(|d| (d.0, d.1, d.2) != opposite)
            .collect();
        shuffle(&mut placement, ctx.random);
        for _ in 0..config.search_range {
            // Vanilla vuelve a poner siempre el origen más un paso (`setWithOffset(origin)`).
            let pos = (
                origin.0 + search.0,
                origin.1 + search.1,
                origin.2 + search.2,
            );
            let state = ctx.get(pos.0, pos.1, pos.2);
            if !air_or_water(ctx, state) && !ctx.blocks.is(state, ctx.blocks.name(config.block)) {
                break;
            }
            if grow(ctx, config, pos, &placement) {
                return true;
            }
        }
    }
    false
}
include!("features_extra/grow_to_place_fallen_tree.rs");
