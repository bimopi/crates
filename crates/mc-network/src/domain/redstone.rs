use std::collections::{HashMap, HashSet, VecDeque};

use super::redstone_states::{is_lever_powered, is_wire, wire_state};
use super::BlockCoord;

/// Cambio de estado que hay que aplicar al propagar la energía.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub position: BlockCoord,
    pub state: i32,
}

/// Vecinos horizontales en el orden de `redstone_wire`: este, norte, sur, oeste.
const HORIZONTAL: [(i32, i32, i32); 4] = [(1, 0, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0)];
/// Los seis vecinos de un bloque.
const NEIGHBOURS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];
/// Potencia del polvo junto a una palanca encendida.
const MAX_POWER: u8 = 15;

/// Recalcula la energía de todo el polvo conectado con `origin` (la posición
/// cambiada y sus vecinos horizontales) y devuelve los estados que cambian.
pub fn refresh(origin: BlockCoord, state_at: impl Fn(BlockCoord) -> i32) -> Vec<Change> {
    let is_wire_at = |position: BlockCoord| is_wire(state_at(position));

    let mut starts = Vec::new();
    if is_wire_at(origin) {
        starts.push(origin);
    }
    for &delta in &NEIGHBOURS {
        let neighbour = origin.offset(delta);
        if is_wire_at(neighbour) {
            starts.push(neighbour);
        }
        for &side in &HORIZONTAL {
            let wire = neighbour.offset(side);
            if is_wire_at(wire) {
                starts.push(wire);
            }
        }
    }

    let mut members = Vec::new();
    let mut seen = HashSet::new();
    let mut pending = starts;
    while let Some(position) = pending.pop() {
        if !seen.insert(position) {
            continue;
        }
        members.push(position);
        for &side in &HORIZONTAL {
            let next = position.offset(side);
            if is_wire_at(next) {
                pending.push(next);
            }
        }
    }

    let mut levels: HashMap<BlockCoord, u8> = HashMap::new();
    let mut queue = VecDeque::new();
    for &position in &members {
        let lit = NEIGHBOURS
            .iter()
            .any(|&delta| is_lever_powered(state_at(position.offset(delta))));
        if lit {
            levels.insert(position, MAX_POWER);
            queue.push_back(position);
        }
    }
    while let Some(position) = queue.pop_front() {
        let level = levels[&position];
        if level == 0 {
            continue;
        }
        for &side in &HORIZONTAL {
            let next = position.offset(side);
            if is_wire_at(next) && !levels.contains_key(&next) {
                levels.insert(next, level - 1);
                queue.push_back(next);
            }
        }
    }

    let mut changes = Vec::new();
    for &position in &members {
        let level = levels.get(&position).copied().unwrap_or(0);
        let sides = HORIZONTAL.map(|side| is_wire_at(position.offset(side)));
        let Some(state) = wire_state(level, sides) else {
            continue;
        };
        if state != state_at(position) {
            changes.push(Change { position, state });
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::flat_world::BLOCK_STATE_AIR;
    use crate::domain::redstone_states::{wire_power, LEVER_POWERED, LEVER_UNPOWERED, WIRE_STATES};

    type World = HashMap<BlockCoord, i32>;

    fn line(from: i32, to: i32) -> Vec<BlockCoord> {
        (from..=to).map(|x| BlockCoord::new(x, 0, 0)).collect()
    }

    /// Pone polvo sin energía en `cells`, con las conexiones que le tocan.
    fn place_dust(world: &mut World, cells: &[BlockCoord]) {
        for &cell in cells {
            let sides = HORIZONTAL.map(|side| cells.contains(&cell.offset(side)));
            world.insert(cell, wire_state(0, sides).expect("estado de polvo"));
        }
    }

    fn state(world: &World, position: BlockCoord) -> i32 {
        world.get(&position).copied().unwrap_or(BLOCK_STATE_AIR)
    }

    fn run(world: &mut World, origin: BlockCoord) {
        let changes = refresh(origin, |position| state(world, position));
        for change in changes {
            world.insert(change.position, change.state);
        }
    }

    fn power_at(world: &World, position: BlockCoord) -> u8 {
        wire_power(state(world, position)).expect("polvo de redstone")
    }

    #[test]
    fn dust_next_to_a_lever_loses_one_level_per_block() {
        let mut world = World::new();
        let lever = BlockCoord::new(-1, 0, 0);
        world.insert(lever, LEVER_POWERED[0]);
        let dust = line(0, 4);
        place_dust(&mut world, &dust);

        run(&mut world, lever);

        let powers: Vec<u8> = dust.iter().map(|&p| power_at(&world, p)).collect();
        assert_eq!(powers, vec![15, 14, 13, 12, 11]);
    }

    #[test]
    fn dust_is_off_beyond_fifteen_blocks() {
        let mut world = World::new();
        let lever = BlockCoord::new(-1, 0, 0);
        world.insert(lever, LEVER_POWERED[0]);
        let dust = line(0, 19);
        place_dust(&mut world, &dust);

        run(&mut world, lever);

        for (distance, &position) in dust.iter().enumerate() {
            assert_eq!(
                power_at(&world, position),
                15u8.saturating_sub(distance as u8)
            );
        }
        assert_eq!(power_at(&world, BlockCoord::new(15, 0, 0)), 0);
    }

    #[test]
    fn turning_the_lever_off_unpowers_the_line() {
        let mut world = World::new();
        let lever = BlockCoord::new(-1, 0, 0);
        world.insert(lever, LEVER_POWERED[0]);
        let dust = line(0, 4);
        place_dust(&mut world, &dust);
        run(&mut world, lever);

        world.insert(lever, LEVER_UNPOWERED[0]);
        run(&mut world, lever);

        for &position in &dust {
            assert_eq!(power_at(&world, position), 0);
        }
    }

    #[test]
    fn breaking_a_dust_cuts_the_line() {
        let mut world = World::new();
        let lever = BlockCoord::new(-1, 0, 0);
        world.insert(lever, LEVER_POWERED[0]);
        place_dust(&mut world, &line(0, 4));
        run(&mut world, lever);

        let broken = BlockCoord::new(2, 0, 0);
        world.insert(broken, BLOCK_STATE_AIR);
        run(&mut world, broken);

        assert_eq!(power_at(&world, BlockCoord::new(1, 0, 0)), 14);
        assert_eq!(power_at(&world, BlockCoord::new(3, 0, 0)), 0);
        assert_eq!(power_at(&world, BlockCoord::new(4, 0, 0)), 0);
    }

    #[test]
    fn every_side_combination_has_a_state() {
        for power in 0..=15 {
            for mask in 0..16u8 {
                let sides = [0, 1, 2, 3].map(|bit| (mask & (1 << bit)) != 0);
                assert!(
                    wire_state(power, sides).is_some(),
                    "potencia {power}, lados {sides:?}"
                );
            }
        }
    }

    #[test]
    fn wire_table_is_sorted_by_id() {
        assert_eq!(WIRE_STATES.len(), 1296);
        for pair in WIRE_STATES.windows(2) {
            assert!(pair[0].2 < pair[1].2);
        }
    }
}
