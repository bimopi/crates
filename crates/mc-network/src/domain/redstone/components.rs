//! Componentes de redstone que reaccionan a la señal: lámpara, antorcha (con
//! quemado), repetidor (retardo y bloqueo), comparador (comparar y restar),
//! botón, placa de presión, observador, puertas, trampillas, puertas de valla y TNT.
//!
//! Cada uno sigue su clase de vanilla: `neighbor_changed` es `neighborChanged` (y,
//! para los vecinos directos, `updateShape`) y `tick` es el tick programado.

use super::super::block_state::{self, tag};
use super::super::facing::{facing_of, Facing};
use super::super::level::BlockLevel;
use super::super::scheduled_ticks::priority;
use super::super::tnt;
use super::super::BlockCoord;
use super::signal::{
    attached_direction, is_conductor, is_diode, is_sturdy_top, plate_signal, SignalView, Signals,
};

/// Vista de señal sobre un mundo de la simulación (conoce la salida de los comparadores).
pub struct View<'a, L: ?Sized>(pub &'a L);

impl<L: BlockLevel + ?Sized> SignalView for View<'_, L> {
    fn state_at(&self, position: BlockCoord) -> i32 {
        self.0.state(position)
    }

    fn comparator_output(&self, position: BlockCoord) -> Option<u8> {
        self.0.sim_ref().comparator_outputs.get(&position).copied()
    }
}

/// Retardo de la lámpara al apagarse.
const LAMP_OFF_DELAY: i32 = 4;
/// Antorcha: retardo, ventana del historial, cambios que la queman y espera al quemarse.
const TORCH_DELAY: i32 = 2;
const TORCH_TOGGLE_WINDOW: i64 = 60;
const TORCH_MAX_TOGGLES: usize = 8;
const TORCH_RESTART_DELAY: i32 = 160;
const COMPARATOR_DELAY: i32 = 2;
const OBSERVER_DELAY: i32 = 2;
/// Botones: piedra 20 tics, madera 30 (`ButtonBlock.ticksToStayPressed`).
const STONE_BUTTON_TICKS: i32 = 20;
const WOODEN_BUTTON_TICKS: i32 = 30;
/// Placas: 20 tics; las de peso, 10.
const PLATE_TICKS: i32 = 20;
/// `DispenserBlock.TRIGGER_DURATION`: 4 tics entre la señal y el disparo.
const DISPENSER_DELAY: i32 = 4;
const WEIGHTED_PLATE_TICKS: i32 = 10;

fn has_neighbor_signal<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord) -> bool {
    Signals::new(&View(level)).has_neighbor_signal(position)
}

fn has_signal<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, dir: Facing) -> bool {
    Signals::new(&View(level)).has_signal(position, dir)
}

/// ¿La cara del bloque aguanta algo pegado? Aproxima `isFaceSturdy`.
fn sturdy(state: i32) -> bool {
    is_conductor(state) || is_sturdy_top(state)
}

/// Qué hace pulsar un componente con la mano: el estado nuevo, o `None` si no cambia.
pub fn use_block(state: i32) -> Option<Option<i32>> {
    let name = block_state::name(state);
    if block_state::in_tag(state, tag::BUTTONS) {
        // Un botón ya pulsado no hace nada hasta que suelta.
        return Some(
            (block_state::get_bool(state, "powered") == Some(false))
                .then(|| block_state::with_bool(state, "powered", true)),
        );
    }
    match name {
        "repeater" => {
            let delay = block_state::get_int(state, "delay").unwrap_or(1);
            Some(Some(block_state::with_int(state, "delay", delay % 4 + 1)))
        }
        "comparator" => {
            let next = if block_state::get(state, "mode") == Some("subtract") {
                "compare"
            } else {
                "subtract"
            };
            Some(Some(block_state::with(state, "mode", next)))
        }
        "iron_trapdoor" => Some(None),
        _ if block_state::in_tag(state, tag::TRAPDOORS)
            || block_state::in_tag(state, tag::FENCE_GATES) =>
        {
            let open = block_state::get_bool(state, "open").unwrap_or(false);
            Some(Some(block_state::with_bool(state, "open", !open)))
        }
        _ => None,
    }
}

