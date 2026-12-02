
fn can_pull<L: BlockLevel + ?Sized>(
    level: &L,
    position: BlockCoord,
    state: i32,
    direction: Facing,
) -> bool {
    if state == BLOCK_STATE_AIR
        || !is_pushable(
            level,
            position,
            state,
            direction.opposite(),
            false,
            direction,
        )
    {
        return false;
    }
    let reaction = block_state::block(state).map(|block| block.push_reaction());
    reaction == Some(PushReaction::Normal) || is_base(state)
}

fn finish<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, source_becomes_air: bool) {
    let Some(moving) = level.sim().moving_pistons.remove(&position) else {
        return;
    };
    if !block_state::is(level.state(position), "moving_piston") {
        return;
    }
    let state = if source_becomes_air && moving.source {
        BLOCK_STATE_AIR
    } else {
        moving.moved_state
    };
    level.set(position, state);
}

fn queue_event<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, id: i32) {
    if level
        .sim()
        .piston_events
        .iter()
        .any(|&(cell, _)| cell == position)
    {
        return;
    }
    level.sim().piston_events.push((position, id));
}

fn retract_event<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, facing: Facing) -> i32 {
    let ahead = relative(position, facing, 2);
    let state = level.state(ahead);
    let same_way = block_state::is(state, "moving_piston") && facing_of(state) == Some(facing);
    if same_way {
        if let Some(moving) = level.sim_ref().moving_pistons.get(&ahead) {
            if moving.extending
                && (moving.progress < 0.5 || moving.last_ticked == level.game_time())
            {
                return 2;
            }
        }
    }
    1
}

/// `checkIfExtend`: programa el `blockEvent`. El movimiento ocurre al vaciar la cola.
pub fn check<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) {
    let state = level.state(position);
    let Some(facing) = facing_of(state) else {
        return;
    };
    let extended = block_state::get_bool(state, "extended") == Some(true);
    let signal = powered(level, position, facing);
    if signal && !extended {
        let mut resolver = Resolver::new(position, facing, true);
        if resolver.resolve(level) {
            queue_event(level, position, 0);
        }
    } else if !signal && extended {
        let id = retract_event(level, position, facing);
        queue_event(level, position, id);
    }
}

/// Vacía los `blockEvent` de pistón pendientes. Lo llama el paso de bloques.
pub fn drain_events<L: BlockLevel + ?Sized>(level: &mut L) -> bool {
    let events = std::mem::take(&mut level.sim().piston_events);
    if events.is_empty() {
        return false;
    }
    for (position, id) in events {
        trigger(level, position, id);
    }
    true
}

fn trigger<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, id: i32) {
    let state = level.state(position);
    if !is_base(state) {
        return;
    }
    let Some(facing) = facing_of(state) else {
        return;
    };
    let signal = powered(level, position, facing);
    if signal && (id == 1 || id == 2) {
        level.set(position, block_state::with_bool(state, "extended", true));
        return;
    }
    if !signal && id == 0 {
        return;
    }
    if id == 0 {
        if move_blocks(level, position, facing, true) {
            let state = level.state(position);
            if is_base(state) {
                level.set(position, block_state::with_bool(state, "extended", true));
            }
        }
        return;
    }
    let head = facing.step(position);
    finish(level, head, true);
    let retracted = block_state::with_bool(state, "extended", false);
    let sticky = block_state::is(state, "sticky_piston");
    level.set(position, moving_state(facing, sticky));
    remember(level, position, retracted, facing, false, true);
    if sticky {
        let ahead = relative(position, facing, 2);
        let ahead_state = level.state(ahead);
        let interrupted = block_state::is(ahead_state, "moving_piston")
            && level
                .sim_ref()
                .moving_pistons
                .get(&ahead)
                .is_some_and(|moving| moving.extending && facing_from(moving.facing) == facing);
        if interrupted {
            finish(level, ahead, true);
        } else if id == 1 && can_pull(level, ahead, ahead_state, facing) {
            move_blocks(level, position, facing, false);
        } else if block_state::is(level.state(head), "piston_head") {
            level.set(head, BLOCK_STATE_AIR);
        }
    } else if block_state::is(level.state(head), "piston_head") {
        level.set(head, BLOCK_STATE_AIR);
    }
}

