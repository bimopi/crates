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

fn grow(
    ctx: &mut Ctx<'_, '_>,
    config: &MultifaceConfig,
    pos: Pos,
    directions: &[(i32, i32, i32, &str)],
) -> bool {
    for (dx, dy, dz, face) in directions {
        let neighbor = ctx.get(pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if !config.can_be_placed_on.contains(neighbor, ctx.blocks) {
            continue;
        }
        let current = ctx.get(pos.0, pos.1, pos.2);
        let base = if ctx.blocks.is(current, ctx.blocks.name(config.block)) {
            current
        } else {
            config.block
        };
        let Some(mut state) = ctx.blocks.with_property(base, face, "true") else {
            return false;
        };
        let water = if ctx.blocks.is(current, "minecraft:water") {
            "true"
        } else {
            "false"
        };
        state = ctx
            .blocks
            .with_property(state, "waterlogged", water)
            .unwrap_or(state);
        ctx.set(pos.0, pos.1, pos.2, state);
        // La expansión (`spreadFromFaceTowardRandomDirection`) solo gasta su tirada.
        let _ = ctx.random.next_float() < config.spreading_chance;
        return true;
    }
    false
}

/// La configuración de un hongo gigante del Nether (`HugeFungusFeature`).
#[derive(Debug)]
pub struct FungusConfig {
    pub valid_base: usize,
    pub stem: i32,
    pub hat: i32,
    pub decor: i32,
    pub replaceable: BlockPredicate,
    pub planted: bool,
}

/// `HugeFungusFeature.place`: tallo (de 3×3 si es enorme), sombrero con luces y, si el
/// sombrero es de verruga, enredaderas lloronas colgando.
pub fn place_huge_fungus(ctx: &mut Ctx<'_, '_>, config: &FungusConfig, origin: Pos) -> bool {
    let below = ctx.get(origin.0, origin.1 - 1, origin.2);
    if ctx.blocks.block_of(below) != Some(config.valid_base) {
        return false;
    }
    let mut height = ctx.random.mth_next_int(4, 13);
    if ctx.random.next_int_bounded(12) == 0 {
        height *= 2;
    }
    if !config.planted && origin.1 + height + 1 >= ctx.region.height() {
        return false;
    }
    let huge = !config.planted && ctx.random.next_float() < 0.06;
    ctx.set(origin.0, origin.1, origin.2, 0);
    let replaceable = |ctx: &Ctx<'_, '_>, pos: Pos, plants: bool| {
        ctx.is_replaceable(ctx.get(pos.0, pos.1, pos.2))
            || plants && config.replaceable.test(ctx, pos.0, pos.1, pos.2)
    };
    let stem_radius = i32::from(huge);
    for dx in -stem_radius..=stem_radius {
        for dz in -stem_radius..=stem_radius {
            let corner = huge && dx.abs() == stem_radius && dz.abs() == stem_radius;
            for dy in 0..height {
                let pos = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                if replaceable(ctx, pos, true) && (!corner || ctx.random.next_float() < 0.1) {
                    ctx.set(pos.0, pos.1, pos.2, config.stem);
                }
            }
        }
    }
    let vines = ctx.blocks.is(config.hat, "minecraft:nether_wart_block");
    let hat_height = (ctx.random.next_int_bounded(1 + height / 3) + 5).min(height);
    let start = height - hat_height;
    for dy in start..=height {
        let mut radius = if dy < height - ctx.random.next_int_bounded(3) {
            2
        } else {
            1
        };
        if hat_height > 8 && dy < start + 4 {
            radius = 3;
        }
        if huge {
            radius += 1;
        }
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let edge_x = dx == -radius || dx == radius;
                let edge_z = dz == -radius || dz == radius;
                let inside = !edge_x && !edge_z && dy != height;
                let corner = edge_x && edge_z;
                let pos = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                if !replaceable(ctx, pos, false) {
                    continue;
                }
                if dy < start + 3 {
                    if !inside {
                        let below = ctx.get(pos.0, pos.1 - 1, pos.2);
                        if ctx.blocks.block_of(below) == ctx.blocks.block_of(config.hat) {
                            ctx.set(pos.0, pos.1, pos.2, config.hat);
                        } else if f64::from(ctx.random.next_float()) < 0.15 {
                            ctx.set(pos.0, pos.1, pos.2, config.hat);
                            if vines && ctx.random.next_int_bounded(11) == 0 {
                                weeping_vines(ctx, pos);
                            }
                        }
                    }
                } else {
                    let (decor, hat, vine) = if inside {
                        (0.1, 0.2, if vines { 0.1 } else { 0.0 })
                    } else if corner {
                        (0.01, 0.7, if vines { 0.083 } else { 0.0 })
                    } else {
                        (5.0E-4, 0.98, if vines { 0.07 } else { 0.0 })
                    };
                    if ctx.random.next_float() < decor {
                        ctx.set(pos.0, pos.1, pos.2, config.decor);
                    } else if ctx.random.next_float() < hat {
                        ctx.set(pos.0, pos.1, pos.2, config.hat);
                        if ctx.random.next_float() < vine {
                            weeping_vines(ctx, pos);
                        }
                    }
                }
            }
        }
    }
    true
}