/// Reacción de un componente a un vecino que cambió. `from` es la casilla vecina
/// directa que cambió, o `None` si el aviso viene de más lejos. Devuelve `false` si
/// el bloque no es un componente.
pub fn neighbor_changed<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    from: Option<BlockCoord>,
) -> bool {
    let state = level.state(position);
    let name = block_state::name(state);
    match name {
        "redstone_lamp" => lamp_changed(level, position, state),
        "redstone_torch" | "redstone_wall_torch" => {
            let lit = block_state::get_bool(state, "lit") == Some(true);
            if lit == torch_signal(level, position, state) && !level.is_scheduled(position) {
                level.schedule(position, TORCH_DELAY, priority::NORMAL);
            }
        }
        "repeater" | "comparator" => diode_changed(level, position, state),
        "redstone_wire" => {
            if !sturdy(level.state(position.offset((0, -1, 0)))) {
                level.destroy(position, true);
            }
        }
        "observer" => {
            let Some(facing) = facing_of(state) else {
                return true;
            };
            let powered = block_state::get_bool(state, "powered") == Some(true);
            if from == Some(facing.step(position)) && !powered && !level.is_scheduled(position) {
                level.schedule(position, OBSERVER_DELAY, priority::NORMAL);
            }
        }
        "lever" => attached_support(level, position, state),
        "tnt" => {
            if has_neighbor_signal(level, position) {
                level.prime_tnt(position, tnt::PRIMED_FUSE_TICKS);
            }
        }
        // `DispenserBlock.neighborChanged`: con señal (también la del bloque de encima,
        // la "cuasi-conexión") se arma y dispara a los 4 tics; sin ella se desarma.
        "dispenser" | "dropper" => {
            let powered = has_neighbor_signal(level, position)
                || has_neighbor_signal(level, position.offset((0, 1, 0)));
            let triggered = block_state::get_bool(state, "triggered") == Some(true);
            if powered && !triggered {
                level.schedule(position, DISPENSER_DELAY, priority::NORMAL);
                level.set(position, block_state::with_bool(state, "triggered", true));
            } else if !powered && triggered {
                level.set(position, block_state::with_bool(state, "triggered", false));
            }
        }
        _ if block_state::in_tag(state, tag::BUTTONS) => attached_support(level, position, state),
        _ if block_state::in_tag(state, tag::PRESSURE_PLATES) => {
            let below = level.state(position.offset((0, -1, 0)));
            if !sturdy(below) && !block_state::name(below).ends_with("_fence") {
                level.destroy(position, true);
            }
        }
        _ if block_state::in_tag(state, tag::DOORS) => door_changed(level, position, state),
        _ if block_state::in_tag(state, tag::TRAPDOORS)
            || block_state::in_tag(state, tag::FENCE_GATES) =>
        {
            let signal = has_neighbor_signal(level, position);
            if block_state::get_bool(state, "powered") != Some(signal) {
                let opened = block_state::with_bool(state, "open", signal);
                level.set(position, block_state::with_bool(opened, "powered", signal));
            }
        }
        _ => return false,
    }
    true
}

/// El bloque de `position` acaba de cambiar o colocarse (`onPlace`).
pub fn placed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) -> bool {
    let state = level.state(position);
    if block_state::in_tag(state, tag::BUTTONS) {
        if block_state::get_bool(state, "powered") == Some(true) && !level.is_scheduled(position) {
            let ticks = if block_state::in_tag(state, tag::STONE_BUTTONS) {
                STONE_BUTTON_TICKS
            } else {
                WOODEN_BUTTON_TICKS
            };
            level.schedule(position, ticks, priority::NORMAL);
        }
        return true;
    }
    if block_state::in_tag(state, tag::PRESSURE_PLATES) {
        if plate_signal(state) > 0 && !level.is_scheduled(position) {
            level.schedule(position, plate_ticks(state), priority::NORMAL);
        }
        return true;
    }
    if block_state::is(state, "observer") {
        return true;
    }
    neighbor_changed(level, position, None)
}

