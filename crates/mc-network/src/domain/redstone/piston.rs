//! Pistones normales y pegajosos (`PistonBaseBlock` y `PistonStructureResolver`).
//!
//! Diferencias con vanilla: el movimiento es instantáneo (sin el bloque
//! `moving_piston` ni la animación de dos tics) y solo se empuja en línea recta: los
//! bloques de slime y miel se mueven como cualquier otro, sin arrastrar a sus vecinos.

use super::super::block_state::{self, PushReaction};
use super::super::block_breaking;
use super::super::facing::{facing_of, Facing};
use super::super::flat_world::BLOCK_STATE_AIR;
use super::super::fluid;
use super::super::level::BlockLevel;
use super::super::BlockCoord;
use super::components::View;
use super::signal::Signals;

/// Bloques que empuja un pistón como mucho (`PistonStructureResolver.MAX_PUSH_DEPTH`).
pub const MAX_PUSH: usize = 12;

fn is_base(state: i32) -> bool {
    matches!(block_state::name(state), "piston" | "sticky_piston")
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

/// Qué pasa con el bloque de `state` al empujarlo hacia `direction` (`isPushable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Push {
    Move,
    Break,
    Stop,
}

fn push_kind<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32, direction: Facing, pulling: bool) -> Push {
    if !level.in_world(position) {
        return Push::Stop;
    }
    if state == BLOCK_STATE_AIR {
        return Push::Move;
    }
    let edge = direction.step(position);
    if !level.in_world(edge) && direction.offset().1 != 0 {
        return Push::Stop;
    }
    if is_base(state) {
        // Un pistón extendido no se mueve; uno recogido, sí.
        return if block_state::get_bool(state, "extended") == Some(true) {
            Push::Stop
        } else {
            Push::Move
        };
    }
    if fluid::is_fluid(state) {
        return Push::Break;
    }
    if block_breaking::block_breaking(state).is_some_and(|block| block.hardness < 0.0) {
        return Push::Stop;
    }
    let Some(block) = block_state::block(state) else {
        return Push::Stop;
    };
    match block.push_reaction() {
        PushReaction::Immovable => Push::Stop,
        PushReaction::Popped => {
            if pulling {
                Push::Stop
            } else {
                Push::Break
            }
        }
        PushReaction::PushOnly if pulling => Push::Stop,
        _ if block.has_block_entity() => Push::Stop,
        _ => Push::Move,
    }
}

/// Bloques que se mueven y que se rompen al extender, o `None` si algo lo impide.
fn resolve<L: BlockLevel + ?Sized>(level: &L, piston: BlockCoord, facing: Facing) -> Option<(Vec<BlockCoord>, Option<BlockCoord>)> {
    let mut moved = Vec::new();
    let mut cell = facing.step(piston);
    loop {
        let state = level.state(cell);
        if state == BLOCK_STATE_AIR {
            return Some((moved, None));
        }
        match push_kind(level, cell, state, facing, false) {
            Push::Stop => return None,
            Push::Break => return Some((moved, Some(cell))),
            Push::Move => {}
        }
        moved.push(cell);
        if moved.len() > MAX_PUSH {
            return None;
        }
        cell = facing.step(cell);
    }
}

fn head_state(base: i32, facing: Facing) -> i32 {
    let head = block_state::with(block_state::default_state("piston_head"), "facing", facing.name());
    let kind = if block_state::is(base, "sticky_piston") {
        "sticky"
    } else {
        "normal"
    };
    block_state::with_bool(block_state::with(head, "type", kind), "short", false)
}

/// `checkIfExtend`: el pistón sale si tiene señal y vuelve si la pierde.
pub fn check<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) {
    let state = level.state(position);
    let Some(facing) = facing_of(state) else {
        return;
    };
    let extended = block_state::get_bool(state, "extended") == Some(true);
    let signal = powered(level, position, facing);
    if signal && !extended {
        extend(level, position, state, facing);
    } else if !signal && extended {
        retract(level, position, state, facing);
    }
}

