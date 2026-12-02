//! Señal de redstone como `SignalGetter` de vanilla.
//!
//! Convención de direcciones: `dir` apunta desde quien pregunta hacia el bloque que
//! emite. `signal(pos, dir)` es la señal que recibe la casilla `pos - dir` del bloque
//! en `pos`. Una señal fuerte (`strong`) atraviesa el bloque conductor que toca; una
//! débil solo llega al vecino. Un conductor (bloque sólido opaco) devuelve la mayor
//! señal fuerte que le entra.

use super::super::block_state::{self, tag};
use super::super::facing::{facing_of, Facing};
use super::super::flat_world::BLOCK_STATE_AIR;
use super::super::{fluid, foliage, light, BlockCoord};

/// Lo que la señal necesita leer del mundo.
pub trait SignalView {
    fn state_at(&self, position: BlockCoord) -> i32;
    /// Salida guardada de un comparador; `None` si no se conoce.
    fn comparator_output(&self, _position: BlockCoord) -> Option<u8> {
        None
    }
}

impl<F: Fn(BlockCoord) -> i32> SignalView for F {
    fn state_at(&self, position: BlockCoord) -> i32 {
        self(position)
    }
}

/// ¿Conduce la redstone? Bloque sólido y opaco, salvo los marcados en el registro.
pub fn is_conductor(state: i32) -> bool {
    let Some(block) = block_state::block(state) else {
        return false;
    };
    if block.always_conductor() {
        return true;
    }
    if block.never_conductor() || state == BLOCK_STATE_AIR || fluid::is_fluid(state) {
        return false;
    }
    light::state_light(state).1 == 15 && !foliage::passes_through(state) && !is_signal_source(state)
}

/// ¿La cara de arriba aguanta polvo, repetidores o placas? (`isFaceSturdy(UP)`)
pub fn is_sturdy_top(state: i32) -> bool {
    if is_conductor(state) {
        return true;
    }
    let name = block_state::name(state);
    if name.ends_with("glass") || name.ends_with("_ice") || name == "ice" || name == "hopper" {
        return true;
    }
    if block_state::in_tag(state, tag::LEAVES) {
        return true;
    }
    if name.ends_with("_slab") {
        return block_state::get(state, "type") != Some("bottom");
    }
    if name.ends_with("_stairs") {
        return block_state::get(state, "half") == Some("top");
    }
    // Bloques llenos que no conducen (piedra luminosa, redstone, observador, pistones...).
    matches!(
        name,
        "redstone_block"
            | "observer"
            | "piston"
            | "sticky_piston"
            | "glowstone"
            | "sea_lantern"
            | "tnt"
            | "redstone_lamp"
            | "target"
            | "dispenser"
            | "dropper"
    ) && block_state::get_bool(state, "extended") != Some(true)
}

/// ¿Emite señal? (`isSignalSource`)
pub fn is_signal_source(state: i32) -> bool {
    let name = block_state::name(state);
    matches!(
        name,
        "lever"
            | "redstone_torch"
            | "redstone_wall_torch"
            | "redstone_block"
            | "redstone_wire"
            | "repeater"
            | "comparator"
            | "observer"
    ) || block_state::in_tag(state, tag::BUTTONS)
        || block_state::in_tag(state, tag::PRESSURE_PLATES)
}

/// ¿Es un repetidor o un comparador? (`DiodeBlock.isDiode`)
pub fn is_diode(state: i32) -> bool {
    matches!(block_state::name(state), "repeater" | "comparator")
}

/// Cara a la que está pegada una palanca o un botón (`getConnectedDirection`).
pub fn attached_direction(state: i32) -> Option<Facing> {
    match block_state::get(state, "face")? {
        "floor" => Some(Facing::Up),
        "ceiling" => Some(Facing::Down),
        _ => facing_of(state),
    }
}

/// Fuerza de una placa de presión según su estado.
pub fn plate_signal(state: i32) -> u8 {
    if let Some(power) = block_state::get_int(state, "power") {
        return power as u8;
    }
    if block_state::get_bool(state, "powered") == Some(true) {
        15
    } else {
        0
    }
}

/// Lecturas de señal sobre una vista del mundo. `wires = false` hace que el polvo no
/// emita, como `shouldSignal` mientras el polvo calcula su propia potencia.
pub struct Signals<'a, V: SignalView + ?Sized> {
    pub view: &'a V,
    pub wires: bool,
}