/// Tick programado de un componente. Devuelve `false` si no le toca a este módulo.
pub fn tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) -> bool {
    let state = level.state(position);
    let name = block_state::name(state);
    match name {
        "redstone_lamp" => {
            if block_state::get_bool(state, "lit") == Some(true)
                && !has_neighbor_signal(level, position)
            {
                level.set(position, block_state::with_bool(state, "lit", false));
            }
        }
        "redstone_torch" | "redstone_wall_torch" => torch_tick(level, position, state),
        "repeater" => repeater_tick(level, position, state),
        "comparator" => comparator_refresh(level, position, state),
        // El disparo lo hace quien tiene el inventario (las entidades de bloque de la
        // fase 6): aquí solo se apunta.
        "dispenser" | "dropper" => level.sim().dispensed.push(position),
        "observer" => {
            if block_state::get_bool(state, "powered") == Some(true) {
                level.set(position, block_state::with_bool(state, "powered", false));
            } else {
                level.set(position, block_state::with_bool(state, "powered", true));
                level.schedule(position, OBSERVER_DELAY, priority::NORMAL);
            }
        }
        _ if block_state::in_tag(state, tag::BUTTONS) => {
            if block_state::get_bool(state, "powered") == Some(true) {
                level.set(position, block_state::with_bool(state, "powered", false));
            }
        }
        _ if block_state::in_tag(state, tag::PRESSURE_PLATES) => {
            if plate_signal(state) > 0 {
                check_pressed(level, position, state);
            }
        }
        _ => return false,
    }
    true
}

/// Una entidad pisa la placa (`entityInside`): si estaba suelta, se comprueba.
pub fn entity_inside<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord) {
    let state = level.state(position);
    if block_state::in_tag(state, tag::PRESSURE_PLATES) && plate_signal(state) == 0 {
        check_pressed(level, position, state);
    }
}

fn plate_ticks(state: i32) -> i32 {
    if block_state::name(state).ends_with("weighted_pressure_plate") {
        WEIGHTED_PLATE_TICKS
    } else {
        PLATE_TICKS
    }
}

/// Fuerza que deberían dar las entidades que pisan la placa (`getSignalStrength`).
fn plate_strength<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> u8 {
    let (all, living) = level.entities_on(position);
    let weighted = |max_weight: u32| -> u8 {
        let count = all.min(max_weight);
        if count == 0 {
            0
        } else {
            (count as f32 / max_weight as f32 * 15.0).ceil() as u8
        }
    };
    match block_state::name(state) {
        "light_weighted_pressure_plate" => weighted(15),
        "heavy_weighted_pressure_plate" => weighted(150),
        _ if block_state::in_tag(state, tag::STONE_PRESSURE_PLATES) => {
            if living > 0 {
                15
            } else {
                0
            }
        }
        _ => {
            if all > 0 {
                15
            } else {
                0
            }
        }
    }
}

/// `checkPressed`: ajusta la fuerza y, si sigue pisada, vuelve a mirar más tarde.
fn check_pressed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let signal = plate_strength(level, position, state);
    if signal != plate_signal(state) {
        let next = if block_state::get_int(state, "power").is_some() {
            block_state::with_int(state, "power", i32::from(signal))
        } else {
            block_state::with_bool(state, "powered", signal > 0)
        };
        level.set(position, next);
        // Como `updateNeighbours`: también el bloque de debajo, que la placa alimenta fuerte.
        level.notify(position.offset((0, -1, 0)));
    }
    if signal > 0 {
        level.schedule(position, plate_ticks(state), priority::NORMAL);
    }
}

fn lamp_changed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let lit = block_state::get_bool(state, "lit") == Some(true);
    let powered = has_neighbor_signal(level, position);
    if lit && !powered {
        if !level.is_scheduled(position) {
            level.schedule(position, LAMP_OFF_DELAY, priority::NORMAL);
        }
    } else if !lit && powered {
        level.set(position, block_state::with_bool(state, "lit", true));
    }
}

