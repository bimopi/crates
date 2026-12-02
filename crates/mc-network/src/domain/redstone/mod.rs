//! Redstone de 26.3: el polvo (`RedStoneWireBlock` con `DefaultRedstoneWireEvaluator`),
//! la señal (`signal`), los componentes que reaccionan a ella (`components`) y los
//! pistones (`piston`).

pub mod components;
pub mod piston;
pub mod signal;

use std::collections::{BinaryHeap, HashMap, HashSet};

use super::block_state;
use super::facing::{facing_of, Facing};
use super::BlockCoord;
use signal::{is_conductor, is_signal_source, is_sturdy_top, SignalView, Signals};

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
/// Una red de polvo más grande se recalcula en trozos: evita congelar el tic.
const MAX_NETWORK: usize = 4096;

fn is_wire(state: i32) -> bool {
    block_state::is(state, "redstone_wire")
}

/// Recalcula la energía de todo el polvo conectado con `origin` (la posición
/// cambiada y sus vecinos) y devuelve los estados que cambian.
pub fn refresh(origin: BlockCoord, state_at: impl Fn(BlockCoord) -> i32) -> Vec<Change> {
    refresh_view(origin, &state_at)
}

/// Como `refresh`, sobre cualquier vista (la que conoce la salida de los comparadores).
pub fn refresh_view<V: SignalView + ?Sized>(origin: BlockCoord, view: &V) -> Vec<Change> {
    let is_wire_at = |position: BlockCoord| is_wire(view.state_at(position));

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
    if starts.is_empty() {
        return Vec::new();
    }

    // La red: polvo unido de lado, o en diagonal subiendo o bajando un escalón.
    let mut members = Vec::new();
    let mut links: HashMap<BlockCoord, Vec<BlockCoord>> = HashMap::new();
    let mut seen = HashSet::new();
    let mut pending = starts;
    while let Some(position) = pending.pop() {
        if !seen.insert(position) || members.len() >= MAX_NETWORK {
            continue;
        }
        members.push(position);
        let near = wire_links(view, position);
        pending.extend(near.iter().copied());
        links.insert(position, near);
    }

    // Potencia: la señal que entra de fuera del polvo, y un nivel menos por paso.
    let outside = Signals::without_wires(view);
    let mut levels: HashMap<BlockCoord, u8> = HashMap::new();
    let mut queue = BinaryHeap::new();
    for &position in &members {
        let source = outside.best_neighbor_signal(position);
        levels.insert(position, source);
        if source > 0 {
            queue.push((source, position.x, position.y, position.z));
        }
    }
    while let Some((level, x, y, z)) = queue.pop() {
        let position = BlockCoord::new(x, y, z);
        if levels.get(&position).copied().unwrap_or(0) != level || level <= 1 {
            continue;
        }
        for &next in links.get(&position).map(Vec::as_slice).unwrap_or(&[]) {
            let Some(current) = levels.get_mut(&next) else {
                continue;
            };
            if *current < level - 1 {
                *current = level - 1;
                queue.push((level - 1, next.x, next.y, next.z));
            }
        }
    }

    let mut changes = Vec::new();
    for &position in &members {
        let current = view.state_at(position);
        let level = levels.get(&position).copied().unwrap_or(0);
        let powered = block_state::with_int(current, "power", i32::from(level));
        let state = connection_state(view, position, powered);
        if state != current {
            changes.push(Change { position, state });
        }
    }
    changes
}

/// Polvo vecino del que `position` recibe señal (`getIncomingWireSignal`).
fn wire_links<V: SignalView + ?Sized>(view: &V, position: BlockCoord) -> Vec<BlockCoord> {
    let mut near = Vec::new();
    let above_conducts = is_conductor(view.state_at(position.offset((0, 1, 0))));
    for side in Facing::HORIZONTAL {
        let neighbour = side.step(position);
        let state = view.state_at(neighbour);
        if is_wire(state) {
            near.push(neighbour);
        }
        if is_conductor(state) {
            let up = neighbour.offset((0, 1, 0));
            if !above_conducts && is_wire(view.state_at(up)) {
                near.push(up);
            }
        } else {
            let down = neighbour.offset((0, -1, 0));
            if is_wire(view.state_at(down)) {
                near.push(down);
            }
        }
    }
    near
}