/// `tryPlaceWeepingVines`: una columna de enredadera llorona bajo el sombrero.
fn weeping_vines(ctx: &mut Ctx<'_, '_>, hat: Pos) {
    let mut pos = (hat.0, hat.1 - 1, hat.2);
    if !ctx.is_air(ctx.get(pos.0, pos.1, pos.2)) {
        return;
    }
    let mut goal = ctx.random.mth_next_int(1, 5);
    if ctx.random.next_int_bounded(7) == 0 {
        goal *= 2;
    }
    let head = ctx
        .blocks
        .default_state("minecraft:weeping_vines")
        .unwrap_or(0);
    let plant = ctx
        .blocks
        .default_state("minecraft:weeping_vines_plant")
        .unwrap_or(0);
    for height in 0..=goal {
        if !ctx.is_air(ctx.get(pos.0, pos.1, pos.2)) {
            break;
        }
        if height == goal || !ctx.is_air(ctx.get(pos.0, pos.1 - 1, pos.2)) {
            let age = ctx.random.mth_next_int(23, 25).to_string();
            let state = ctx.blocks.with_property(head, "age", &age).unwrap_or(head);
            ctx.set(pos.0, pos.1, pos.2, state);
            break;
        }
        ctx.set(pos.0, pos.1, pos.2, plant);
        pos.1 -= 1;
    }
}

/// Un pilar de obsidiana del End (`EndSpikeFeature.EndSpike`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndSpike {
    pub x: i32,
    pub z: i32,
    pub radius: i32,
    pub height: i32,
    pub guarded: bool,
}

/// `getSpikesForLevel` + `SpikeCacheLoader`: los diez pilares en círculo de radio 42, con
/// tamaños barajados con la semilla del mundo.
pub fn end_spikes(world_seed: i64) -> Vec<EndSpike> {
    let key = super::random::LegacyRandom::new(world_seed).next_long() & 65_535;
    let mut random = super::random::LegacyRandom::new(key);
    let mut sizes: Vec<i32> = (0..10).collect();
    shuffle(&mut sizes, &mut random);
    (0..10)
        .map(|i| {
            let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 10.0 * f64::from(i));
            let size = sizes[i as usize];
            EndSpike {
                x: (42.0 * angle.cos()).floor() as i32,
                z: (42.0 * angle.sin()).floor() as i32,
                radius: 2 + size / 3,
                height: 76 + size * 3,
                guarded: size == 1 || size == 2,
            }
        })
        .collect()
}

