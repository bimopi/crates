//! Las características (`Feature` de vanilla 26.3, la carpeta `worldgen/feature`) y la
//! colocación de una característica colocada (`FeaturePlacer`).
//!
//! Portadas: menas (`ore`, `scattered_ore`), bloque simple, columna de bloques (caña,
//! algas, cactus...), los selectores (`random_selector`, `simple_random_selector`,
//! `random_boolean_selector`, `weighted_random_selector`), `sequence`/`overlay`, árboles,
//! lagos, manantiales, discos (arena, arcilla, grava), rocas del bosque (`block_blob`),
//! hielo y nieve de la capa superior, mazmorras (`monster_room`) y geodas. El resto se
//! carga como `Unsupported` y no coloca nada (el informe del cargador las cuenta).

use std::sync::Arc;

use super::model::{
    BlockPredicate, BlockSet, Ctx, IntProvider, PlacedFeature, Placement, RuleTest, StateProvider,
};
use super::random::BitRandom;
use super::region::HeightmapKind;
use super::trees::TreeConfig;

type Pos = (i32, i32, i32);

/// Una característica configurada.
#[derive(Debug)]
pub enum Feature {
    Ore {
        targets: Vec<(RuleTest, i32)>,
        size: i32,
        discard_on_air: f32,
        scattered: bool,
    },
    SimpleBlock(StateProvider),
    BlockColumn {
        layers: Vec<(IntProvider, StateProvider)>,
        direction: Pos,
        allowed: BlockPredicate,
        prioritize_tip: bool,
    },
    RandomSelector {
        features: Vec<(f32, Arc<PlacedFeature>)>,
        default: Arc<PlacedFeature>,
    },
    SimpleRandomSelector(Vec<Arc<PlacedFeature>>),
    RandomBoolean(Arc<PlacedFeature>, Arc<PlacedFeature>),
    WeightedRandomSelector(Vec<(Arc<PlacedFeature>, i32)>),
    /// `sequence` y `overlay`: todas, una detrás de otra.
    Sequence(Vec<Arc<PlacedFeature>>),
    Tree(Box<TreeConfig>),
    Lake {
        fluid: StateProvider,
        barrier: StateProvider,
        can_place: BlockPredicate,
        replace_with_air_or_fluid: BlockPredicate,
        replace_with_barrier: BlockPredicate,
    },
    Spring {
        state: i32,
        requires_block_below: bool,
        rock_count: i32,
        hole_count: i32,
        valid: BlockSet,
    },
    Disk {
        provider: StateProvider,
        target: BlockPredicate,
        radius: IntProvider,
        half_height: i32,
    },
    BlockBlob {
        state: i32,
        can_place_on: BlockPredicate,
    },
    FreezeTopLayer,
    MonsterRoom,
    Geode(Box<GeodeConfig>),
    Vines,
    NoOp,
    NeighborSpread {
        block: StateProvider,
        accepted: BlockSet,
        can_replace: BlockPredicate,
        attempts: IntProvider,
        xz_offset: IntProvider,
        y_offset: IntProvider,
    },
    Pillar {
        block: StateProvider,
        can_replace: BlockPredicate,
        chance: f32,
        direction: Pos,
        cap: Option<Arc<PlacedFeature>>,
    },
    HugeMushroom {
        red: bool,
        cap: StateProvider,
        stem: StateProvider,
        radius: i32,
        can_place_on: BlockPredicate,
    },
    Multiface(Box<super::features_extra::MultifaceConfig>),
    HugeFungus(Box<super::features_extra::FungusConfig>),
    EndSpikes,
    FallenTree(Box<super::features_extra::FallenTreeConfig>),
    Template(Vec<(super::template::TemplateEntry, i32)>),
    Unsupported(String),
}

/// La configuración de una geoda (`GeodeFeature` y sus ajustes de capas y grieta).
#[derive(Debug)]
pub struct GeodeConfig {
    pub filling: StateProvider,
    pub inner: StateProvider,
    pub alternate_inner: StateProvider,
    pub middle: StateProvider,
    pub outer: StateProvider,
    pub inner_placements: Vec<i32>,
    pub cannot_replace: BlockSet,
    pub invalid_blocks: BlockSet,
    pub layers: [f64; 4],
    pub crack_chance: f64,
    pub base_crack_size: f64,
    pub crack_point_offset: i32,
    pub potential_placements_chance: f64,
    pub alternate_chance: f64,
    pub placements_require_alternate: bool,
    pub outer_wall_distance: IntProvider,
    pub distribution_points: IntProvider,
    pub point_offset: IntProvider,
    pub min_gen_offset: i32,
    pub max_gen_offset: i32,
    pub noise_multiplier: f64,
    pub invalid_threshold: i32,
}

/// `FeaturePlacer.place`: aplica los modificadores en profundidad (todas las salidas de
/// un modificador se calculan antes de bajar al siguiente, como la pila de vanilla) y
/// coloca la característica en cada posición final.
pub fn place_placed(
    ctx: &mut Ctx<'_, '_>,
    placed: &PlacedFeature,
    origin: Pos,
    top_level: bool,
) -> bool {
    apply_from(ctx, placed, 0, origin, top_level)
}

fn apply_from(
    ctx: &mut Ctx<'_, '_>,
    placed: &PlacedFeature,
    index: usize,
    pos: Pos,
    top_level: bool,
) -> bool {
    let Some(modifier) = placed.placement.get(index) else {
        return place_feature(ctx, &placed.feature, pos);
    };
    let outputs = modify(ctx, modifier, pos, placed, top_level);
    let mut any = false;
    for output in outputs {
        any |= apply_from(ctx, placed, index + 1, output, top_level);
    }
    any
}