impl<'a, V: SignalView + ?Sized> Signals<'a, V> {
    pub fn new(view: &'a V) -> Self {
        Self { view, wires: true }
    }

    /// Sin el polvo: la señal que el polvo recibe de lo que no es polvo.
    pub fn without_wires(view: &'a V) -> Self {
        Self { view, wires: false }
    }

    /// Salida de un repetidor o un comparador encendido.
    fn diode_output(&self, position: BlockCoord, state: i32) -> u8 {
        if block_state::get_bool(state, "powered") != Some(true) {
            return 0;
        }
        if block_state::is(state, "comparator") {
            return self.view.comparator_output(position).unwrap_or(15);
        }
        15
    }

    /// Señal débil que `state` en `position` da hacia `dir` (`getSignal`).
    pub fn weak(&self, position: BlockCoord, state: i32, dir: Facing) -> u8 {
        let name = block_state::name(state);
        match name {
            "lever" => on(block_state::get_bool(state, "powered")),
            "redstone_torch" => lit(state) * u8::from(dir != Facing::Up),
            "redstone_wall_torch" => lit(state) * u8::from(facing_of(state) != Some(dir)),
            "redstone_block" => 15,
            "redstone_wire" => {
                if !self.wires || dir == Facing::Down {
                    return 0;
                }
                let power = block_state::get_int(state, "power").unwrap_or(0) as u8;
                if power == 0 || dir == Facing::Up {
                    return power;
                }
                let toward = block_state::get(state, dir.opposite().name());
                if toward.is_some_and(|side| side != "none") {
                    power
                } else {
                    0
                }
            }
            "repeater" | "comparator" => {
                if facing_of(state) == Some(dir) {
                    self.diode_output(position, state)
                } else {
                    0
                }
            }
            "observer" => {
                if facing_of(state) == Some(dir) {
                    on(block_state::get_bool(state, "powered"))
                } else {
                    0
                }
            }
            _ if block_state::in_tag(state, tag::BUTTONS) => {
                on(block_state::get_bool(state, "powered"))
            }
            _ if block_state::in_tag(state, tag::PRESSURE_PLATES) => plate_signal(state),
            _ => 0,
        }
    }

    /// Señal fuerte que `state` en `position` da hacia `dir` (`getDirectSignal`).
    pub fn strong(&self, position: BlockCoord, state: i32, dir: Facing) -> u8 {
        let name = block_state::name(state);
        match name {
            "lever" => {
                if attached_direction(state) == Some(dir) {
                    on(block_state::get_bool(state, "powered"))
                } else {
                    0
                }
            }
            "redstone_torch" | "redstone_wall_torch" => {
                if dir == Facing::Down {
                    self.weak(position, state, dir)
                } else {
                    0
                }
            }
            "redstone_wire" | "repeater" | "comparator" | "observer" => {
                self.weak(position, state, dir)
            }
            _ if block_state::in_tag(state, tag::BUTTONS) => {
                if attached_direction(state) == Some(dir) {
                    on(block_state::get_bool(state, "powered"))
                } else {
                    0
                }
            }
            _ if dir == Facing::Up && block_state::in_tag(state, tag::PRESSURE_PLATES) => {
                plate_signal(state)
            }
            _ => 0,
        }
    }

    /// Señal que recibe `position - dir` del bloque en `position` (`Level.getSignal`).
    pub fn signal(&self, position: BlockCoord, dir: Facing) -> u8 {
        let state = self.view.state_at(position);
        let own = self.weak(position, state, dir);
        if own < 15 && is_conductor(state) {
            own.max(self.direct_signal_to(position))
        } else {
            own
        }
    }

    pub fn has_signal(&self, position: BlockCoord, dir: Facing) -> bool {
        self.signal(position, dir) > 0
    }

    /// La mayor señal fuerte que le entra a `position` (`getDirectSignalTo`).
    pub fn direct_signal_to(&self, position: BlockCoord) -> u8 {
        let mut best = 0;
        for dir in Facing::ALL {
            let neighbour = dir.step(position);
            let state = self.view.state_at(neighbour);
            best = best.max(self.strong(neighbour, state, dir));
            if best >= 15 {
                break;
            }
        }
        best
    }