/// `EndSpikeFeature.place`: los pilares cuyo centro cae en este chunk, con su jaula de
/// barrotes si está protegido y la roca madre con fuego donde iría el cristal.
pub fn place_end_spikes(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
    let obsidian = ctx.blocks.default_state("minecraft:obsidian").unwrap_or(0);
    let bars = ctx.blocks.default_state("minecraft:iron_bars").unwrap_or(0);
    let bedrock = ctx.blocks.default_state("minecraft:bedrock").unwrap_or(0);
    let fire = ctx.blocks.default_state("minecraft:fire").unwrap_or(0);
    let chunk = (origin.0.div_euclid(16), origin.2.div_euclid(16));
    for spike in end_spikes(ctx.seed) {
        if (spike.x.div_euclid(16), spike.z.div_euclid(16)) != chunk {
            continue;
        }
        let r = spike.radius;
        for z in spike.z - r..=spike.z + r {
            for y in ctx.region.min_y()..=spike.height + 10 {
                for x in spike.x - r..=spike.x + r {
                    let (dx, dz) = (i64::from(x - spike.x), i64::from(z - spike.z));
                    if dx * dx + dz * dz <= i64::from(r * r + 1) && y < spike.height {
                        ctx.set(x, y, z, obsidian);
                    } else if y > 65 {
                        ctx.set(x, y, z, 0);
                    }
                }
            }
        }
        if spike.guarded {
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    for dy in 0..=3 {
                        let top = dy == 3;
                        if dx.abs() == 2 || dz.abs() == 2 || top {
                            let x_edge = dx == -2 || dx == 2 || top;
                            let z_edge = dz == -2 || dz == 2 || top;
                            let flag = |value: bool| if value { "true" } else { "false" };
                            let mut state = bars;
                            for (key, value) in [
                                ("north", x_edge && dz != -2),
                                ("south", x_edge && dz != 2),
                                ("west", z_edge && dx != -2),
                                ("east", z_edge && dx != 2),
                            ] {
                                state = ctx
                                    .blocks
                                    .with_property(state, key, flag(value))
                                    .unwrap_or(state);
                            }
                            ctx.set(spike.x + dx, spike.height + dy, spike.z + dz, state);
                        }
                    }
                }
            }
        }
        // El cristal del End es una entidad: se gasta su giro y se ponen sus bloques.
        let _ = ctx.random.next_float();
        ctx.set(spike.x, spike.height, spike.z, bedrock);
        ctx.set(spike.x, spike.height + 1, spike.z, fire);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_diez_pilares_del_end_rodean_el_origen() {
        let spikes = end_spikes(12_345);
        assert_eq!(spikes.len(), 10);
        let mut heights: Vec<i32> = spikes.iter().map(|spike| spike.height).collect();
        heights.sort_unstable();
        assert_eq!(
            heights,
            (0..10).map(|size| 76 + size * 3).collect::<Vec<_>>()
        );
        for spike in &spikes {
            let distance = f64::from(spike.x * spike.x + spike.z * spike.z).sqrt();
            assert!((40.0..=43.0).contains(&distance), "pilar fuera del círculo");
        }
        assert_eq!(spikes.iter().filter(|spike| spike.guarded).count(), 2);
        assert_eq!(
            spikes,
            end_spikes(12_345),
            "la misma semilla da los mismos pilares"
        );
    }

    #[test]
    fn barajar_conserva_los_elementos() {
        let mut items = [0, 1, 2, 3, 4];
        let mut random = super::super::random::LegacyRandom::new(1);
        shuffle(&mut items, &mut random);
        let mut sorted = items;
        sorted.sort_unstable();
        assert_eq!(sorted, [0, 1, 2, 3, 4]);
    }
}

/// Decoradores de un árbol caído: enredaderas en el tocón y bloques pegados al tronco
/// (las setas de encima).
#[derive(Debug)]
pub enum LogDecorator {
    TrunkVine,
    AttachedToLogs {
        probability: f32,
        directions: Vec<Pos>,
        provider: StateProvider,
    },
}

/// La configuración de `fallen_tree`.
#[derive(Debug)]
pub struct FallenTreeConfig {
    pub trunk: StateProvider,
    pub log_length: super::model::IntProvider,
    pub stump_decorators: Vec<LogDecorator>,
    pub log_decorators: Vec<LogDecorator>,
}

fn valid_tree_pos(ctx: &Ctx<'_, '_>, pos: Pos) -> bool {
    let state = ctx.get(pos.0, pos.1, pos.2);
    ctx.is_air(state) || ctx.blocks.in_tag(state, "minecraft:replaceable_by_trees")
}

