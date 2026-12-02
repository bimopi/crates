//! Ticks programados de bloque (`LevelTicks` de vanilla) y el estado que comparte
//! la simulación de bloques: la cola de cambios por revisar, el reloj de juego, el
//! azar, la salida de los comparadores y el historial de las antorchas de redstone.
//!
//! Un tick programado es `(posición, bloque)`: como en vanilla, no se programa dos
//! veces el mismo y, al vencer, solo corre si en la casilla sigue el mismo bloque.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::BlockCoord;

/// Prioridades de `TickPriority`: cuanto más bajo, antes corre en el mismo tic.
pub mod priority {
    pub const EXTREMELY_HIGH: i8 = -3;
    pub const VERY_HIGH: i8 = -2;
    pub const HIGH: i8 = -1;
    pub const NORMAL: i8 = 0;
}

/// Ticks programados por vencimiento, prioridad y orden de llegada.
#[derive(Debug, Default)]
pub struct ScheduledTicks {
    queue: BTreeMap<(i64, i8, u64), (BlockCoord, u16)>,
    pending: HashSet<(BlockCoord, u16)>,
    sequence: u64,
}

impl ScheduledTicks {
    /// Programa el tick del bloque `block` en `position` para `due`. Si ya había uno
    /// pendiente del mismo bloque no hace nada y devuelve `false`.
    pub fn schedule(&mut self, position: BlockCoord, block: u16, due: i64, priority: i8) -> bool {
        if !self.pending.insert((position, block)) {
            return false;
        }
        self.sequence += 1;
        self.queue
            .insert((due, priority, self.sequence), (position, block));
        true
    }

    /// ¿Hay un tick pendiente de este bloque en esta casilla?
    pub fn has(&self, position: BlockCoord, block: u16) -> bool {
        self.pending.contains(&(position, block))
    }

