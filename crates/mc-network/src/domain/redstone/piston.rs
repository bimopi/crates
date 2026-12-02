//! Pistones normales y pegajosos (`PistonBaseBlock`, `PistonStructureResolver` y
//! `PistonMovingBlockEntity`).
//!
//! El movimiento dura dos tics: la casilla queda en `moving_piston` y al tercero
//! aparece el bloque. El slime y la miel arrastran a sus vecinos, menos entre sí.
//! No empujan entidades.

use super::super::block_breaking;
use super::super::block_state::{self, PushReaction};
use super::super::facing::{facing_of, Facing};
use super::super::flat_world::{BLOCK_STATE_AIR, MIN_Y, WORLD_HEIGHT};
use super::super::level::BlockLevel;
use super::super::scheduled_ticks::MovingPiston;
use super::super::BlockCoord;
use super::components::View;
use super::signal::Signals;

/// Bloques que empuja un pistón como mucho (`PistonStructureResolver.MAX_PUSH_DEPTH`).
pub const MAX_PUSH: usize = 12;

const MAX_Y: i32 = MIN_Y + WORLD_HEIGHT as i32 - 1;

fn is_base(state: i32) -> bool {
    matches!(block_state::name(state), "piston" | "sticky_piston")
}

fn is_sticky_block(state: i32) -> bool {
    matches!(block_state::name(state), "slime_block" | "honey_block")
}

/// La miel y el slime no se pegan entre sí (`canStickToEachOther`).
fn can_stick(state: i32, other: i32) -> bool {
    let left = block_state::name(state);
    let right = block_state::name(other);
    if (left == "honey_block" && right == "slime_block")
        || (left == "slime_block" && right == "honey_block")
    {
        return false;
    }
    is_sticky_block(state) || is_sticky_block(other)
}

fn facing_index(facing: Facing) -> u8 {
    Facing::ALL
        .iter()
        .position(|dir| *dir == facing)
        .unwrap_or(0) as u8
}

fn facing_from(index: u8) -> Facing {
    Facing::ALL
        .get(index as usize)
        .copied()
        .unwrap_or(Facing::Down)
}

fn relative(mut position: BlockCoord, facing: Facing, steps: i32) -> BlockCoord {
    let (dx, dy, dz) = facing.offset();
    position.x += dx * steps;
    position.y += dy * steps;
    position.z += dz * steps;
    position
}

/// ¿El pistón recibe señal? (`getNeighborSignal`, con la conexión "cuasi" del bloque de encima)
pub fn powered<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, facing: Facing) -> bool {
    let view = View(level);
    let signals = Signals::new(&view);
    for dir in Facing::ALL {
        if dir != facing && signals.has_signal(dir.step(position), dir) {
            return true;
        }
    }
    if signals.has_signal(position, Facing::Down) {
        return true;
    }
    let above = position.offset((0, 1, 0));
    Facing::ALL
        .into_iter()
        .any(|dir| dir != Facing::Down && signals.has_signal(dir.step(above), dir))
}

/// `PistonBaseBlock.isPushable`.
fn is_pushable<L: BlockLevel + ?Sized>(
    level: &L,
    position: BlockCoord,
    state: i32,
    direction: Facing,
    allow_destroy: bool,
    connection: Facing,
) -> bool {
    if !level.in_world(position) {
        return false;
    }
    if state == BLOCK_STATE_AIR {
        return true;
    }
    if direction == Facing::Down && position.y == MIN_Y {
        return false;
    }
    if direction == Facing::Up && position.y == MAX_Y {
        return false;
    }
    if !is_base(state) {
        if block_breaking::block_breaking(state).is_some_and(|block| block.hardness < 0.0) {
            return false;
        }
        let Some(block) = block_state::block(state) else {
            return false;
        };
        match block.push_reaction() {
            PushReaction::Immovable => return false,
            PushReaction::Popped => return allow_destroy,
            PushReaction::PushOnly => return direction == connection,
            PushReaction::Normal => {}
        }
    } else if block_state::get_bool(state, "extended") == Some(true) {
        return false;
    }
    block_state::block(state).is_none_or(|block| !block.has_block_entity())
}