fn modify(
    ctx: &mut Ctx<'_, '_>,
    modifier: &Placement,
    pos: Pos,
    placed: &PlacedFeature,
    top_level: bool,
) -> Vec<Pos> {
    let (x, y, z) = pos;
    let keep = |ok: bool| if ok { vec![pos] } else { Vec::new() };
    match modifier {
        Placement::Count(count) => vec![pos; count.sample(ctx.random).max(0) as usize],
        Placement::InSquare => {
            let dx = ctx.random.next_int_bounded(16);
            let dz = ctx.random.next_int_bounded(16);
            vec![(x + dx, y, z + dz)]
        }
        Placement::HeightRange(provider) => {
            let min_y = ctx.region.min_y();
            let height = ctx.region.height();
            vec![(x, provider.sample(ctx.random, min_y, height), z)]
        }
        Placement::Heightmap(kind) => {
            let height = ctx.region.height_at(*kind, x, z);
            keep(height > ctx.region.min_y())
                .into_iter()
                .map(|_| (x, height, z))
                .collect()
        }
        Placement::Biome => {
            if !top_level {
                return vec![pos];
            }
            let biome = ctx.region.biome(x, z).to_owned();
            keep(ctx.library.biome_has_feature(&biome, &placed.id))
        }
        Placement::Filter(predicate) => keep(predicate.test(ctx, x, y, z)),
        Placement::Offset(dx, dy, dz) => {
            let ox = dx.sample(ctx.random);
            let oy = dy.sample(ctx.random);
            let oz = dz.sample(ctx.random);
            vec![(x + ox, y + oy, z + oz)]
        }
        Placement::Rarity(chance) => keep(ctx.random.next_float() < 1.0 / *chance as f32),
        Placement::RandomChance(chance) => keep(ctx.random.next_float() < *chance),
        Placement::SurfaceWaterDepth(max) => {
            let floor = ctx.region.height_at(HeightmapKind::OceanFloor, x, z);
            let surface = ctx.region.height_at(HeightmapKind::WorldSurface, x, z);
            keep(surface - floor <= *max)
        }
        Placement::EnvironmentScan {
            direction,
            target,
            allowed,
            max_steps,
        } => {
            let mut cursor = pos;
            if !allowed.test(ctx, cursor.0, cursor.1, cursor.2) {
                return Vec::new();
            }
            for _ in 0..*max_steps {
                if target.test(ctx, cursor.0, cursor.1, cursor.2) {
                    return vec![cursor];
                }
                cursor = (
                    cursor.0 + direction.0,
                    cursor.1 + direction.1,
                    cursor.2 + direction.2,
                );
                if ctx.region.outside_build_height(cursor.1) {
                    return Vec::new();
                }
                if !allowed.test(ctx, cursor.0, cursor.1, cursor.2) {
                    break;
                }
            }
            if target.test(ctx, cursor.0, cursor.1, cursor.2) {
                vec![cursor]
            } else {
                Vec::new()
            }
        }
        Placement::CountOnEveryLayer(count) => {
            let mut out = Vec::new();
            let mut layer = 0;
            loop {
                let mut found = false;
                let tries = count.sample(ctx.random);
                for _ in 0..tries {
                    let px = ctx.random.next_int_bounded(16) + x;
                    let pz = ctx.random.next_int_bounded(16) + z;
                    let start = ctx.region.height_at(HeightmapKind::MotionBlocking, px, pz);
                    if let Some(py) = on_ground_layer(ctx, px, start, pz, layer) {
                        out.push((px, py, pz));
                        found = true;
                    }
                }
                layer += 1;
                if !found {
                    break;
                }
            }
            out
        }
        Placement::NoiseThresholdCount {
            level,
            below,
            above,
        } => {
            let noise = super::noise::biome_info(f64::from(x) / 200.0, f64::from(z) / 200.0);
            let count = if noise < *level { *below } else { *above };
            vec![pos; count.max(0) as usize]
        }
        Placement::NoiseBasedCount {
            ratio,
            factor,
            offset,
        } => {
            let noise = super::noise::biome_info(f64::from(x) / factor, f64::from(z) / factor);
            let count = ((noise + offset) * f64::from(*ratio)).ceil() as i32;
            vec![pos; count.max(0) as usize]
        }
        Placement::SurfaceRelativeThreshold(kind, min, max) => {
            let surface = i64::from(ctx.region.height_at(*kind, x, z));
            let y = i64::from(y);
            keep(surface + i64::from(*min) <= y && y <= surface + i64::from(*max))
        }
        Placement::RandomlySelected(options) => {
            if options.is_empty() {
                return Vec::new();
            }
            let index = ctx.random.next_int_bounded(options.len() as i32) as usize;
            modify(ctx, &options[index], pos, placed, top_level)
        }
        Placement::Fixed(positions) => positions
            .iter()
            .filter(|p| {
                p.0.div_euclid(16) == x.div_euclid(16) && p.2.div_euclid(16) == z.div_euclid(16)
            })
            .copied()
            .collect(),
    }
}

/// `CountOnEveryLayerPlacement.findOnGroundYPosition`.
fn on_ground_layer(ctx: &Ctx<'_, '_>, x: i32, start: i32, z: i32, wanted: i32) -> Option<i32> {
    let empty = |state: i32| ctx.is_air(state) || ctx.is_fluid(state);
    let mut layer = 0;
    let mut current = ctx.get(x, start, z);
    let mut y = start;
    while y > ctx.region.min_y() {
        let below = ctx.get(x, y - 1, z);
        if !empty(below) && empty(current) && !ctx.blocks.is(below, "minecraft:bedrock") {
            if layer == wanted {
                return Some(y);
            }
            layer += 1;
        }
        current = below;
        y -= 1;
    }
    None
}