fn extend<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32, facing: Facing) {
    let Some((moved, broken)) = resolve(level, position, facing) else {
        return;
    };
    if let Some(cell) = broken {
        level.destroy(cell, true);
    }
    // De lejos a cerca: cada bloque ocupa la casilla siguiente.
    let states: Vec<i32> = moved.iter().map(|&cell| level.state(cell)).collect();
    for (cell, moved_state) in moved.iter().zip(&states).rev() {
        level.set(facing.step(*cell), *moved_state);
    }
    level.set(position, block_state::with_bool(state, "extended", true));
    level.set(facing.step(position), head_state(state, facing));
}

fn retract<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32, facing: Facing) {
    let head = facing.step(position);
    level.set(position, block_state::with_bool(state, "extended", false));
    if block_state::is(level.state(head), "piston_head") {
        level.set(head, BLOCK_STATE_AIR);
    }
    if !block_state::is(state, "sticky_piston") {
        return;
    }
    // El pegajoso arrastra el bloque de delante de la cabeza, si se puede mover.
    let pulled = facing.step(head);
    let pulled_state = level.state(pulled);
    if pulled_state == BLOCK_STATE_AIR || fluid::is_fluid(pulled_state) {
        return;
    }
    if push_kind(level, pulled, pulled_state, facing.opposite(), true) == Push::Move {
        level.set(pulled, BLOCK_STATE_AIR);
        level.set(head, pulled_state);
    }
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
            if block_state::get_bool(state, "extended") == Some(true) {
                let head = level.state(facing.step(position));
                if !block_state::is(head, "piston_head") || facing_of(head) != Some(facing) {
                    level.set(position, block_state::with_bool(state, "extended", false));
                    return true;
                }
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

    fn run(level: &mut TestLevel, ticks: u32) {
        for _ in 0..ticks {
            block_update::run_tick(level);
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
        run(&mut level, 1);
        assert_eq!(block_state::get_bool(level.state(base), "extended"), Some(true));
        assert!(block_state::is(level.state(at(1, 5, 0)), "piston_head"));
        for x in 2..=4 {
            assert!(block_state::is(level.state(at(x, 5, 0)), "cobblestone"), "x={x}");
        }
        level.set(at(0, 6, 0), BLOCK_STATE_AIR);
        run(&mut level, 1);
        assert_eq!(block_state::get_bool(level.state(base), "extended"), Some(false));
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
        run(&mut level, 1);
        assert_eq!(block_state::get_bool(level.state(base), "extended"), Some(false));

        let mut level = TestLevel::default();
        level.set(base, piston("piston", "east"));
        level.named(at(1, 5, 0), "stone");
        level.named(at(2, 5, 0), "obsidian");
        level.set(at(0, 6, 0), block_state::default_state("redstone_block"));
        run(&mut level, 1);
        assert_eq!(block_state::get_bool(level.state(base), "extended"), Some(false));

        // Doce sí entran, y la antorcha del final se rompe y suelta su objeto.
        let mut level = TestLevel::default();
        level.set(base, piston("piston", "east"));
        for x in 1..=12 {
            level.named(at(x, 5, 0), "stone");
        }
        let torch = level.named(at(13, 5, 0), "torch");
        level.set(at(0, 6, 0), block_state::default_state("redstone_block"));
        run(&mut level, 1);
        assert_eq!(block_state::get_bool(level.state(base), "extended"), Some(true));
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
        run(&mut level, 1);
        assert!(block_state::is(level.state(at(0, 6, 0)), "piston_head"));
        assert!(block_state::is(level.state(at(0, 7, 0)), "dirt"));
        level.set(at(1, 5, 0), BLOCK_STATE_AIR);
        run(&mut level, 1);
        assert!(block_state::is(level.state(at(0, 6, 0)), "dirt"));
        assert_eq!(level.state(at(0, 7, 0)), BLOCK_STATE_AIR);
    }

    #[test]
    fn breaking_the_head_retracts_the_base() {
        let mut level = TestLevel::default();
        let base = at(0, 5, 0);
        level.set(base, piston("piston", "east"));
        level.set(at(0, 4, 0), block_state::default_state("redstone_block"));
        run(&mut level, 1);
        assert!(block_state::is(level.state(at(1, 5, 0)), "piston_head"));
        level.set(at(0, 4, 0), BLOCK_STATE_AIR);
        level.set(at(1, 5, 0), BLOCK_STATE_AIR);
        run(&mut level, 1);
        assert_eq!(block_state::get_bool(level.state(base), "extended"), Some(false));
    }
}