    /// ¿Recibe señal de algún vecino? (`hasNeighborSignal`)
    pub fn has_neighbor_signal(&self, position: BlockCoord) -> bool {
        Facing::ALL
            .into_iter()
            .any(|dir| self.has_signal(dir.step(position), dir))
    }

    /// La mayor señal de los seis vecinos (`getBestNeighborSignal`).
    pub fn best_neighbor_signal(&self, position: BlockCoord) -> u8 {
        let mut best = 0;
        for dir in Facing::ALL {
            best = best.max(self.signal(dir.step(position), dir));
            if best >= 15 {
                break;
            }
        }
        best
    }

    /// Entrada lateral de un repetidor o un comparador (`getControlInputSignal`).
    pub fn control_input(&self, position: BlockCoord, dir: Facing, only_diodes: bool) -> u8 {
        let state = self.view.state_at(position);
        if only_diodes {
            return if is_diode(state) {
                self.strong(position, state, dir)
            } else {
                0
            };
        }
        match block_state::name(state) {
            "redstone_block" => 15,
            "redstone_wire" => block_state::get_int(state, "power").unwrap_or(0) as u8,
            _ if is_signal_source(state) => self.strong(position, state, dir),
            _ => 0,
        }
    }
}

fn on(powered: Option<bool>) -> u8 {
    if powered == Some(true) {
        15
    } else {
        0
    }
}

fn lit(state: i32) -> u8 {
    on(block_state::get_bool(state, "lit"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn view(blocks: &HashMap<BlockCoord, i32>) -> impl Fn(BlockCoord) -> i32 + '_ {
        |position| blocks.get(&position).copied().unwrap_or(BLOCK_STATE_AIR)
    }

    #[test]
    fn a_torch_powers_the_block_above_strongly_and_not_its_support() {
        let mut blocks = HashMap::new();
        let torch = BlockCoord::new(0, 1, 0);
        blocks.insert(
            BlockCoord::new(0, 0, 0),
            block_state::default_state("stone"),
        );
        blocks.insert(torch, block_state::default_state("redstone_torch"));
        blocks.insert(
            BlockCoord::new(0, 2, 0),
            block_state::default_state("stone"),
        );
        let world = view(&blocks);
        let signals = Signals::new(&world);
        // El soporte (debajo) no recibe nada de la antorcha.
        assert!(!signals.has_neighbor_signal(BlockCoord::new(0, -1, 0)));
        assert_eq!(signals.signal(torch, Facing::Up), 0);
        // El bloque de encima queda alimentado fuerte y pasa la señal a su lado.
        assert_eq!(signals.direct_signal_to(BlockCoord::new(0, 2, 0)), 15);
        assert!(signals.has_neighbor_signal(BlockCoord::new(1, 2, 0)));
        // Al lado de la antorcha también llega la señal débil.
        assert_eq!(signals.signal(torch, Facing::West), 15);
    }

    #[test]
    fn a_lever_powers_its_wall_strongly() {
        let mut blocks = HashMap::new();
        let lever = block_state::default_state("lever");
        // Palanca en el suelo, encendida, sobre piedra.
        let floor_lever =
            block_state::with_bool(block_state::with(lever, "face", "floor"), "powered", true);
        blocks.insert(BlockCoord::new(0, 1, 0), floor_lever);
        blocks.insert(
            BlockCoord::new(0, 0, 0),
            block_state::default_state("stone"),
        );
        let world = view(&blocks);
        let signals = Signals::new(&world);
        assert_eq!(signals.direct_signal_to(BlockCoord::new(0, 0, 0)), 15);
        // Una lámpara debajo de la piedra se encendería: la piedra está alimentada.
        assert!(signals.has_neighbor_signal(BlockCoord::new(0, -1, 0)));
    }

    #[test]
    fn glass_does_not_conduct_and_stone_does() {
        assert!(is_conductor(block_state::default_state("stone")));
        assert!(!is_conductor(block_state::default_state("glass")));
        assert!(!is_conductor(block_state::default_state("oak_leaves")));
        assert!(!is_conductor(block_state::default_state("redstone_block")));
        assert!(is_sturdy_top(block_state::default_state("glass")));
        assert!(!is_sturdy_top(BLOCK_STATE_AIR));
    }
}
