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
    if super::super::heightmap::is_air(state) {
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
        if super::super::heightmap::is_air(next_state) {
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
            if super::super::heightmap::is_air(next_state)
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
            if super::super::heightmap::is_air(next_state) {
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
include!("piston/can_pull_to_honey_drags_its_own.rs");