struct Resolver {
    piston: BlockCoord,
    extending: bool,
    push_direction: Facing,
    piston_direction: Facing,
    to_push: Vec<BlockCoord>,
    to_destroy: Vec<BlockCoord>,
}

impl Resolver {
    fn new(piston: BlockCoord, direction: Facing, extending: bool) -> Self {
        let push_direction = if extending {
            direction
        } else {
            direction.opposite()
        };
        Self {
            piston,
            extending,
            push_direction,
            piston_direction: direction,
            to_push: Vec::new(),
            to_destroy: Vec::new(),
        }
    }

    fn start(&self) -> BlockCoord {
        relative(
            self.piston,
            self.piston_direction,
            if self.extending { 1 } else { 2 },
        )
    }

    fn resolve<L: BlockLevel + ?Sized>(&mut self, level: &L) -> bool {
        let start = self.start();
        let next = level.state(start);
        if !is_pushable(
            level,
            start,
            next,
            self.push_direction,
            false,
            self.piston_direction,
        ) {
            if self.extending
                && block_state::block(next)
                    .is_some_and(|block| block.push_reaction() == PushReaction::Popped)
            {
                self.to_destroy.push(start);
                return true;
            }
            return false;
        }
        if !self.add_block_line(level, start, self.push_direction) {
            return false;
        }
        let mut index = 0;
        while index < self.to_push.len() {
            let pos = self.to_push[index];
            if is_sticky_block(level.state(pos)) && !self.add_branching_blocks(level, pos) {
                return false;
            }
            index += 1;
        }
        true
    }

    fn add_block_line<L: BlockLevel + ?Sized>(
        &mut self,
        level: &L,
        start: BlockCoord,
        direction: Facing,
    ) -> bool {
        let mut next_state = level.state(start);
        if next_state == BLOCK_STATE_AIR {
            return true;
        }
        if !is_pushable(
            level,
            start,
            next_state,
            self.push_direction,
            false,
            direction,
        ) {
            return true;
        }
        if start == self.piston || self.to_push.contains(&start) {
            return true;
        }
        let mut block_count: i32 = 1;
        if block_count as usize + self.to_push.len() > MAX_PUSH {
            return false;
        }
        while is_sticky_block(next_state) {
            let pos = relative(start, self.push_direction.opposite(), block_count);
            let previous = next_state;
            next_state = level.state(pos);
            if next_state == BLOCK_STATE_AIR
                || !can_stick(previous, next_state)
                || !is_pushable(
                    level,
                    pos,
                    next_state,
                    self.push_direction,
                    false,
                    self.push_direction.opposite(),
                )
                || pos == self.piston
            {
                break;
            }
            block_count += 1;
            if block_count as usize + self.to_push.len() > MAX_PUSH {
                return false;
            }
        }
        let mut blocks_added = 0;
        for step in (0..block_count).rev() {
            self.to_push
                .push(relative(start, self.push_direction.opposite(), step));
            blocks_added += 1;
        }
        let mut step = 1;
        loop {
            let pos = relative(start, self.push_direction, step);
            if let Some(collision) = self.to_push.iter().position(|cell| *cell == pos) {
                reorder(&mut self.to_push, blocks_added, collision);
                let last = collision + blocks_added;
                for index in 0..=last {
                    let block_pos = self.to_push[index];
                    if is_sticky_block(level.state(block_pos))
                        && !self.add_branching_blocks(level, block_pos)
                    {
                        return false;
                    }
                }
                return true;
            }
            next_state = level.state(pos);
            if next_state == BLOCK_STATE_AIR {
                return true;
            }
            if !is_pushable(
                level,
                pos,
                next_state,
                self.push_direction,
                true,
                self.push_direction,
            ) || pos == self.piston
            {
                return false;
            }
            if block_state::block(next_state)
                .is_some_and(|block| block.push_reaction() == PushReaction::Popped)
            {
                self.to_destroy.push(pos);
                return true;
            }
            if self.to_push.len() >= MAX_PUSH {
                return false;
            }
            self.to_push.push(pos);
            blocks_added += 1;
            step += 1;
        }
    }

