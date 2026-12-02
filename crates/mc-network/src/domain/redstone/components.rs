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
include!("components/lamp_changed_to_attached_support.rs");
include!("components/at_to_powered_tnt_is_primed.rs");
