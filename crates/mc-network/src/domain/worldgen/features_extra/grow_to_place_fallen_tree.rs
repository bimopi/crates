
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

#[cfg(test)]
mod tests {
    use super::*;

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