    fn add_branching_blocks<L: BlockLevel + ?Sized>(
        &mut self,
        level: &L,
        from: BlockCoord,
    ) -> bool {
        let from_state = level.state(from);
        for direction in Facing::ALL {
            if direction == self.push_direction || direction == self.push_direction.opposite() {
                continue;
            }
            let neighbour = direction.step(from);
            if can_stick(level.state(neighbour), from_state)
                && !self.add_block_line(level, neighbour, direction)
            {
                return false;
            }
        }
        true
    }
}

fn reorder(list: &mut Vec<BlockCoord>, blocks_added: usize, collision: usize) {
    let head = list[..collision].to_vec();
    let last = list[list.len() - blocks_added..].to_vec();
    let middle = list[collision..list.len() - blocks_added].to_vec();
    list.clear();
    list.extend(head);
    list.extend(last);
    list.extend(middle);
}

fn head_state(base: i32, facing: Facing) -> i32 {
    let head = block_state::with(
        block_state::default_state("piston_head"),
        "facing",
        facing.name(),
    );
    let kind = if block_state::is(base, "sticky_piston") {
        "sticky"
    } else {
        "normal"
    };
    block_state::with_bool(block_state::with(head, "type", kind), "short", false)
}

fn moving_state(facing: Facing, sticky: bool) -> i32 {
    let state = block_state::with(
        block_state::default_state("moving_piston"),
        "facing",
        facing.name(),
    );
    block_state::with(state, "type", if sticky { "sticky" } else { "normal" })
}

fn remember<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    moved_state: i32,
    facing: Facing,
    extending: bool,
    source: bool,
) {
    level.sim().moving_pistons.insert(
        position,
        MovingPiston {
            moved_state,
            facing: facing_index(facing),
            extending,
            source,
            progress: 0.0,
            last_ticked: -1,
        },
    );
}

/// `moveBlocks`: deja `moving_piston` en cada destino. El bloque real llega en `tick_moving`.
fn move_blocks<L: BlockLevel + ?Sized>(
    level: &mut L,
    piston: BlockCoord,
    direction: Facing,
    extending: bool,
) -> bool {
    let arm = direction.step(piston);
    if !extending && block_state::is(level.state(arm), "piston_head") {
        level.sim().moving_pistons.remove(&arm);
        level.set(arm, BLOCK_STATE_AIR);
    }
    let mut resolver = Resolver::new(piston, direction, extending);
    if !resolver.resolve(level) {
        return false;
    }
    let to_push = resolver.to_push;
    let to_destroy = resolver.to_destroy;
    let states: Vec<i32> = to_push.iter().map(|cell| level.state(*cell)).collect();
    for cell in to_destroy.iter().rev() {
        level.sim().moving_pistons.remove(cell);
        level.destroy(*cell, true);
    }
    let push = if extending {
        direction
    } else {
        direction.opposite()
    };
    let mut clear: Vec<BlockCoord> = to_push.clone();
    for (index, origin) in to_push.iter().enumerate().rev() {
        let dest = push.step(*origin);
        clear.retain(|cell| *cell != dest);
        level.set(dest, moving_state(direction, false));
        remember(level, dest, states[index], direction, extending, false);
    }
    if extending {
        let base = level.state(piston);
        clear.retain(|cell| *cell != arm);
        level.set(
            arm,
            moving_state(direction, block_state::is(base, "sticky_piston")),
        );
        remember(
            level,
            arm,
            head_state(base, direction),
            direction,
            true,
            true,
        );
    }
    for cell in clear {
        level.sim().moving_pistons.remove(&cell);
        level.set(cell, BLOCK_STATE_AIR);
    }
    true
}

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
