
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
    if !level.can_spread_fire_around(position) {
        return;
    }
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
            if level.is_empty(target) {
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
        if !super::heightmap::is_air(side) && !fluid::is_fluid(side) && dampening(side) == 15 {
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

fn chorus_plant_state<L: BlockLevel + ?Sized>(level: &L, pos: BlockCoord) -> i32 {
    let mut state = block_state::default_state("chorus_plant");
    let connects = |dx: i32, dy: i32, dz: i32, down: bool| {
        let neighbor = level.state(pos.offset((dx, dy, dz)));
        block_state::is(neighbor, "chorus_plant")
            || block_state::is(neighbor, "chorus_flower")
            || (down && block_state::is(neighbor, "end_stone"))
    };
    for (prop, dx, dy, dz, down) in [
        ("down", 0, -1, 0, true),
        ("up", 0, 1, 0, false),
        ("north", 0, 0, -1, false),
        ("east", 1, 0, 0, false),
        ("south", 0, 0, 1, false),
        ("west", -1, 0, 0, false),
    ] {
        let val = if connects(dx, dy, dz, down) { "true" } else { "false" };
        state = block_state::with(state, prop, val);
    }
    state
}

/// `ChorusFlowerBlock.randomTick` y `growTree`: crece hacia arriba o ramifica (`age` 0..5).
fn grow_chorus_flower<L: BlockLevel + ?Sized>(level: &mut L, pos: BlockCoord, state: i32) {
    let above = pos.offset((0, 1, 0));
    if !level.is_empty(above) || !level.in_world(above) {
        return;
    }
    let age = block_state::get_int(state, "age").unwrap_or(0);
    if age >= 5 {
        return;
    }
    let mut grow_up = false;
    let mut pillar_on_support = false;
    let below = level.state(pos.offset((0, -1, 0)));
    if block_state::is(below, "end_stone") {
        grow_up = true;
    } else if block_state::is(below, "chorus_plant") {
        let mut height = 1;
        for _ in 0..4 {
            let test = level.state(pos.offset((0, -(height + 1), 0)));
            if !block_state::is(test, "chorus_plant") {
                if block_state::is(test, "end_stone") {
                    pillar_on_support = true;
                }
                break;
            }
            height += 1;
        }
        if height < 2 || height <= level.random().next_int(if pillar_on_support { 5 } else { 4 }) {
            grow_up = true;
        }
    } else if below == BLOCK_STATE_AIR {
        grow_up = true;
    }
    let dirs = [(0, -1), (1, 0), (0, 1), (-1, 0)];
    let all_empty = |lvl: &L, at: BlockCoord, ignore: Option<(i32, i32)>| {
        dirs.into_iter()
            .all(|d| Some(d) == ignore || lvl.is_empty(at.offset((d.0, 0, d.1))))
    };
    let flower = block_state::default_state("chorus_flower");
    if grow_up && all_empty(level, above, None) && level.is_empty(pos.offset((0, 2, 0))) {
        level.set(above, block_state::with_int(flower, "age", age));
        let plant = chorus_plant_state(level, pos);
        level.set(pos, plant);
        let below_pos = pos.offset((0, -1, 0));
        if block_state::is(level.state(below_pos), "chorus_plant") {
            let updated = chorus_plant_state(level, below_pos);
            level.set(below_pos, updated);
        }
    } else if age < 4 {
        let mut attempts = level.random().next_int(4);
        if pillar_on_support {
            attempts += 1;
        }
        let mut branched = false;
        for _ in 0..attempts {
            let dir = dirs[level.random().next_int(4) as usize];
            let target = pos.offset((dir.0, 0, dir.1));
            if level.is_empty(target)
                && level.is_empty(target.offset((0, -1, 0)))
                && all_empty(level, target, Some((-dir.0, -dir.1)))
            {
                level.set(target, block_state::with_int(flower, "age", age + 1));
                branched = true;
            }
        }
        if branched {
            let plant = chorus_plant_state(level, pos);
            level.set(pos, plant);
            let below_pos = pos.offset((0, -1, 0));
            if block_state::is(level.state(below_pos), "chorus_plant") {
                let updated = chorus_plant_state(level, below_pos);
                level.set(below_pos, updated);
            }
        } else {
            level.set(pos, block_state::with_int(state, "age", 5));
        }
    } else {
        level.set(pos, block_state::with_int(state, "age", 5));
    }
}