/// `Feature.place`.
pub fn place_feature(ctx: &mut Ctx<'_, '_>, feature: &Feature, origin: Pos) -> bool {
    match feature {
        Feature::Ore {
            targets,
            size,
            discard_on_air,
            scattered,
        } => {
            if *scattered {
                place_scattered_ore(ctx, targets, *size, *discard_on_air, origin)
            } else {
                place_ore(ctx, targets, *size, *discard_on_air, origin)
            }
        }
        Feature::SimpleBlock(provider) => place_simple_block(ctx, provider, origin),
        Feature::BlockColumn {
            layers,
            direction,
            allowed,
            prioritize_tip,
        } => place_block_column(ctx, layers, *direction, allowed, *prioritize_tip, origin),
        Feature::RandomSelector { features, default } => {
            for (chance, feature) in features {
                if ctx.random.next_float() < *chance {
                    return place_placed(ctx, feature, origin, false);
                }
            }
            place_placed(ctx, default, origin, false)
        }
        Feature::SimpleRandomSelector(features) => {
            if features.is_empty() {
                return false;
            }
            let index = ctx.random.next_int_bounded(features.len() as i32) as usize;
            place_placed(ctx, &features[index], origin, false)
        }
        Feature::RandomBoolean(first, second) => {
            let chosen = if ctx.random.next_bool() {
                first
            } else {
                second
            };
            place_placed(ctx, chosen, origin, false)
        }
        Feature::WeightedRandomSelector(entries) => {
            match super::model::pick_weighted(entries, ctx.random).cloned() {
                Some(feature) => place_placed(ctx, &feature, origin, false),
                None => false,
            }
        }
        Feature::Sequence(features) => {
            let mut any = false;
            for feature in features {
                any |= place_placed(ctx, feature, origin, false);
            }
            any
        }
        Feature::Tree(config) => config.place(ctx, origin),
        Feature::Lake {
            fluid,
            barrier,
            can_place,
            replace_with_air_or_fluid,
            replace_with_barrier,
        } => place_lake(
            ctx,
            fluid,
            barrier,
            can_place,
            replace_with_air_or_fluid,
            replace_with_barrier,
            origin,
        ),
        Feature::Spring {
            state,
            requires_block_below,
            rock_count,
            hole_count,
            valid,
        } => place_spring(
            ctx,
            *state,
            *requires_block_below,
            *rock_count,
            *hole_count,
            valid,
            origin,
        ),
        Feature::Disk {
            provider,
            target,
            radius,
            half_height,
        } => place_disk(ctx, provider, target, radius, *half_height, origin),
        Feature::BlockBlob {
            state,
            can_place_on,
        } => place_block_blob(ctx, *state, can_place_on, origin),
        Feature::FreezeTopLayer => place_freeze_top_layer(ctx, origin),
        Feature::MonsterRoom => place_monster_room(ctx, origin),
        Feature::Geode(config) => place_geode(ctx, config, origin),
        Feature::Vines => super::features_extra::place_vines(ctx, origin),
        Feature::NoOp => false,
        Feature::NeighborSpread {
            block,
            accepted,
            can_replace,
            attempts,
            xz_offset,
            y_offset,
        } => super::features_extra::place_neighbor_spread(
            ctx,
            block,
            accepted,
            can_replace,
            attempts,
            xz_offset,
            y_offset,
            origin,
        ),
        Feature::Pillar {
            block,
            can_replace,
            chance,
            direction,
            cap,
        } => super::features_extra::place_pillar(
            ctx,
            block,
            can_replace,
            *chance,
            *direction,
            cap.as_ref(),
            origin,
        ),
        Feature::HugeMushroom {
            red,
            cap,
            stem,
            radius,
            can_place_on,
        } => super::features_extra::place_huge_mushroom(
            ctx,
            *red,
            cap,
            stem,
            *radius,
            can_place_on,
            origin,
        ),
        Feature::Multiface(config) => super::features_extra::place_multiface(ctx, config, origin),
        Feature::HugeFungus(config) => {
            super::features_extra::place_huge_fungus(ctx, config, origin)
        }
        Feature::EndSpikes => super::features_extra::place_end_spikes(ctx, origin),
        Feature::FallenTree(config) => {
            super::features_extra::place_fallen_tree(ctx, config, origin)
        }
        Feature::Template(entries) => super::template::place_template(ctx, entries, origin),
        Feature::Unsupported(_) => false,
    }
}

// ---------------------------------------------------------------------------
// Menas
// ---------------------------------------------------------------------------

fn can_place_ore(
    ctx: &mut Ctx<'_, '_>,
    state: i32,
    test: &RuleTest,
    discard: f32,
    pos: Pos,
) -> bool {
    if !test.test(state, pos.1, ctx.blocks, ctx.random) {
        return false;
    }
    let skip_air_check = if discard <= 0.0 {
        true
    } else if discard >= 1.0 {
        false
    } else {
        ctx.random.next_float() >= discard
    };
    skip_air_check || !adjacent_to_air(ctx, pos)
}

fn adjacent_to_air(ctx: &Ctx<'_, '_>, pos: Pos) -> bool {
    [
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
        (-1, 0, 0),
        (1, 0, 0),
    ]
    .iter()
    .any(|(dx, dy, dz)| ctx.is_air(ctx.get(pos.0 + dx, pos.1 + dy, pos.2 + dz)))
}

