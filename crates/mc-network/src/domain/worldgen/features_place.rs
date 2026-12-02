//! Colocación de menas, columnas, lagos, manantiales, discos, rocas, hielo,
//! mazmorras y geodas. El despacho vive en `features`.

use super::features::GeodeConfig;
use super::model::{BlockPredicate, BlockSet, Ctx, IntProvider, RuleTest, StateProvider};
use super::random::BitRandom;
use super::region::HeightmapKind;

type Pos = (i32, i32, i32);

// Menas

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
pub(crate) fn place_ore(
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
pub(crate) fn place_scattered_ore(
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
pub(crate) fn place_simple_block(
    ctx: &mut Ctx<'_, '_>,
    provider: &StateProvider,
    origin: Pos,
) -> bool {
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
pub(crate) fn place_block_column(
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

pub(crate) fn place_lake(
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
include!("features_place/place_spring_to_place_geode.rs");