/// ¿Le llega señal al bloque que sostiene la antorcha? (`hasNeighborSignal` de la antorcha)
fn torch_signal<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> bool {
    if block_state::is(state, "redstone_wall_torch") {
        let Some(facing) = facing_of(state) else {
            return false;
        };
        let toward_wall = facing.opposite();
        has_signal(level, toward_wall.step(position), toward_wall)
    } else {
        has_signal(level, position.offset((0, -1, 0)), Facing::Down)
    }
}

/// `isToggledTooFrequently`: ocho cambios en tres segundos queman la antorcha.
fn toggled_too_frequently<L: BlockLevel + ?Sized>(
    level: &mut L,
    position: BlockCoord,
    add: bool,
) -> bool {
    let now = level.game_time();
    let sim = level.sim();
    if add {
        sim.torch_toggles.push((position, now));
    }
    sim.torch_toggles
        .iter()
        .filter(|(at, _)| *at == position)
        .count()
        >= TORCH_MAX_TOGGLES
}

fn torch_tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let signal = torch_signal(level, position, state);
    let now = level.game_time();
    level
        .sim()
        .torch_toggles
        .retain(|(_, when)| now - when <= TORCH_TOGGLE_WINDOW);
    if block_state::get_bool(state, "lit") == Some(true) {
        if signal {
            level.set(position, block_state::with_bool(state, "lit", false));
            if toggled_too_frequently(level, position, true) {
                level.schedule(position, TORCH_RESTART_DELAY, priority::NORMAL);
            }
        }
    } else if !signal && !toggled_too_frequently(level, position, false) {
        level.set(position, block_state::with_bool(state, "lit", true));
    }
}

/// Entrada trasera de un diodo (`DiodeBlock.getInputSignal`).
fn diode_input<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> u8 {
    let Some(facing) = facing_of(state) else {
        return 0;
    };
    let target = facing.step(position);
    let input = Signals::new(&View(level)).signal(target, facing);
    if input >= 15 {
        return input;
    }
    let target_state = level.state(target);
    let wire = if block_state::is(target_state, "redstone_wire") {
        block_state::get_int(target_state, "power").unwrap_or(0) as u8
    } else {
        0
    };
    input.max(wire)
}

/// Entrada lateral (`getAlternateSignal`): el repetidor solo mira diodos.
fn diode_side_input<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> u8 {
    let Some(facing) = facing_of(state) else {
        return 0;
    };
    let only_diodes = block_state::is(state, "repeater");
    let view = View(level);
    let signals = Signals::new(&view);
    let clockwise = facing.clockwise();
    let counter = facing.counter_clockwise();
    signals
        .control_input(clockwise.step(position), clockwise, only_diodes)
        .max(signals.control_input(counter.step(position), counter, only_diodes))
}

fn repeater_delay(state: i32) -> i32 {
    block_state::get_int(state, "delay").unwrap_or(1) * 2
}

/// `shouldPrioritize`: el diodo alimenta a otro diodo que no lo mira de frente.
fn diode_prioritized<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> bool {
    let Some(facing) = facing_of(state) else {
        return false;
    };
    let output = facing.opposite();
    let front = level.state(output.step(position));
    is_diode(front) && facing_of(front) != Some(output)
}

fn comparator_output<L: BlockLevel + ?Sized>(level: &L, position: BlockCoord, state: i32) -> u8 {
    let input = diode_input(level, position, state);
    if input == 0 {
        return 0;
    }
    let side = diode_side_input(level, position, state);
    if side > input {
        0
    } else if block_state::get(state, "mode") == Some("subtract") {
        input - side
    } else {
        input
    }
}