/// `OreFeature.place` + `doPlace`.
fn place_ore(
    ctx: &mut Ctx<'_, '_>,
    targets: &[(RuleTest, i32)],
    size: i32,
    discard: f32,
    origin: Pos,
) -> bool {
    let dir = ctx.random.next_float() * std::f32::consts::PI;
    let spread = size as f32 / 8.0;
    let max_radius = ((size as f32 / 16.0 * 2.0 + 1.0) / 2.0).ceil() as i32;
    let (ox, oy, oz) = (f64::from(origin.0), origin.1, f64::from(origin.2));
    let sin = f64::from(dir.sin()) * f64::from(spread);
    let cos = f64::from(dir.cos()) * f64::from(spread);
    let (x0, x1, z0, z1) = (ox + sin, ox - sin, oz + cos, oz - cos);
    let y0 = f64::from(oy + ctx.random.next_int_bounded(3) - 2);
    let y1 = f64::from(oy + ctx.random.next_int_bounded(3) - 2);
    let x_start = origin.0 - spread.ceil() as i32 - max_radius;
    let y_start = origin.1 - 2 - max_radius;
    let z_start = origin.2 - spread.ceil() as i32 - max_radius;
    let size_xz = 2 * (spread.ceil() as i32 + max_radius);
    let size_y = 2 * (2 + max_radius);
    let mut any_column = false;
    'probe: for xp in x_start..=x_start + size_xz {
        for zp in z_start..=z_start + size_xz {
            if y_start <= ctx.region.height_at(HeightmapKind::OceanFloorWg, xp, zp) {
                any_column = true;
                break 'probe;
            }
        }
    }
    if !any_column || size <= 0 {
        return false;
    }
    let count = size as usize;
    let mut data = vec![0.0f64; count * 4];
    for i in 0..count {
        let step = i as f32 / size as f32;
        let lerp = |a: f64, b: f64| a + f64::from(step) * (b - a);
        let ss = ctx.random.next_double() * f64::from(size) / 16.0;
        let r = ((f64::from((std::f32::consts::PI * step).sin()) + 1.0) * ss + 1.0) / 2.0;
        data[i * 4] = lerp(x0, x1);
        data[i * 4 + 1] = lerp(y0, y1);
        data[i * 4 + 2] = lerp(z0, z1);
        data[i * 4 + 3] = r;
    }
    for i1 in 0..count.saturating_sub(1) {
        if data[i1 * 4 + 3] <= 0.0 {
            continue;
        }
        for i2 in i1 + 1..count {
            if data[i2 * 4 + 3] <= 0.0 {
                continue;
            }
            let dx = data[i1 * 4] - data[i2 * 4];
            let dy = data[i1 * 4 + 1] - data[i2 * 4 + 1];
            let dz = data[i1 * 4 + 2] - data[i2 * 4 + 2];
            let dr = data[i1 * 4 + 3] - data[i2 * 4 + 3];
            if dr * dr > dx * dx + dy * dy + dz * dz {
                if dr > 0.0 {
                    data[i2 * 4 + 3] = -1.0;
                } else {
                    data[i1 * 4 + 3] = -1.0;
                }
            }
        }
    }
    let mut tested = vec![
        false;
        (size_xz.max(0) as usize + 1)
            * (size_y.max(0) as usize + 1)
            * (size_xz.max(0) as usize + 1)
    ];
    let mut placed = 0;
    for i in 0..count {
        let r = data[i * 4 + 3];
        if r < 0.0 {
            continue;
        }
        let (xx, yy, zz) = (data[i * 4], data[i * 4 + 1], data[i * 4 + 2]);
        let x_min = ((xx - r).floor() as i32).max(x_start);
        let y_min = ((yy - r).floor() as i32).max(y_start);
        let z_min = ((zz - r).floor() as i32).max(z_start);
        let x_max = ((xx + r).floor() as i32).max(x_min);
        let y_max = ((yy + r).floor() as i32).max(y_min);
        let z_max = ((zz + r).floor() as i32).max(z_min);
        for x in x_min..=x_max {
            let xd = (f64::from(x) + 0.5 - xx) / r;
            if xd * xd >= 1.0 {
                continue;
            }
            for y in y_min..=y_max {
                let yd = (f64::from(y) + 0.5 - yy) / r;
                if xd * xd + yd * yd >= 1.0 {
                    continue;
                }
                for z in z_min..=z_max {
                    let zd = (f64::from(z) + 0.5 - zz) / r;
                    if xd * xd + yd * yd + zd * zd >= 1.0 || ctx.region.outside_build_height(y) {
                        continue;
                    }
                    let bit =
                        (x - x_start) + (y - y_start) * size_xz + (z - z_start) * size_xz * size_y;
                    let Some(flag) = usize::try_from(bit)
                        .ok()
                        .and_then(|bit| tested.get_mut(bit))
                    else {
                        continue;
                    };
                    if *flag {
                        continue;
                    }
                    *flag = true;
                    if !ctx.region.can_write(x, y, z) {
                        continue;
                    }
                    let state = ctx.get(x, y, z);
                    for (test, ore) in targets {
                        if can_place_ore(ctx, state, test, discard, (x, y, z)) {
                            ctx.set(x, y, z, *ore);
                            placed += 1;
                            break;
                        }
                    }
                }
            }
        }
    }
    placed > 0
}