fn over_solid_ground(ctx: &Ctx<'_, '_>, pos: Pos) -> bool {
    ctx.is_solid(ctx.get(pos.0, pos.1 - 1, pos.2))
}

fn decorate_logs(ctx: &mut Ctx<'_, '_>, logs: &[Pos], decorators: &[LogDecorator]) {
    let vine = ctx.blocks.default_state("minecraft:vine");
    for decorator in decorators {
        match decorator {
            LogDecorator::TrunkVine => {
                for log in logs {
                    for ((dx, dz), side) in [
                        ((-1, 0), "east"),
                        ((1, 0), "west"),
                        ((0, -1), "south"),
                        ((0, 1), "north"),
                    ] {
                        if ctx.random.next_int_bounded(3) > 0 {
                            let pos = (log.0 + dx, log.1, log.2 + dz);
                            if ctx.is_air(ctx.get(pos.0, pos.1, pos.2)) {
                                if let Some(state) = vine
                                    .and_then(|vine| ctx.blocks.with_property(vine, side, "true"))
                                {
                                    ctx.set(pos.0, pos.1, pos.2, state);
                                }
                            }
                        }
                    }
                }
            }
            LogDecorator::AttachedToLogs {
                probability,
                directions,
                provider,
            } => {
                let mut shuffled = logs.to_vec();
                shuffle(&mut shuffled, ctx.random);
                for log in shuffled {
                    if directions.is_empty() {
                        break;
                    }
                    let direction =
                        directions[ctx.random.next_int_bounded(directions.len() as i32) as usize];
                    let pos = (
                        log.0 + direction.0,
                        log.1 + direction.1,
                        log.2 + direction.2,
                    );
                    if ctx.random.next_float() <= *probability
                        && ctx.is_air(ctx.get(pos.0, pos.1, pos.2))
                    {
                        if let Some(state) = provider.state(ctx, pos.0, pos.1, pos.2) {
                            ctx.set(pos.0, pos.1, pos.2, state);
                        }
                    }
                }
            }
        }
    }
}

/// `FallenTreeFeature.place`: un tocón y, a dos o tres bloques, el tronco tumbado si
/// cabe entero sobre suelo firme (con huecos de dos como mucho).
pub fn place_fallen_tree(ctx: &mut Ctx<'_, '_>, config: &FallenTreeConfig, origin: Pos) -> bool {
    if let Some(state) = config.trunk.state(ctx, origin.0, origin.1, origin.2) {
        ctx.set(origin.0, origin.1, origin.2, state);
    }
    decorate_logs(ctx, &[origin], &config.stump_decorators);
    let horizontal = [(0, -1, "z"), (1, 0, "x"), (0, 1, "z"), (-1, 0, "x")];
    let (dx, dz, axis) = horizontal[ctx.random.next_int_bounded(4) as usize];
    let length = config.log_length.sample(ctx.random) - 2;
    let distance = 2 + ctx.random.next_int_bounded(2);
    let mut start = (
        origin.0 + dx * distance,
        origin.1 + 1,
        origin.2 + dz * distance,
    );
    for _ in 0..6 {
        if valid_tree_pos(ctx, start) && over_solid_ground(ctx, start) {
            break;
        }
        start.1 -= 1;
    }
    let mut gap = 0;
    let mut cursor = start;
    for _ in 0..length {
        if !valid_tree_pos(ctx, cursor) {
            return true;
        }
        if over_solid_ground(ctx, cursor) {
            gap = 0;
        } else {
            gap += 1;
            if gap > 2 {
                return true;
            }
        }
        cursor = (cursor.0 + dx, cursor.1, cursor.2 + dz);
    }
    let mut logs = Vec::new();
    let mut cursor = start;
    for _ in 0..length {
        if let Some(state) = config.trunk.state(ctx, cursor.0, cursor.1, cursor.2) {
            let sideways = ctx
                .blocks
                .with_property(state, "axis", axis)
                .unwrap_or(state);
            ctx.set(cursor.0, cursor.1, cursor.2, sideways);
        }
        logs.push(cursor);
        cursor = (cursor.0 + dx, cursor.1, cursor.2 + dz);
    }
    decorate_logs(ctx, &logs, &config.log_decorators);
    true
}