fn diode_should_turn_on<L: BlockLevel + ?Sized>(
    level: &L,
    position: BlockCoord,
    state: i32,
) -> bool {
    let input = diode_input(level, position, state);
    if !block_state::is(state, "comparator") {
        return input > 0;
    }
    if input == 0 {
        return false;
    }
    let side = diode_side_input(level, position, state);
    input > side || (input == side && block_state::get(state, "mode") != Some("subtract"))
}

fn diode_changed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    if !is_sturdy_top(level.state(position.offset((0, -1, 0)))) {
        level.destroy(position, true);
        return;
    }
    let powered = block_state::get_bool(state, "powered") == Some(true);
    if block_state::is(state, "comparator") {
        if level.is_scheduled(position) {
            return;
        }
        let output = comparator_output(level, position, state);
        let stored = level
            .sim_ref()
            .comparator_outputs
            .get(&position)
            .copied()
            .unwrap_or(0);
        if output != stored || powered != diode_should_turn_on(level, position, state) {
            let urgency = if diode_prioritized(level, position, state) {
                priority::HIGH
            } else {
                priority::NORMAL
            };
            level.schedule(position, COMPARATOR_DELAY, urgency);
        }
        return;
    }
    // Repetidor: el bloqueo cambia con la entrada lateral (`updateShape`).
    let locked = diode_side_input(level, position, state) > 0;
    let mut state = state;
    if block_state::get_bool(state, "locked") != Some(locked) {
        state = block_state::with_bool(state, "locked", locked);
        level.set(position, state);
    }
    if locked {
        return;
    }
    let should = diode_should_turn_on(level, position, state);
    if powered != should && !level.is_scheduled(position) {
        let urgency = if diode_prioritized(level, position, state) {
            priority::EXTREMELY_HIGH
        } else if powered {
            priority::VERY_HIGH
        } else {
            priority::HIGH
        };
        level.schedule(position, repeater_delay(state), urgency);
    }
}

fn repeater_tick<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    if block_state::get_bool(state, "locked") == Some(true) {
        return;
    }
    let powered = block_state::get_bool(state, "powered") == Some(true);
    let should = diode_should_turn_on(level, position, state);
    if powered && !should {
        level.set(position, block_state::with_bool(state, "powered", false));
    } else if !powered {
        level.set(position, block_state::with_bool(state, "powered", true));
        if !should {
            // El pulso dura al menos el retardo, como vanilla.
            level.schedule(position, repeater_delay(state), priority::VERY_HIGH);
        }
    }
}

/// `refreshOutputState` del comparador.
fn comparator_refresh<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let output = comparator_output(level, position, state);
    let old = level
        .sim()
        .comparator_outputs
        .insert(position, output)
        .unwrap_or(0);
    let compare = block_state::get(state, "mode") != Some("subtract");
    if old != output || compare {
        let should = diode_should_turn_on(level, position, state);
        let powered = block_state::get_bool(state, "powered") == Some(true);
        if powered != should {
            level.set(position, block_state::with_bool(state, "powered", should));
        }
        // La salida puede cambiar sin cambiar el estado: se avisa al bloque de delante.
        level.notify(position);
    }
}

/// Puerta: cualquiera de las dos mitades alimentada la abre (`DoorBlock.neighborChanged`).
fn door_changed<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let other = if block_state::get(state, "half") == Some("lower") {
        position.offset((0, 1, 0))
    } else {
        position.offset((0, -1, 0))
    };
    let signal = has_neighbor_signal(level, position) || has_neighbor_signal(level, other);
    if block_state::get_bool(state, "powered") == Some(signal) {
        return;
    }
    let apply = |door: i32| {
        block_state::with_bool(
            block_state::with_bool(door, "powered", signal),
            "open",
            signal,
        )
    };
    let other_state = level.state(other);
    level.set(position, apply(state));
    if block_state::same_block(other_state, state) {
        level.set(other, apply(other_state));
    }
}