/// `ScatteredOreFeature.place`.
fn place_scattered_ore(
    ctx: &mut Ctx<'_, '_>,
    targets: &[(RuleTest, i32)],
    size: i32,
    discard: f32,
    origin: Pos,
) -> bool {
    let tries = ctx.random.next_int_bounded(size + 1);
    for i in 0..tries {
        let spread = i.min(7) as f32;
        let mut axis =
            || ((ctx.random.next_float() - ctx.random.next_float()) * spread).round() as i32;
        let (dx, dy, dz) = (axis(), axis(), axis());
        let pos = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
        let state = ctx.get(pos.0, pos.1, pos.2);
        for (test, ore) in targets {
            if can_place_ore(ctx, state, test, discard, pos) {
                ctx.set(pos.0, pos.1, pos.2, *ore);
                break;
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Vegetación
// ---------------------------------------------------------------------------

/// `SimpleBlockFeature.place`: comprueba que sobreviva y pone las plantas dobles enteras.
fn place_simple_block(ctx: &mut Ctx<'_, '_>, provider: &StateProvider, origin: Pos) -> bool {
    let Some(state) = provider.state(ctx, origin.0, origin.1, origin.2) else {
        return false;
    };
    if !ctx.can_survive(state, origin.0, origin.1, origin.2) {
        return false;
    }
    if ctx.blocks.property(state, "half") == Some("lower") {
        let above = ctx.get(origin.0, origin.1 + 1, origin.2);
        let same_fluid = ctx.is_water_source(above)
            == ctx.is_water_source(ctx.get(origin.0, origin.1, origin.2));
        if !ctx.is_air(above) && !(same_fluid && ctx.is_replaceable(above)) {
            return false;
        }
        let mut upper = ctx
            .blocks
            .with_property(state, "half", "upper")
            .unwrap_or(state);
        if ctx.blocks.property(upper, "waterlogged").is_some() {
            let water = if ctx.is_water_source(above) {
                "true"
            } else {
                "false"
            };
            upper = ctx
                .blocks
                .with_property(upper, "waterlogged", water)
                .unwrap_or(upper);
        }
        ctx.set(origin.0, origin.1, origin.2, state);
        ctx.set(origin.0, origin.1 + 1, origin.2, upper);
    } else {
        ctx.set(origin.0, origin.1, origin.2, state);
    }
    true
}

/// `BlockColumnFeature.place`.
fn place_block_column(
    ctx: &mut Ctx<'_, '_>,
    layers: &[(IntProvider, StateProvider)],
    direction: Pos,
    allowed: &BlockPredicate,
    prioritize_tip: bool,
    origin: Pos,
) -> bool {
    let mut heights: Vec<i32> = layers
        .iter()
        .map(|(height, _)| height.sample(ctx.random))
        .collect();
    let total: i32 = heights.iter().sum();
    if total == 0 {
        return false;
    }
    let mut next = (
        origin.0 + direction.0,
        origin.1 + direction.1,
        origin.2 + direction.2,
    );
    for y in 0..total {
        if !allowed.test(ctx, next.0, next.1, next.2) {
            truncate(&mut heights, total, y, prioritize_tip);
            break;
        }
        next = (
            next.0 + direction.0,
            next.1 + direction.1,
            next.2 + direction.2,
        );
    }
    let mut pos = origin;
    for (index, (_, provider)) in layers.iter().enumerate() {
        for _ in 0..heights[index] {
            if let Some(state) = provider.state(ctx, pos.0, pos.1, pos.2) {
                ctx.set(pos.0, pos.1, pos.2, state);
            }
            pos = (
                pos.0 + direction.0,
                pos.1 + direction.1,
                pos.2 + direction.2,
            );
        }
    }
    true
}

/// `BlockColumnFeature.truncate`: recorta las capas hasta `new_height`.
fn truncate(heights: &mut [i32], total: i32, new_height: i32, prioritize_tip: bool) {
    let mut to_remove = total - new_height;
    let indices: Vec<usize> = if prioritize_tip {
        (0..heights.len()).collect()
    } else {
        (0..heights.len()).rev().collect()
    };
    for index in indices {
        let removed = heights[index].min(to_remove);
        to_remove -= removed;
        heights[index] -= removed;
        if to_remove == 0 {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// Lagos, manantiales, discos y rocas
// ---------------------------------------------------------------------------

fn place_lake(
    ctx: &mut Ctx<'_, '_>,
    fluid: &StateProvider,
    barrier: &StateProvider,
    can_place: &BlockPredicate,
    replace_air_fluid: &BlockPredicate,
    replace_barrier: &BlockPredicate,
    origin: Pos,
) -> bool {
    if origin.1 <= ctx.region.min_y() + 4 {
        return false;
    }
    let origin = (origin.0 - 8, origin.1 - 4, origin.2 - 8);
    let mut grid = [false; 2048];
    let index = |x: i32, z: i32, y: i32| ((x * 16 + z) * 8 + y) as usize;
    let spots = ctx.random.next_int_bounded(4) + 4;
    for _ in 0..spots {
        let xr = ctx.random.next_double() * 6.0 + 3.0;
        let yr = ctx.random.next_double() * 4.0 + 2.0;
        let zr = ctx.random.next_double() * 6.0 + 3.0;
        let xp = ctx.random.next_double() * (16.0 - xr - 2.0) + 1.0 + xr / 2.0;
        let yp = ctx.random.next_double() * (8.0 - yr - 4.0) + 2.0 + yr / 2.0;
        let zp = ctx.random.next_double() * (16.0 - zr - 2.0) + 1.0 + zr / 2.0;
        for xx in 1..15 {
            for zz in 1..15 {
                for yy in 1..7 {
                    let xd = (f64::from(xx) - xp) / (xr / 2.0);
                    let yd = (f64::from(yy) - yp) / (yr / 2.0);
                    let zd = (f64::from(zz) - zp) / (zr / 2.0);
                    if xd * xd + yd * yd + zd * zd < 1.0 {
                        grid[index(xx, zz, yy)] = true;
                    }
                }
            }
        }
    }
    let border = |grid: &[bool; 2048], xx: i32, zz: i32, yy: i32| {
        !grid[index(xx, zz, yy)]
            && (xx < 15 && grid[index(xx + 1, zz, yy)]
                || xx > 0 && grid[index(xx - 1, zz, yy)]
                || zz < 15 && grid[index(xx, zz + 1, yy)]
                || zz > 0 && grid[index(xx, zz - 1, yy)]
                || yy < 7 && grid[index(xx, zz, yy + 1)]
                || yy > 0 && grid[index(xx, zz, yy - 1)])
    };
    let Some(fluid_state) = fluid.state(ctx, origin.0, origin.1, origin.2) else {
        return false;
    };
    for xx in 0..16 {
        for zz in 0..16 {
            for yy in 0..8 {
                if !border(&grid, xx, zz, yy) {
                    continue;
                }
                let pos = (origin.0 + xx, origin.1 + yy, origin.2 + zz);
                let state = ctx.get(pos.0, pos.1, pos.2);
                if yy >= 4 && ctx.is_fluid(state) {
                    return false;
                }
                if yy < 4 && !ctx.is_solid(state) && state != fluid_state {
                    return false;
                }
                if !can_place.test(ctx, pos.0, pos.1, pos.2) {
                    return false;
                }
            }
        }
    }
    let cave_air = ctx.blocks.default_state("minecraft:cave_air").unwrap_or(0);
    for xx in 0..16 {
        for zz in 0..16 {
            for yy in 0..8 {
                if grid[index(xx, zz, yy)] {
                    let pos = (origin.0 + xx, origin.1 + yy, origin.2 + zz);
                    if replace_air_fluid.test(ctx, pos.0, pos.1, pos.2) {
                        ctx.set(
                            pos.0,
                            pos.1,
                            pos.2,
                            if yy >= 4 { cave_air } else { fluid_state },
                        );
                    }
                }
            }
        }
    }
    if let Some(barrier_state) = barrier
        .state(ctx, origin.0, origin.1, origin.2)
        .filter(|state| !ctx.is_air(*state))
    {
        for xx in 0..16 {
            for zz in 0..16 {
                for yy in 0..8 {
                    if border(&grid, xx, zz, yy) && (yy < 4 || ctx.random.next_int_bounded(2) != 0)
                    {
                        let pos = (origin.0 + xx, origin.1 + yy, origin.2 + zz);
                        if ctx.is_solid(ctx.get(pos.0, pos.1, pos.2))
                            && replace_barrier.test(ctx, pos.0, pos.1, pos.2)
                        {
                            ctx.set(pos.0, pos.1, pos.2, barrier_state);
                        }
                    }
                }
            }
        }
    }
    if ctx.blocks.is(fluid_state, "minecraft:water") {
        let ice = ctx.blocks.default_state("minecraft:ice").unwrap_or(0);
        for xx in 0..16 {
            for zz in 0..16 {
                let pos = (origin.0 + xx, origin.1 + 4, origin.2 + zz);
                if ctx.library.should_freeze(ctx, pos)
                    && replace_air_fluid.test(ctx, pos.0, pos.1, pos.2)
                {
                    ctx.set(pos.0, pos.1, pos.2, ice);
                }
            }
        }
    }
    true
}

fn place_spring(
    ctx: &mut Ctx<'_, '_>,
    state: i32,
    requires_below: bool,
    rock_count: i32,
    hole_count: i32,
    valid: &BlockSet,
    origin: Pos,
) -> bool {
    let (x, y, z) = origin;
    let is_valid =
        |ctx: &Ctx<'_, '_>, x: i32, y: i32, z: i32| valid.contains(ctx.get(x, y, z), ctx.blocks);
    if !is_valid(ctx, x, y + 1, z) || (requires_below && !is_valid(ctx, x, y - 1, z)) {
        return false;
    }
    let current = ctx.get(x, y, z);
    if !ctx.is_air(current) && !valid.contains(current, ctx.blocks) {
        return false;
    }
    let around = [(-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1), (0, -1, 0)];
    let rocks = around
        .iter()
        .filter(|(dx, dy, dz)| is_valid(ctx, x + dx, y + dy, z + dz))
        .count() as i32;
    let holes = around
        .iter()
        .filter(|(dx, dy, dz)| ctx.is_air(ctx.get(x + dx, y + dy, z + dz)))
        .count() as i32;
    if rocks == rock_count && holes == hole_count {
        ctx.set(x, y, z, state);
        true
    } else {
        false
    }
}

fn place_disk(
    ctx: &mut Ctx<'_, '_>,
    provider: &StateProvider,
    target: &BlockPredicate,
    radius: &IntProvider,
    half_height: i32,
    origin: Pos,
) -> bool {
    let top = origin.1 + half_height;
    let bottom = origin.1 - half_height - 1;
    let r = radius.sample(ctx.random);
    let mut any = false;
    // `BlockPos.betweenClosed` recorre x, luego y, luego z (x la más rápida).
    for z in origin.2 - r..=origin.2 + r {
        for x in origin.0 - r..=origin.0 + r {
            let (dx, dz) = (x - origin.0, z - origin.2);
            if dx * dx + dz * dz > r * r {
                continue;
            }
            let mut y = top;
            while y > bottom {
                if target.test(ctx, x, y, z) {
                    if let Some(state) = provider.state(ctx, x, y, z) {
                        ctx.set(x, y, z, state);
                        any = true;
                    }
                }
                y -= 1;
            }
        }
    }
    any
}

fn place_block_blob(
    ctx: &mut Ctx<'_, '_>,
    state: i32,
    can_place_on: &BlockPredicate,
    origin: Pos,
) -> bool {
    let mut origin = origin;
    while origin.1 > ctx.region.min_y() + 3
        && !can_place_on.test(ctx, origin.0, origin.1 - 1, origin.2)
    {
        origin.1 -= 1;
    }
    if origin.1 <= ctx.region.min_y() + 3 {
        return false;
    }
    for _ in 0..3 {
        let xr = ctx.random.next_int_bounded(2);
        let yr = ctx.random.next_int_bounded(2);
        let zr = ctx.random.next_int_bounded(2);
        let tr = (xr + yr + zr) as f32 * 0.333 + 0.5;
        for z in -zr..=zr {
            for y in -yr..=yr {
                for x in -xr..=xr {
                    if ((x * x + y * y + z * z) as f32) <= tr * tr {
                        ctx.set(origin.0 + x, origin.1 + y, origin.2 + z, state);
                    }
                }
            }
        }
        origin = (
            origin.0 - 1 + ctx.random.next_int_bounded(2),
            origin.1 - ctx.random.next_int_bounded(2),
            origin.2 - 1 + ctx.random.next_int_bounded(2),
        );
    }
    true
}

/// `SnowAndFreezeFeature`: hielo sobre el agua y nieve sobre el suelo donde hace frío.
fn place_freeze_top_layer(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
    let ice = ctx.blocks.default_state("minecraft:ice").unwrap_or(0);
    let snow = ctx.blocks.default_state("minecraft:snow").unwrap_or(0);
    for dx in 0..16 {
        for dz in 0..16 {
            let (x, z) = (origin.0 + dx, origin.2 + dz);
            let y = ctx.region.height_at(HeightmapKind::MotionBlocking, x, z);
            if ctx.library.should_freeze(ctx, (x, y - 1, z)) {
                ctx.set(x, y - 1, z, ice);
            }
            if ctx.library.should_snow(ctx, (x, y, z)) {
                ctx.set(x, y, z, snow);
                let below = ctx.get(x, y - 1, z);
                if let Some(snowy) = ctx.blocks.with_property(below, "snowy", "true") {
                    ctx.set(x, y - 1, z, snowy);
                }
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Mazmorras y geodas
// ---------------------------------------------------------------------------

/// `MonsterRoomFeature`: la sala de adoquín y musgo con el generador y los cofres. Los
/// cofres y el generador se ponen como bloques; su botín y su criatura necesitan
/// entidades de bloque, que el servidor aún no guarda (se gastan las mismas tiradas).
fn place_monster_room(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
    let replaceable = |ctx: &Ctx<'_, '_>, x: i32, y: i32, z: i32| {
        !ctx.blocks
            .in_tag(ctx.get(x, y, z), "minecraft:features_cannot_replace")
    };
    let xr = ctx.random.next_int_bounded(2) + 2;
    let zr = ctx.random.next_int_bounded(2) + 2;
    let (min_x, max_x, min_z, max_z) = (-xr - 1, xr + 1, -zr - 1, zr + 1);
    let mut holes = 0;
    for dx in min_x..=max_x {
        for dy in -1..=4 {
            for dz in min_z..=max_z {
                let (x, y, z) = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                let solid = ctx.is_solid(ctx.get(x, y, z));
                if (dy == -1 || dy == 4) && !solid {
                    return false;
                }
                if (dx == min_x || dx == max_x || dz == min_z || dz == max_z)
                    && dy == 0
                    && ctx.is_air(ctx.get(x, y, z))
                    && ctx.is_air(ctx.get(x, y + 1, z))
                {
                    holes += 1;
                }
            }
        }
    }
    if !(1..=5).contains(&holes) {
        return false;
    }
    let cave_air = ctx.blocks.default_state("minecraft:cave_air").unwrap_or(0);
    let mossy = ctx
        .blocks
        .default_state("minecraft:mossy_cobblestone")
        .unwrap_or(1);
    let cobble = ctx
        .blocks
        .default_state("minecraft:cobblestone")
        .unwrap_or(1);
    let chest = ctx.blocks.default_state("minecraft:chest").unwrap_or(0);
    let spawner = ctx.blocks.default_state("minecraft:spawner").unwrap_or(0);
    let is_chest = |ctx: &Ctx<'_, '_>, state: i32| ctx.blocks.is(state, "minecraft:chest");
    for dx in min_x..=max_x {
        for dy in (-1..=3).rev() {
            for dz in min_z..=max_z {
                let (x, y, z) = (origin.0 + dx, origin.1 + dy, origin.2 + dz);
                let state = ctx.get(x, y, z);
                if dx == min_x || dy == -1 || dz == min_z || dx == max_x || dz == max_z {
                    if y >= ctx.region.min_y() && !ctx.is_solid(ctx.get(x, y - 1, z)) {
                        ctx.set(x, y, z, cave_air);
                    } else if ctx.is_solid(state) && !is_chest(ctx, state) {
                        let wall = if dy == -1 && ctx.random.next_int_bounded(4) != 0 {
                            mossy
                        } else {
                            cobble
                        };
                        if replaceable(ctx, x, y, z) {
                            ctx.set(x, y, z, wall);
                        }
                    }
                } else if !is_chest(ctx, state)
                    && !ctx.blocks.is(state, "minecraft:spawner")
                    && replaceable(ctx, x, y, z)
                {
                    ctx.set(x, y, z, cave_air);
                }
            }
        }
    }
    for _ in 0..2 {
        for _ in 0..3 {
            let x = origin.0 + ctx.random.next_int_bounded(xr * 2 + 1) - xr;
            let z = origin.2 + ctx.random.next_int_bounded(zr * 2 + 1) - zr;
            let y = origin.1;
            if !ctx.is_air(ctx.get(x, y, z)) {
                continue;
            }
            let walls: Vec<(i32, i32)> = [(0, -1), (1, 0), (0, 1), (-1, 0)]
                .into_iter()
                .filter(|(dx, dz)| ctx.is_solid(ctx.get(x + dx, y, z + dz)))
                .collect();
            if walls.len() == 1 {
                // `StructurePiece.reorient`: el cofre mira al lado contrario de la pared.
                let facing = match walls[0] {
                    (0, -1) => "south",
                    (1, 0) => "west",
                    (0, 1) => "north",
                    _ => "east",
                };
                let oriented = ctx
                    .blocks
                    .with_property(chest, "facing", facing)
                    .unwrap_or(chest);
                if replaceable(ctx, x, y, z) {
                    ctx.set(x, y, z, oriented);
                }
                // La semilla del botín (`setBlockEntityLootTable`).
                let _ = ctx.random.next_long();
                break;
            }
        }
    }
    if replaceable(ctx, origin.0, origin.1, origin.2) {
        ctx.set(origin.0, origin.1, origin.2, spawner);
    }
    // La criatura del generador (`randomEntityId`).
    let _ = ctx.random.next_int_bounded(4);
    true
}

fn place_geode(ctx: &mut Ctx<'_, '_>, config: &GeodeConfig, origin: Pos) -> bool {
    let points_count = config.distribution_points.sample(ctx.random);
    let max_wall = match config.outer_wall_distance {
        IntProvider::Uniform(_, max) => max,
        IntProvider::Constant(value) => value,
        _ => 6,
    };
    let crack_adjust = f64::from(points_count) / f64::from(max_wall.max(1));
    let inner_air = 1.0 / config.layers[0].sqrt();
    let innermost = 1.0 / (config.layers[1] + crack_adjust).sqrt();
    let inner_crust = 1.0 / (config.layers[2] + crack_adjust).sqrt();
    let outer_crust = 1.0 / (config.layers[3] + crack_adjust).sqrt();
    let crack_size = 1.0
        / (config.base_crack_size
            + ctx.random.next_double() / 2.0
            + if points_count > 3 { crack_adjust } else { 0.0 })
        .sqrt();
    let crack = f64::from(ctx.random.next_float()) < config.crack_chance;
    let mut invalid = 0;
    let mut points: Vec<(Pos, i32)> = Vec::new();
    for _ in 0..points_count {
        let x = config.outer_wall_distance.sample(ctx.random);
        let y = config.outer_wall_distance.sample(ctx.random);
        let z = config.outer_wall_distance.sample(ctx.random);
        let pos = (origin.0 + x, origin.1 + y, origin.2 + z);
        let state = ctx.get(pos.0, pos.1, pos.2);
        if ctx.is_air(state) || config.invalid_blocks.contains(state, ctx.blocks) {
            invalid += 1;
            if invalid > config.invalid_threshold {
                return false;
            }
        }
        points.push((pos, config.point_offset.sample(ctx.random)));
    }
    let mut crack_points = Vec::new();
    if crack {
        let offset_index = ctx.random.next_int_bounded(4);
        let off = points_count * 2 + 1;
        let (cx, cz) = match offset_index {
            0 => (off, 0),
            1 => (0, off),
            2 => (off, off),
            _ => (0, 0),
        };
        for dy in [7, 5, 1] {
            crack_points.push((origin.0 + cx, origin.1 + dy, origin.2 + cz));
        }
    }
    let dist_sqr = |a: Pos, b: Pos| {
        let (dx, dy, dz) = (
            f64::from(a.0 - b.0),
            f64::from(a.1 - b.1),
            f64::from(a.2 - b.2),
        );
        dx * dx + dy * dy + dz * dz
    };
    let can_replace = |ctx: &Ctx<'_, '_>, pos: Pos| {
        !config
            .cannot_replace
            .contains(ctx.get(pos.0, pos.1, pos.2), ctx.blocks)
    };
    let mut potential = Vec::new();
    let (low, high) = (config.min_gen_offset, config.max_gen_offset);
    for z in origin.2 + low..=origin.2 + high {
        for y in origin.1 + low..=origin.1 + high {
            for x in origin.0 + low..=origin.0 + high {
                let pos = (x, y, z);
                let noise = super::noise::smooth3(
                    f64::from(x) / 16.0,
                    f64::from(y) / 16.0,
                    f64::from(z) / 16.0,
                    ctx.seed,
                ) * config.noise_multiplier;
                let shell: f64 = points
                    .iter()
                    .map(|(point, offset)| {
                        1.0 / (dist_sqr(pos, *point) + f64::from(*offset)).sqrt() + noise
                    })
                    .sum();
                if shell < outer_crust {
                    continue;
                }
                let set_from = |ctx: &mut Ctx<'_, '_>, provider: &StateProvider| {
                    if can_replace(ctx, pos) {
                        if let Some(state) = provider.state(ctx, x, y, z) {
                            ctx.set(x, y, z, state);
                        }
                    }
                };
                if shell >= inner_air {
                    set_from(ctx, &config.filling);
                    continue;
                }
                let crack_sum: f64 = crack_points
                    .iter()
                    .map(|point| {
                        1.0 / (dist_sqr(pos, *point) + f64::from(config.crack_point_offset)).sqrt()
                            + noise
                    })
                    .sum();
                if crack && crack_sum >= crack_size {
                    if can_replace(ctx, pos) {
                        ctx.set(x, y, z, 0);
                    }
                } else if shell >= innermost {
                    let alternate = f64::from(ctx.random.next_float()) < config.alternate_chance;
                    if alternate {
                        set_from(ctx, &config.alternate_inner);
                    } else {
                        set_from(ctx, &config.inner);
                    }
                    if (!config.placements_require_alternate || alternate)
                        && f64::from(ctx.random.next_float()) < config.potential_placements_chance
                    {
                        potential.push(pos);
                    }
                } else if shell >= inner_crust {
                    set_from(ctx, &config.middle);
                } else {
                    set_from(ctx, &config.outer);
                }
            }
        }
    }
    if config.inner_placements.is_empty() {
        return true;
    }
    let directions = [
        (0, -1, 0, "down"),
        (0, 1, 0, "up"),
        (0, 0, -1, "north"),
        (0, 0, 1, "south"),
        (-1, 0, 0, "west"),
        (1, 0, 0, "east"),
    ];
    for crystal in potential {
        let index = ctx
            .random
            .next_int_bounded(config.inner_placements.len() as i32) as usize;
        let mut state = config.inner_placements[index];
        for (dx, dy, dz, facing) in directions {
            state = ctx
                .blocks
                .with_property(state, "facing", facing)
                .unwrap_or(state);
            let place = (crystal.0 + dx, crystal.1 + dy, crystal.2 + dz);
            let current = ctx.get(place.0, place.1, place.2);
            let source = ctx.is_water_source(current);
            state = ctx
                .blocks
                .with_property(state, "waterlogged", if source { "true" } else { "false" })
                .unwrap_or(state);
            if ctx.is_air(current) || source {
                if can_replace(ctx, place) {
                    ctx.set(place.0, place.1, place.2, state);
                }
                break;
            }
        }
    }
    true
}