/// Avanza cada `moving_piston`. A los dos tics el progreso llega a 1 y al siguiente se asienta.
pub fn tick_moving<L: BlockLevel + ?Sized>(level: &mut L) {
    let positions: Vec<BlockCoord> = level.sim().moving_pistons.keys().copied().collect();
    let now = level.game_time();
    for position in positions {
        let Some(mut moving) = level.sim().moving_pistons.get(&position).copied() else {
            continue;
        };
        if !block_state::is(level.state(position), "moving_piston") {
            level.sim().moving_pistons.remove(&position);
            continue;
        }
        if moving.progress >= 1.0 {
            let state = moving.moved_state;
            level.sim().moving_pistons.remove(&position);
            level.set(position, state);
            continue;
        }
        moving.last_ticked = now;
        moving.progress = (moving.progress + 0.5).min(1.0);
        level.sim().moving_pistons.insert(position, moving);
    }
}

fn front_attached<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, facing: Facing) -> bool {
    let front = facing.step(position);
    let state = level.state(front);
    if block_state::is(state, "piston_head") && facing_of(state) == Some(facing) {
        return true;
    }
    block_state::is(state, "moving_piston") && facing_of(state) == Some(facing)
}

/// La cabeza desaparece sin su base, y la base se recoge sin su cabeza.
pub fn check_parts<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) -> bool {
    let state = level.state(position);
    let name = block_state::name(state);
    let Some(facing) = facing_of(state) else {
        return false;
    };
    match name {
        "piston_head" => {
            let base = level.state(facing.opposite().step(position));
            let attached = is_base(base)
                && facing_of(base) == Some(facing)
                && block_state::get_bool(base, "extended") == Some(true);
            if !attached {
                level.set(position, BLOCK_STATE_AIR);
            }
            true
        }
        "piston" | "sticky_piston" => {
            if block_state::get_bool(state, "extended") == Some(true)
                && !front_attached(level, position, facing)
            {
                level.set(position, block_state::with_bool(state, "extended", false));
                return true;
            }
            check(level, position);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::block_update;
    use super::super::super::level::test_level::TestLevel;
    use super::*;

    fn at(x: i32, y: i32, z: i32) -> BlockCoord {
        BlockCoord::new(x, y, z)
    }

    fn piston(name: &str, facing: &str) -> i32 {
        block_state::with(block_state::default_state(name), "facing", facing)
    }

    fn settle(level: &mut TestLevel) {
        for _ in 0..8 {
            let pending =
                !level.sim.moving_pistons.is_empty() || !level.sim.piston_events.is_empty();
            block_update::run_tick(level);
            if !pending && level.sim.moving_pistons.is_empty() && level.sim.piston_events.is_empty()
            {
                break;
            }
        }
    }

    #[test]
    fn a_piston_pushes_a_line_and_retracts() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("piston", "east"));
        for x in 1..=3 {
            level.named(at(x, 5, 0), "cobblestone");
        }
        level.set(at(0, 6, 0), block_state::default_state("redstone_block"));
        block_update::run_tick(&mut level);
        assert!(block_state::is(level.state(at(1, 5, 0)), "moving_piston"));
        assert!(level.sim.moving_pistons.contains_key(&at(1, 5, 0)));
        settle(&mut level);
        assert_eq!(
            block_state::get_bool(level.state(base), "extended"),
            Some(true)
        );
        assert!(block_state::is(level.state(at(1, 5, 0)), "piston_head"));
        for x in 2..=4 {
            assert!(
                block_state::is(level.state(at(x, 5, 0)), "cobblestone"),
                "x={x}"
            );
        }
        level.set(at(0, 6, 0), BLOCK_STATE_AIR);
        settle(&mut level);
        assert_eq!(
            block_state::get_bool(level.state(base), "extended"),
            Some(false)
        );
        assert_eq!(level.state(at(1, 5, 0)), BLOCK_STATE_AIR);
        assert!(block_state::is(level.state(at(2, 5, 0)), "cobblestone"));
    }

    #[test]
    fn thirteen_blocks_or_obsidian_stop_the_push_and_plants_break() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("piston", "east"));
        for x in 1..=13 {
            level.named(at(x, 5, 0), "stone");
        }
        level.set(at(0, 6, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert_eq!(
            block_state::get_bool(level.state(base), "extended"),
            Some(false)
        );

        let mut level = TestLevel::default();
        level.set(base, piston("piston", "east"));
        level.named(at(1, 5, 0), "stone");
        level.named(at(2, 5, 0), "obsidian");
        level.set(at(0, 6, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert_eq!(
            block_state::get_bool(level.state(base), "extended"),
            Some(false)
        );

        // Doce sí entran, y la antorcha del final se rompe y suelta su objeto.
        let mut level = TestLevel::default();
        level.set(base, piston("piston", "east"));
        for x in 1..=12 {
            level.named(at(x, 5, 0), "stone");
        }
        let torch = level.named(at(13, 5, 0), "torch");
        level.set(at(0, 6, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert_eq!(
            block_state::get_bool(level.state(base), "extended"),
            Some(true)
        );
        assert!(block_state::is(level.state(at(13, 5, 0)), "stone"));
        assert!(level.sim.broken.contains(&(at(13, 5, 0), torch)));
    }

    #[test]
    fn a_sticky_piston_pulls_the_block_back() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("sticky_piston", "up"));
        level.named(at(0, 6, 0), "dirt");
        level.set(at(1, 5, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert!(block_state::is(level.state(at(0, 6, 0)), "piston_head"));
        assert!(block_state::is(level.state(at(0, 7, 0)), "dirt"));
        level.set(at(1, 5, 0), BLOCK_STATE_AIR);
        settle(&mut level);
        assert!(block_state::is(level.state(at(0, 6, 0)), "dirt"));
        assert_eq!(level.state(at(0, 7, 0)), BLOCK_STATE_AIR);
    }

    #[test]
    fn breaking_the_head_retracts_the_base() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("piston", "east"));
        level.set(at(0, 4, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert!(block_state::is(level.state(at(1, 5, 0)), "piston_head"));
        level.set(at(0, 4, 0), BLOCK_STATE_AIR);
        level.set(at(1, 5, 0), BLOCK_STATE_AIR);
        settle(&mut level);
        assert_eq!(
            block_state::get_bool(level.state(base), "extended"),
            Some(false)
        );
    }

    #[test]
    fn slime_drags_a_side_block_and_honey_does_not_stick_to_slime() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("piston", "east"));
        level.named(at(1, 5, 0), "slime_block");
        level.named(at(1, 6, 0), "dirt");
        level.set(at(0, 4, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert!(block_state::is(level.state(at(1, 5, 0)), "piston_head"));
        assert!(block_state::is(level.state(at(2, 5, 0)), "slime_block"));
        assert!(block_state::is(level.state(at(2, 6, 0)), "dirt"));

        let mut level = TestLevel::default();
        level.set(base, piston("piston", "east"));
        level.named(at(1, 5, 0), "slime_block");
        level.named(at(1, 6, 0), "honey_block");
        level.set(at(0, 4, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert!(block_state::is(level.state(at(2, 5, 0)), "slime_block"));
        assert!(
            block_state::is(level.state(at(1, 6, 0)), "honey_block"),
            "la miel no se pega al slime"
        );
    }

    #[test]
    fn a_sticky_piston_pulls_a_slime_and_its_side_block() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("sticky_piston", "east"));
        level.named(at(1, 5, 0), "slime_block");
        level.named(at(1, 6, 0), "cobblestone");
        level.set(at(0, 4, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert!(block_state::is(level.state(at(2, 5, 0)), "slime_block"));
        assert!(block_state::is(level.state(at(2, 6, 0)), "cobblestone"));
        level.set(at(0, 4, 0), BLOCK_STATE_AIR);
        settle(&mut level);
        assert!(block_state::is(level.state(at(1, 5, 0)), "slime_block"));
        assert!(block_state::is(level.state(at(1, 6, 0)), "cobblestone"));
        assert_eq!(level.state(at(2, 5, 0)), BLOCK_STATE_AIR);
        assert_eq!(level.state(at(2, 6, 0)), BLOCK_STATE_AIR);
    }

    #[test]
    fn honey_drags_its_own_neighbour() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("piston", "east"));
        level.named(at(1, 5, 0), "honey_block");
        level.named(at(1, 5, 1), "oak_planks");
        level.set(at(0, 6, 0), block_state::default_state("redstone_block"));
        settle(&mut level);
        assert!(block_state::is(level.state(at(2, 5, 0)), "honey_block"));
        assert!(block_state::is(level.state(at(2, 5, 1)), "oak_planks"));
    }
}
