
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
