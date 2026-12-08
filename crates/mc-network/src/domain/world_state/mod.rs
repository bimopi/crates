use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::block_items;
use super::falling_states::is_falling;
use super::flat_world::{
    chunk_coord, BLOCK_STATE_AIR, BLOCK_STATE_STONE, MIN_Y, SECTION_COUNT, WORLD_HEIGHT,
};
use super::fluid;
use super::light::{self, ChunkLight};
use super::mobs::{self, Mob, MobEvents, MobKind, MobStats};
use super::terrain::{self, Biome, Column, GRASS_BLOCK};
use super::tnt::{self, PrimedBody};
use super::{weather, BlockCoord, ItemStack, Uuid};
use crate::ports::{ChunkStore, StoredChunk, StoredTerrain};

const DROP_LIFETIME_TICKS: u32 = 6_000;
const PICKUP_DELAY_TICKS: u32 = 10;
const PICKUP_DISTANCE_SQUARED: f64 = 4.0;
const MERGE_DISTANCE_SQUARED: f64 = 0.25;
const MAX_STACK: i32 = 64;
const MAX_CATCH_UP_TICKS: u32 = 20;
const GRAVITY: f64 = 0.04;
const AIR_DRAG: f64 = 0.98;
const GROUND_FRICTION: f64 = 0.6;
const POP_VELOCITY: f64 = 0.2;
const PLAYER_HALF_WIDTH: f64 = 0.3;
const PLAYER_HEIGHT: f64 = 1.8;
/// Altura de los ojos sobre los pies, como el jugador de vanilla.
const PLAYER_EYE_HEIGHT: f64 = 1.62;
const ITEM_HALF_WIDTH: f64 = 0.125;
const ITEM_HEIGHT: f64 = 0.25;
/// Evita que apoyar los pies justo en la cara del bloque cuente como intersección.
const BOX_INSET: f64 = 0.001;

#[derive(Debug, Clone, Copy)]
pub struct GroundDrop {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub stack: ItemStack,
    vx: f64,
    vy: f64,
    vz: f64,
    age: u32,
    pickup_delay: u32,
    sent_x: f64,
    sent_y: f64,
    sent_z: f64,
    on_ground: bool,
    visible: bool,
}

impl GroundDrop {
    pub(crate) fn with_pickup_delay(mut self, ticks: u32) -> Self {
        self.pickup_delay = ticks;
        self
    }