/// Palanca o botón: se cae si desaparece el bloque al que está pegado.
fn attached_support<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, state: i32) {
    let Some(attached) = attached_direction(state) else {
        return;
    };
    let support = attached.opposite().step(position);
    if !sturdy(level.state(support)) {
        level.destroy(position, true);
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

    fn lever(level: &mut TestLevel, position: BlockCoord, powered: bool) {
        let state = block_state::with(block_state::default_state("lever"), "face", "floor");
        level.set(position, block_state::with_bool(state, "powered", powered));
    }

    fn run(level: &mut TestLevel, ticks: u32) {
        for _ in 0..ticks {
            block_update::run_tick(level);
        }
    }

    fn lit(level: &TestLevel, position: BlockCoord) -> bool {
        block_state::get_bool(level.state(position), "lit") == Some(true)
    }

    fn powered(level: &TestLevel, position: BlockCoord) -> bool {
        block_state::get_bool(level.state(position), "powered") == Some(true)
    }

    #[test]
    fn a_lamp_lights_at_once_and_turns_off_four_ticks_later() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let lamp = at(0, 1, 0);
        level.named(lamp, "redstone_lamp");
        lever(&mut level, at(1, 1, 0), true);
        run(&mut level, 1);
        assert!(lit(&level, lamp));
        lever(&mut level, at(1, 1, 0), false);
        run(&mut level, 4);
        assert!(lit(&level, lamp), "sigue encendida durante el retardo");
        run(&mut level, 1);
        assert!(!lit(&level, lamp));
    }

    #[test]
    fn a_torch_on_a_powered_block_turns_off_and_burns_out_when_clocked() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let support = at(0, 1, 0);
        let torch = at(0, 2, 0);
        level.named(support, "stone");
        level.set(torch, block_state::default_state("redstone_torch"));
        lever(&mut level, at(1, 1, 0), false);
        run(&mut level, 3);
        assert!(lit(&level, torch));
        // Palanca pegada a la piedra: la alimenta fuerte y la antorcha se apaga a los 2 tics.
        let wall_lever = block_state::with_bool(
            block_state::with(
                block_state::with(block_state::default_state("lever"), "face", "wall"),
                "facing",
                "east",
            ),
            "powered",
            true,
        );
        level.set(at(1, 1, 0), wall_lever);
        run(&mut level, 1);
        assert!(lit(&level, torch));
        run(&mut level, 2);
        assert!(!lit(&level, torch));
        // Ocho apagados en menos de 60 tics la queman: deja de encenderse.
        let mut toggles = 1;
        for _ in 0..20 {
            let state = level.state(at(1, 1, 0));
            let flipped = block_state::with_bool(state, "powered", !powered(&level, at(1, 1, 0)));
            level.set(at(1, 1, 0), flipped);
            run(&mut level, 3);
            if !powered(&level, at(1, 1, 0)) && lit(&level, torch) {
                toggles += 1;
            }
        }
        assert!(toggles < 10, "se quema antes de diez ciclos: {toggles}");
        // Apagada la palanca, a los 160 tics vuelve a encenderse.
        level.set(
            at(1, 1, 0),
            block_state::with_bool(wall_lever, "powered", false),
        );
        run(&mut level, 200);
        assert!(lit(&level, torch));
    }

    fn repeater(facing: &str, delay: i32) -> i32 {
        block_state::with_int(
            block_state::with(block_state::default_state("repeater"), "facing", facing),
            "delay",
            delay,
        )
    }

    #[test]
    fn a_repeater_waits_its_delay_and_a_side_repeater_locks_it() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        // Entrada al oeste (x=-1), salida al este: `facing` apunta a la entrada.
        let diode = at(0, 1, 0);
        level.set(diode, repeater("west", 2));
        let lamp = at(1, 1, 0);
        level.named(lamp, "redstone_lamp");
        lever(&mut level, at(-1, 1, 0), true);
        run(&mut level, 4);
        assert!(!powered(&level, diode), "retardo de 2 = 4 tics");
        run(&mut level, 1);
        assert!(powered(&level, diode));
        run(&mut level, 1);
        assert!(lit(&level, lamp));

        // Un repetidor encendido que entra por el lado lo bloquea.
        let side = at(0, 1, 1);
        level.named(at(0, 1, 2), "redstone_block");
        level.set(side, repeater("south", 1));
        run(&mut level, 2);
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(diode), "locked"),
            Some(true)
        );
        lever(&mut level, at(-1, 1, 0), false);
        run(&mut level, 10);
        assert!(powered(&level, diode), "bloqueado conserva la salida");
    }

    fn comparator(mode: &str) -> i32 {
        block_state::with(
            block_state::with(block_state::default_state("comparator"), "facing", "west"),
            "mode",
            mode,
        )
    }

    /// Línea de polvo desde `from` hacia `dir`, con un bloque de redstone al final: el
    /// polvo de `from` queda con potencia `power`.
    fn dust_line(level: &mut TestLevel, from: BlockCoord, dir: Facing, power: i32) {
        let length = 16 - power;
        for step in 0..length {
            level.set(
                dir.step_by(from, step),
                block_state::default_state("redstone_wire"),
            );
        }
        level.set(
            dir.step_by(from, length),
            block_state::default_state("redstone_block"),
        );
    }

    #[test]
    fn a_comparator_compares_and_subtracts() {
        for (mode, side_power, expected) in [
            ("compare", 10, 15u8),
            ("compare", 15, 15),
            ("subtract", 6, 9),
        ] {
            let mut level = TestLevel {
                floor: 1,
                ..TestLevel::default()
            };
            let diode = at(0, 1, 0);
            level.set(diode, comparator(mode));
            level.named(at(-1, 1, 0), "redstone_block");
            dust_line(&mut level, at(0, 1, 1), Facing::South, side_power);
            run(&mut level, 4);
            let wire = block_state::get_int(level.state(at(0, 1, 1)), "power");
            assert_eq!(wire, Some(side_power));
            let output = level.sim.comparator_outputs.get(&diode).copied();
            assert_eq!(output, Some(expected), "{mode} con lado {side_power}");
            assert!(powered(&level, diode));
            // La señal sale por delante (al este) con esa fuerza.
            let view = View(&level);
            let signals = Signals::new(&view);
            assert_eq!(signals.signal(diode, Facing::West), expected);
        }
        // Comparar con el lado más fuerte que la entrada: apagado.
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let diode = at(0, 1, 0);
        level.set(diode, comparator("compare"));
        dust_line(&mut level, at(-1, 1, 0), Facing::West, 5);
        dust_line(&mut level, at(0, 1, 1), Facing::South, 9);
        run(&mut level, 4);
        assert!(!powered(&level, diode));
        assert_eq!(
            level
                .sim
                .comparator_outputs
                .get(&diode)
                .copied()
                .unwrap_or(0),
            0
        );
    }

    #[test]
    fn buttons_stay_pressed_twenty_or_thirty_ticks() {
        for (name, ticks) in [("stone_button", 20u32), ("oak_button", 30)] {
            let mut level = TestLevel::default();
            let support = at(0, 1, 0);
            level.named(support, "stone");
            let button = block_state::with(block_state::default_state(name), "face", "floor");
            let position = at(0, 2, 0);
            level.put(position, button);
            let pressed = use_block(button).flatten().expect("se pulsa");
            level.set(position, pressed);
            run(&mut level, ticks - 1);
            assert!(powered(&level, position), "{name}");
            assert!(
                use_block(level.state(position)) == Some(None),
                "pulsado no se repite"
            );
            run(&mut level, 2);
            assert!(!powered(&level, position), "{name}");
        }
    }

    #[test]
    fn a_pressure_plate_follows_what_stands_on_it() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let plate = at(0, 1, 0);
        level.named(plate, "stone_pressure_plate");
        let lamp = at(0, -1, 0);
        level.put(lamp, block_state::default_state("redstone_lamp"));
        // Un objeto no pulsa la de piedra; un jugador sí.
        level.entities.insert(plate, (1, 0));
        entity_inside(&mut level, plate);
        assert!(!powered(&level, plate));
        level.entities.insert(plate, (1, 1));
        entity_inside(&mut level, plate);
        assert!(powered(&level, plate));
        run(&mut level, 2);
        assert!(
            lit(&level, lamp),
            "la placa alimenta fuerte el bloque de debajo"
        );
        level.entities.clear();
        run(&mut level, 25);
        assert!(!powered(&level, plate));

        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let weighted = at(0, 1, 0);
        level.named(weighted, "light_weighted_pressure_plate");
        level.entities.insert(weighted, (4, 0));
        entity_inside(&mut level, weighted);
        assert_eq!(
            block_state::get_int(level.state(weighted), "power"),
            Some(4)
        );
    }

    #[test]
    fn iron_doors_and_trapdoors_open_with_power() {
        let mut level = TestLevel {
            floor: 1,
            ..TestLevel::default()
        };
        let lower = at(0, 1, 0);
        let door = block_state::default_state("iron_door");
        let lower_state = block_state::with(door, "half", "lower");
        let upper_state = block_state::with(door, "half", "upper");
        level.put(lower, lower_state);
        level.put(at(0, 2, 0), upper_state);
        let trapdoor = at(3, 1, 0);
        level.named(trapdoor, "iron_trapdoor");
        level.named(at(1, 2, 0), "redstone_block");
        level.sim.note_change(at(1, 2, 0));
        level.named(at(4, 1, 0), "redstone_block");
        level.sim.note_change(at(4, 1, 0));
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(lower), "open"),
            Some(true)
        );
        assert_eq!(
            block_state::get_bool(level.state(at(0, 2, 0)), "open"),
            Some(true)
        );
        assert_eq!(
            block_state::get_bool(level.state(trapdoor), "open"),
            Some(true)
        );
        // A mano no se abre la trampilla de hierro; la de roble sí.
        assert_eq!(use_block(level.state(trapdoor)), Some(None));
        let oak = block_state::default_state("oak_trapdoor");
        let opened = use_block(oak).flatten().expect("se abre");
        assert_eq!(block_state::get_bool(opened, "open"), Some(true));
        level.set(at(1, 2, 0), 0);
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(lower), "open"),
            Some(false)
        );
    }

    #[test]
    fn an_observer_pulses_when_the_watched_block_changes() {
        let mut level = TestLevel::default();
        let observer = at(0, 1, 0);
        // Mira al este (x=1) y emite al oeste (x=-1).
        level.put(
            observer,
            block_state::with(block_state::default_state("observer"), "facing", "east"),
        );
        let lamp = at(-1, 1, 0);
        level.named(lamp, "redstone_lamp");
        run(&mut level, 2);
        level.named(at(1, 1, 0), "stone");
        level.sim.note_change(at(1, 1, 0));
        run(&mut level, 3);
        assert!(powered(&level, observer));
        assert!(lit(&level, lamp));
        run(&mut level, 2);
        assert!(!powered(&level, observer));
    }

    #[test]
    fn a_powered_dispenser_fires_once_per_pulse() {
        let mut level = TestLevel::default();
        let dropper = at(0, 1, 0);
        level.named(dropper, "dropper");
        level.set(at(1, 1, 0), block_state::default_state("redstone_block"));
        run(&mut level, 1);
        assert_eq!(
            block_state::get_bool(level.state(dropper), "triggered"),
            Some(true)
        );
        assert!(level.sim.dispensed.is_empty(), "dispara a los 4 tics");
        run(&mut level, 5);
        assert_eq!(level.sim.dispensed, vec![dropper]);
        run(&mut level, 10);
        assert_eq!(level.sim.dispensed.len(), 1, "un pulso, un disparo");
    }

    #[test]
    fn powered_tnt_is_primed() {
        let mut level = TestLevel::default();
        let tnt = at(0, 1, 0);
        level.named(tnt, "tnt");
        level.set(at(1, 1, 0), block_state::default_state("redstone_block"));
        run(&mut level, 1);
        assert_eq!(level.state(tnt), 0);
        assert_eq!(level.sim.primed, vec![(tnt, tnt::PRIMED_FUSE_TICKS)]);
    }
}
