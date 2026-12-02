
pub(crate) fn place_spring(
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

pub(crate) fn place_disk(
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

pub(crate) fn place_block_blob(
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
pub(crate) fn place_freeze_top_layer(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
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
pub(crate) fn place_monster_room(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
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

pub(crate) fn place_geode(ctx: &mut Ctx<'_, '_>, config: &GeodeConfig, origin: Pos) -> bool {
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