/// ¿El polvo se conecta hacia este bloque? (`shouldRedstoneWireConnectTo`)
fn should_connect(state: i32, dir: Option<Facing>) -> bool {
    match block_state::name(state) {
        "redstone_wire" => true,
        "repeater" => {
            let facing = facing_of(state);
            dir.is_some_and(|dir| facing == Some(dir) || facing == Some(dir.opposite()))
        }
        "observer" => dir.is_some() && facing_of(state) == dir,
        _ => is_signal_source(state) && dir.is_some(),
    }
}

/// Conexión del polvo hacia un lado: nada, de lado o subiendo (`getConnectingSide`).
fn connecting_side<V: SignalView + ?Sized>(
    view: &V,
    position: BlockCoord,
    dir: Facing,
    can_connect_up: bool,
) -> &'static str {
    let relative = dir.step(position);
    let relative_state = view.state_at(relative);
    if can_connect_up {
        let placeable_above = block_state::name(relative_state).ends_with("_trapdoor")
            || is_sturdy_top(relative_state);
        if placeable_above && should_connect(view.state_at(relative.offset((0, 1, 0))), None) {
            return if is_conductor(relative_state) {
                "up"
            } else {
                "side"
            };
        }
    }
    let connects = should_connect(relative_state, Some(dir))
        || (!is_conductor(relative_state)
            && should_connect(view.state_at(relative.offset((0, -1, 0))), None));
    if connects {
        "side"
    } else {
        "none"
    }
}

/// Forma del polvo según sus vecinos (`getConnectionState`): un punto suelto sigue
/// siendo punto; con una sola conexión la línea se prolonga al lado contrario y sin
/// ninguna queda en cruz.
pub fn connection_state<V: SignalView + ?Sized>(view: &V, position: BlockCoord, state: i32) -> i32 {
    let sides = |state: i32| {
        Facing::HORIZONTAL.map(|dir| block_state::get(state, dir.name()) != Some("none"))
    };
    let was_dot = sides(state).iter().all(|connected| !connected);
    let can_connect_up = !is_conductor(view.state_at(position.offset((0, 1, 0))));
    let mut result = state;
    for dir in Facing::HORIZONTAL {
        result = block_state::with(
            result,
            dir.name(),
            connecting_side(view, position, dir, can_connect_up),
        );
    }
    let [north, east, south, west] = sides(result);
    if was_dot && !(north || east || south || west) {
        return result;
    }
    let north_south_empty = !north && !south;
    let east_west_empty = !east && !west;
    if !west && north_south_empty {
        result = block_state::with(result, "west", "side");
    }
    if !east && north_south_empty {
        result = block_state::with(result, "east", "side");
    }
    if !north && east_west_empty {
        result = block_state::with(result, "north", "side");
    }
    if !south && east_west_empty {
        result = block_state::with(result, "south", "side");
    }
    result
}

/// Polvo recién colocado: vanilla parte de la cruz, así un polvo suelto alimenta sus
/// cuatro lados en vez de quedarse en un punto.
pub fn placed_wire(state: i32) -> i32 {
    if !is_wire(state) {
        return state;
    }
    Facing::HORIZONTAL.into_iter().fold(state, |result, dir| {
        block_state::with(result, dir.name(), "side")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::flat_world::BLOCK_STATE_AIR;
    use crate::domain::redstone_states::{
        wire_power, wire_state, LEVER_POWERED, LEVER_UNPOWERED, WIRE_STATES,
    };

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