    /// Saca hasta `max` ticks vencidos en `now`, en orden.
    pub fn take_due(&mut self, now: i64, max: usize) -> Vec<(BlockCoord, u16)> {
        let mut due = Vec::new();
        while due.len() < max {
            let Some((&key, _)) = self.queue.first_key_value() else {
                break;
            };
            if key.0 > now {
                break;
            }
            if let Some(entry) = self.queue.remove(&key) {
                self.pending.remove(&entry);
                due.push(entry);
            }
        }
        due
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Generador pequeño (xorshift64*) con la interfaz de `RandomSource` que usan los
/// bloques. No reproduce la secuencia de vanilla, solo sus distribuciones.
#[derive(Debug, Clone)]
pub struct TickRandom {
    state: u64,
}

impl TickRandom {
    pub fn new(seed: u64) -> Self {
        Self { state: seed.max(1) }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Entero en `0..bound` (`nextInt(bound)`). Un límite no positivo da 0.
    pub fn next_int(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        ((self.next_u64() >> 33) % bound as u64) as i32
    }

    /// Entero en `min..=max` (`Mth.nextInt`).
    pub fn next_int_between(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        min + self.next_int(max - min + 1)
    }

    pub fn next_float(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn next_double(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn next_bool(&mut self) -> bool {
        self.next_u64() >> 63 == 1
    }
}

/// Tope de la cola de cambios: si nadie la vacía (tests de otras partes), no crece sin fin.
const MAX_PENDING_CHANGES: usize = 1 << 16;

/// Estado de la simulación de bloques que vive con el mundo.
#[derive(Debug)]
pub struct BlockSimulation {
    pub ticks: ScheduledTicks,
    /// Casillas que cambiaron y cuyos vecinos hay que avisar.
    changes: Vec<BlockCoord>,
    change_set: HashSet<BlockCoord>,
    /// Tics de juego simulados (el `gameTime` de vanilla, que no cambia con `/time`).
    pub game_time: i64,
    pub random: TickRandom,
    /// Salida de cada comparador (`ComparatorBlockEntity.output`). No se guarda en disco.
    pub comparator_outputs: HashMap<BlockCoord, u8>,
    /// Cambios recientes de las antorchas de redstone, para quemarlas (`RECENT_TOGGLES`).
    pub torch_toggles: Vec<(BlockCoord, i64)>,
    /// Bloques rotos por la simulación que sueltan su botín: posición y estado que tenían.
    pub broken: Vec<(BlockCoord, i32)>,
    /// TNT que hay que encender: casilla y mecha en tics.
    pub primed: Vec<(BlockCoord, i32)>,
    /// Dispensadores y soltadores que dispararon; los vacía el tic de entidades de bloque.
    pub dispensed: Vec<BlockCoord>,
    /// `moving_piston` en marcha. No se guarda: al reiniciar, el bloque que quede a medias se queda.
    pub moving_pistons: HashMap<BlockCoord, MovingPiston>,
    /// `Level.blockEvent` de un pistón: `(casilla, id)`. 0 extiende, 1 recoge, 2 recoge sin arrastrar.
    pub piston_events: Vec<(BlockCoord, i32)>,
}

/// Bloque que un `moving_piston` está dejando en su sitio (`PistonMovingBlockEntity`).
#[derive(Debug, Clone, Copy)]
pub struct MovingPiston {
    pub moved_state: i32,
    /// Índice en `Facing::ALL`: la dirección del pistón, no siempre la del movimiento.
    pub facing: u8,
    pub extending: bool,
    pub source: bool,
    pub progress: f32,
    pub last_ticked: i64,
}

impl Default for BlockSimulation {
    fn default() -> Self {
        Self {
            ticks: ScheduledTicks::default(),
            changes: Vec::new(),
            change_set: HashSet::new(),
            game_time: 0,
            random: TickRandom::new(0x9E37_79B9_7F4A_7C15),
            comparator_outputs: HashMap::new(),
            torch_toggles: Vec::new(),
            broken: Vec::new(),
            primed: Vec::new(),
            dispensed: Vec::new(),
            moving_pistons: HashMap::new(),
            piston_events: Vec::new(),
        }
    }
}

impl BlockSimulation {
    /// Apunta que `position` cambió: sus vecinos se revisan en el próximo paso.
    pub fn note_change(&mut self, position: BlockCoord) {
        if self.changes.len() >= MAX_PENDING_CHANGES {
            return;
        }
        if self.change_set.insert(position) {
            self.changes.push(position);
        }
    }

    /// Saca los cambios apuntados, en orden de llegada.
    pub fn take_changes(&mut self) -> Vec<BlockCoord> {
        self.change_set.clear();
        std::mem::take(&mut self.changes)
    }

    pub fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_is_scheduled_once_and_runs_when_due_in_priority_order() {
        let mut ticks = ScheduledTicks::default();
        let a = BlockCoord::new(0, 0, 0);
        let b = BlockCoord::new(1, 0, 0);
        assert!(ticks.schedule(a, 7, 10, priority::NORMAL));
        assert!(
            !ticks.schedule(a, 7, 5, priority::NORMAL),
            "ya estaba programado"
        );
        assert!(
            ticks.schedule(a, 8, 10, priority::NORMAL),
            "otro bloque en la misma casilla"
        );
        assert!(ticks.schedule(b, 7, 10, priority::VERY_HIGH));
        assert!(ticks.take_due(9, 100).is_empty());
        let due = ticks.take_due(10, 100);
        assert_eq!(due, vec![(b, 7), (a, 7), (a, 8)]);
        assert!(!ticks.has(a, 7));
        assert!(ticks.is_empty());
    }

    #[test]
    fn the_random_source_stays_in_range() {
        let mut random = TickRandom::new(42);
        let mut seen = [false; 5];
        for _ in 0..1000 {
            let value = random.next_int(5);
            seen[value as usize] = true;
            let float = random.next_float();
            assert!((0.0..1.0).contains(&float));
            assert!((10..=29).contains(&random.next_int_between(10, 29)));
        }
        assert!(seen.iter().all(|&hit| hit));
        assert_eq!(random.next_int(0), 0);
    }

    #[test]
    fn changes_are_deduplicated_until_taken() {
        let mut sim = BlockSimulation::default();
        let cell = BlockCoord::new(3, 4, 5);
        sim.note_change(cell);
        sim.note_change(cell);
        assert_eq!(sim.take_changes(), vec![cell]);
        assert!(!sim.has_changes());
        sim.note_change(cell);
        assert!(sim.has_changes());
    }
}