    pub fn new(entity_id: i32, uuid: Uuid, x: f64, y: f64, z: f64, stack: ItemStack) -> Self {
        Self {
            entity_id,
            uuid,
            x,
            y,
            z,
            stack,
            vx: 0.0,
            vy: POP_VELOCITY,
            vz: 0.0,
            age: 0,
            pickup_delay: PICKUP_DELAY_TICKS,
            sent_x: x,
            sent_y: y,
            sent_z: z,
            on_ground: false,
            visible: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RelativeDrop {
    pub entity_id: i32,
    pub delta: (i16, i16, i16),
    pub on_ground: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct AbsoluteDrop {
    pub entity_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub on_ground: bool,
}

#[derive(Debug, Default, Clone)]
pub struct DropEvents {
    pub removed: Vec<i32>,
    pub stacks: Vec<(i32, ItemStack)>,
    pub relative: Vec<RelativeDrop>,
    pub absolute: Vec<AbsoluteDrop>,
}

/// Un bloque que cae (arena, grava, yunque...): su estado, el cuerpo que lo mueve
/// y la última `y` que se anunció.
#[derive(Debug, Clone, Copy)]
pub struct FallingBlock {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub state: i32,
    pub body: PrimedBody,
    pub sent_y: f64,
}

/// Lo que hizo un tick de bloques que caen, para anunciarlo a los clientes.
#[derive(Debug, Default, Clone)]
pub struct FallingEvents {
    /// `(id de entidad, estado del bloque, x, y, z)` de los que empiezan a caer.
    pub added: Vec<(i32, i32, f64, f64, f64)>,
    pub removed: Vec<i32>,
    /// `(id de entidad, y)` de los que se movieron en el tick.
    pub moved: Vec<(i32, f64)>,
    pub placed: Vec<(BlockCoord, i32)>,
    /// Casillas a revisar por si encadenan otra caída (encima de las que aterrizaron).
    pub pending: Vec<BlockCoord>,
    /// Objetos que soltó un bloque que no pudo colocarse. Aún no son visibles: el
    /// llamante los anuncia y los revela (antes nadie lo hacía y se quedaban ocultos
    /// para siempre en la lista de objetos, sin caducar ni poder recogerse).
    pub dropped: Vec<GroundDrop>,
}

/// UUID de la entidad de un bloque que cae, con el prefijo `0xFA00`, como el TNT.
pub fn falling_entity_uuid(entity_id: i32) -> Uuid {
    Uuid::from_u128(0xFA00_0000_0000_0000 | u128::from(entity_id as u32))
}

/// TNT encendido: su cuerpo se mueve y explota cuando `fuse` llega a cero, en tics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimedTnt {
    pub entity_id: i32,
    pub body: PrimedBody,
    pub fuse: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemFrame {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub position: BlockCoord,
    pub facing: u8,
    pub item: ItemStack,
}

#[derive(Debug)]
pub struct WorldState {
    overrides: HashMap<BlockCoord, i32>,
    /// Cambios de bloques indexados por chunk para construirlo sin buscar cada celda.
    chunk_overrides: HashMap<(i32, i32), HashMap<usize, i32>>,
    dirty: bool,
    time: i64,
    difficulty: i32,
    /// Clima del mundo: 0 despejado, 1 lluvia, 2 tormenta.
    weather: i32,
    /// Tics que le quedan al clima actual antes de cambiar solo.
    weather_remaining: i32,
    drops: Vec<GroundDrop>,
    simulated_at: Option<Instant>,
    primed: Vec<PrimedTnt>,
    falling: Vec<FallingBlock>,
    /// Celdas pendientes de revisar por el flujo de fluidos.
    fluids: Vec<BlockCoord>,
    /// Evita encolar dos veces la misma celda de fluido.
    fluid_pending: HashSet<BlockCoord>,
    /// Casillas cuyo bloque puede depender del soporte de otro bloque.
    neighbor_checks: VecDeque<BlockCoord>,
    neighbor_check_set: HashSet<BlockCoord>,
    /// Luz ya calculada de los chunks editados; se tira al cambiar el chunk o un vecino.
    light_cache: HashMap<(i32, i32), ChunkLight>,
    /// Cuándo se generó cada chunk de `terrain`: uno recién hecho no se libera aunque el
    /// registro de jugadores aún no refleje el teletransporte que lo pidió.
    terrain_born: HashMap<(i32, i32), Instant>,
    /// Terreno de los chunks ya calculados, por columna en orden z·16 + x.
    terrain: HashMap<(i32, i32), ChunkTerrain>,
    mobs: Vec<Mob>,
    /// Estado del generador de números aleatorios (xorshift64) de las criaturas.
    rng: u64,
    /// Lo que costó el último tic de criaturas, en microsegundos.
    mob_tick_micros: u64,
    /// Dónde se guardan los chunks (las regiones de esta dimensión). Sin almacén, las
    /// ediciones van a `world-overrides.txt` como antes y el terreno no se guarda.
    chunk_store: Option<Arc<dyn ChunkStore>>,
    /// Chunks cuyo terreno cambió desde que se guardó (decorados o con escrituras de
    /// la decoración de un vecino). Un chunk fuera de aquí se puede soltar sin guardar.
    terrain_unsaved: HashSet<(i32, i32)>,
    /// Chunks cuyas ediciones del jugador cambiaron desde el último guardado.
    edits_unsaved: HashSet<(i32, i32)>,
    /// Chunks de los jugadores y distancia de simulación. `None`: se simula todo.
    simulation: Option<(Vec<(i32, i32)>, i32)>,
    /// La dimensión de este mundo: decide qué ve el cliente de cada chunk.
    dimension: super::dimensions::Dimension,
    /// Ticks programados, cambios por avisar y azar de la simulación de bloques.
    block_sim: super::scheduled_ticks::BlockSimulation,
    /// Reglas de juego (`/gamerule`).
    game_rules: mc_commands::domain::gamerules::GameRules,
    /// Proyectiles, orbes de experiencia y muertes pendientes (`combat.rs`).
    combat: CombatWorld,
    /// Dragón, cristales y portales del End. En las otras dimensiones no se usa.
    end: super::dimensions::end_fight::EndFight,
    /// Entidades `item_frame` (p. ej. los élitros de barcos del End).
    item_frames: Vec<ItemFrame>,
    /// Entidades y botín de `end_city` recién decorados pendientes de anunciar/guardar.
    pending_city_chests: Vec<(BlockCoord, &'static str, i64)>,
    pending_city_shulkers: Vec<BlockCoord>,
    pending_city_frames: Vec<(BlockCoord, u8)>,
}

impl Default for WorldState {
    fn default() -> Self {
        Self {
            overrides: HashMap::new(),
            chunk_overrides: HashMap::new(),
            dirty: false,
            time: 0,
            difficulty: 2,
            weather: weather::CLEAR,
            weather_remaining: weather::duration(weather::CLEAR, 0),
            drops: Vec::new(),
            simulated_at: None,
            primed: Vec::new(),
            falling: Vec::new(),
            fluids: Vec::new(),
            fluid_pending: HashSet::new(),
            neighbor_checks: VecDeque::new(),
            neighbor_check_set: HashSet::new(),
            light_cache: HashMap::new(),
            terrain: HashMap::new(),
            terrain_born: HashMap::new(),
            mobs: Vec::new(),
            rng: 0x2545_F491_4F6C_DD1D,
            mob_tick_micros: 0,
            chunk_store: None,
            terrain_unsaved: HashSet::new(),
            edits_unsaved: HashSet::new(),
            simulation: None,
            dimension: super::dimensions::Dimension::Overworld,
            block_sim: super::scheduled_ticks::BlockSimulation::default(),
            game_rules: mc_commands::domain::gamerules::GameRules::default(),
            combat: CombatWorld::default(),
            end: super::dimensions::end_fight::EndFight::default(),
            item_frames: Vec::new(),
            pending_city_chests: Vec::new(),
            pending_city_shulkers: Vec::new(),
            pending_city_frames: Vec::new(),
        }
    }
}

// El mundo se parte por tema. Cada archivo es otro `impl` del mismo módulo,
// así los campos siguen siendo privados.
include!("settings.rs");
include!("rules.rs");
include!("drops.rs");
include!("falling.rs");
include!("fluids.rs");
include!("neighbors.rs");
include!("blocks.rs");
include!("collision.rs");
include!("physics.rs");
include!("generation.rs");
include!("creatures.rs");
include!("storage.rs");
include!("simulation.rs");
include!("dimension.rs");
include!("decoration.rs");
include!("ticks.rs");
include!("combat.rs");
include!("end.rs");

#[cfg(test)]
mod tests {
    use super::*;
include!("tests/tests_uuid_to_a_falling_block_falls.rs");
include!("tests/tests_a_falling_block_that_to_water_lets_the_body.rs");
include!("tests/tests_end_endermen.rs");
}
