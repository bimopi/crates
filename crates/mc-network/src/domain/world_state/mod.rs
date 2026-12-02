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

#[cfg(test)]
mod tests {
    use super::*;

    /// Tierra, estado por defecto de 26.3.
    const DIRT: i32 = 10;

    fn uuid(n: u32) -> Uuid {
        Uuid::from_u128(u128::from(n))
    }

    fn revealed(world: &mut WorldState, entity_id: i32, x: f64, y: f64, z: f64, stack: ItemStack) {
        world.spawn_drop(GroundDrop::new(
            entity_id,
            uuid(entity_id as u32),
            x,
            y,
            z,
            stack,
        ));
        world.reveal_drop(entity_id);
    }

    #[test]
    fn a_cell_changes_the_light_of_at_most_four_chunks() {
        // Con `LIGHT_PAD` de 8 cada celda está cerca de un borde por eje: 2 chunks por
        // eje como mucho, 4 en total (antes siempre se rehacían y mandaban 9).
        for x in -20..20 {
            for z in -20..20 {
                let chunks = light_dependents(BlockCoord::new(x, 70, z));
                assert!((1..=4).contains(&chunks.len()));
                assert!(chunks.contains(&(x.div_euclid(16), z.div_euclid(16))));
            }
        }
        let mut edge = light_dependents(BlockCoord::new(15, 70, 3));
        edge.sort();
        assert_eq!(edge, vec![(0, -1), (0, 0), (1, -1), (1, 0)]);
        // En una esquina, a los cuatro que la comparten.
        let mut corner = light_dependents(BlockCoord::new(-16, 70, 0));
        corner.sort();
        assert_eq!(corner, vec![(-2, -1), (-2, 0), (-1, -1), (-1, 0)]);
        // Cada chunk devuelto cubre la celda en su rejilla de luz.
        for x in -40..40 {
            for chunk in light_dependents(BlockCoord::new(x, 70, 8)) {
                let low = chunk.0 * 16 - light::LIGHT_PAD;
                assert!((low..=low + 15 + 2 * light::LIGHT_PAD).contains(&x));
            }
        }
    }

    #[test]
    fn far_untouched_terrain_is_freed_and_edited_or_near_terrain_is_kept() {
        let mut world = WorldState::flat();
        let before = world.terrain_chunks();
        assert!(before > 4);
        // Un chunk con ediciones lejos de todos: se conserva él y sus vecinos.
        world.set_block_state(BlockCoord::new(0, 90, 0), BLOCK_STATE_STONE);
        // Por debajo del tope no se libera nada.
        assert_eq!(
            world.evict_far_terrain(&[(1000.0, 1000.0)], 2, Duration::ZERO, before),
            0
        );
        let freed = world.evict_far_terrain(&[(1000.0, 1000.0)], 2, Duration::ZERO, 0);
        assert!(freed > 0);
        assert!(world.has_terrain(0, 0));
        assert!(world.has_terrain(1, 1));
        assert_eq!(world.terrain_chunks(), before - freed);
        // Con un jugador cerca no se libera nada más.
        let freed = world.evict_far_terrain(&[(0.0, 0.0)], 10, Duration::ZERO, 0);
        assert_eq!(freed, 0);
    }

    #[test]
    fn a_cell_put_back_to_its_terrain_is_forgotten() {
        let mut world = WorldState::flat();
        let cell = BlockCoord::new(3, 90, 3);
        let original = world.block_state(cell);
        assert!(world.set_block_state(cell, BLOCK_STATE_STONE));
        assert!(world.chunk_is_edited(0, 0));
        assert!(world.set_block_state(cell, original));
        assert!(
            !world.chunk_is_edited(0, 0),
            "el chunk vuelve a ser terreno puro"
        );
        assert_eq!(world.overrides().count(), 0);
        assert_eq!(world.block_state(cell), original);
    }

    #[test]
    fn the_clock_advances_without_forcing_a_save() {
        // Antes cada tic marcaba el mundo y el archivo entero se reescribía cada 2 s.
        let mut world = WorldState::flat();
        assert!(!world.take_dirty());
        world.advance_time(20);
        assert_eq!(world.time(), 20);
        assert!(!world.take_dirty());
        // La hora viaja con el siguiente guardado real.
        world.set_block_state(BlockCoord::new(0, 90, 0), BLOCK_STATE_STONE);
        assert!(world.take_dirty());
        assert!(crate::adapters::world_file::render(&world).starts_with(
            "@time 20
"
        ));
    }

    #[test]
    fn the_weather_advances_when_its_timer_runs_out() {
        let mut world = WorldState::flat();
        let before = world.weather();
        let remaining = world.weather_remaining();
        assert!(remaining > 0);
        for _ in 0..remaining - 1 {
            assert_eq!(world.tick_weather(), None);
        }
        assert!(!world.take_dirty());
        let next = world.tick_weather().expect("el clima cambia al agotarse");
        assert_ne!(next, before);
        assert!(world.take_dirty());
        assert!(world.weather_remaining() > 0);
    }

    #[test]
    fn repeating_a_block_does_not_mark_the_world_dirty() {
        let mut world = WorldState::flat();
        assert!(!world.set_block_state(BlockCoord::new(0, 64, 0), 0));
        assert!(world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(world.take_dirty());
        assert!(!world.set_block_state(BlockCoord::new(0, 63, 0), 0));
        assert!(!world.take_dirty());
    }

    #[test]
    fn unsupported_torches_break_and_report_their_item() {
        let mut world = WorldState::flat();
        let torch = BlockCoord::new(4, 80, 4);
        let support = torch.offset((0, -1, 0));
        world.set_block_state(support, BLOCK_STATE_STONE);
        world.set_block_state(torch, 4926);
        assert!(world.step_neighbor_updates().is_empty());

        world.set_block_state(support, BLOCK_STATE_AIR);
        let updates = world.step_neighbor_updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].position, torch);
        assert_eq!(updates[0].old_state, 4926);
        assert_eq!(updates[0].drop_item, Some(395));
        assert_eq!(world.block_state(torch), BLOCK_STATE_AIR);
    }

    #[test]
    fn crops_break_when_farmland_is_removed() {
        let mut world = WorldState::flat();
        let farmland = BlockCoord::new(-2, 79, 3);
        let crop = farmland.offset((0, 1, 0));
        world.set_block_state(farmland, 6882);
        world.set_block_state(crop, 6867);
        assert!(world.step_neighbor_updates().is_empty());

        world.set_block_state(farmland, BLOCK_STATE_AIR);
        let updates = world.step_neighbor_updates();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].position, crop);
        assert_eq!(updates[0].drop_item, Some(1065));
        assert_eq!(world.block_state(crop), BLOCK_STATE_AIR);
    }

    #[test]
    fn breaking_a_door_support_removes_both_halves_and_drops_one_door() {
        let mut world = WorldState::flat();
        let lower = BlockCoord::new(2, 64, 2);
        let (lower_state, upper_state) =
            super::super::neighbor_updates::door_placement(889, 0.0).expect("puerta de roble");
        world.set_block_state(lower, lower_state);
        world.set_block_state(lower.offset((0, 1, 0)), upper_state);
        assert!(world.step_neighbor_updates().is_empty());

        world.set_block_state(lower.offset((0, -1, 0)), BLOCK_STATE_AIR);
        let updates = world.step_neighbor_updates();
        assert_eq!(updates.len(), 2);
        assert_eq!(world.block_state(lower), BLOCK_STATE_AIR);
        assert_eq!(world.block_state(lower.offset((0, 1, 0))), BLOCK_STATE_AIR);
        assert_eq!(
            updates
                .iter()
                .filter(|update| update.drop_item == Some(889))
                .count(),
            1
        );
        assert_eq!(
            updates
                .iter()
                .filter(|update| update.drop_item.is_none())
                .count(),
            1
        );
    }

    #[test]
    fn feet_on_the_floor_are_clear_and_a_body_inside_stone_is_not() {
        let world = WorldState::flat();
        assert!(!world.blocks_body(0.5, 64.0, 0.5));
        assert!(world.supports_body(0.5, 64.0, 0.5));
        assert!(!world.supports_body(0.5, 64.2, 0.5));
        assert!(!world.supports_body(0.5, 70.0, 0.5));
        assert!(world.blocks_body(0.5, 63.5, 0.5));
        assert!(world.passage_clear((0.5, 64.0, 0.5), (0.5, 70.0, 0.5)));
        assert!(!world.passage_clear((0.5, 64.0, 0.5), (0.5, 50.0, 0.5)));
        assert!(world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 64, 0)));
        assert!(world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 65, 0)));
        assert!(!world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(1, 64, 0)));
        assert!(!world.placement_hits_body(0.5, 64.0, 0.5, BlockCoord::new(0, 66, 0)));
    }

    #[test]
    fn player_collision_uses_the_shape_of_each_block_state() {
        use crate::domain::block_state::{default_state, with};
        let mut world = WorldState::flat();
        let cell = BlockCoord::new(0, 64, 0);
        for block in ["leaf_litter", "short_grass", "lever", "redstone_wire"] {
            world.set_block_state(cell, default_state(block));
            assert!(!world.blocks_body(0.5, 64.0, 0.5), "{block}");
        }
        let slab = with(default_state("stone_slab"), "type", "bottom");
        assert!(world.set_block_state(cell, slab));
        assert!(world.blocks_body(0.5, 64.25, 0.5));
        assert!(!world.blocks_body(0.5, 64.5, 0.5));
        assert!(world.supports_body(0.5, 64.5, 0.5));
        assert!(world.passage_clear((-0.5, 64.0, 0.5), (0.5, 64.5, 0.5)));
        assert!(world.passage_clear((0.5, 64.5, 0.5), (-0.5, 64.0, 0.5)));
    }

    #[test]
    fn a_wall_blocks_the_segment_even_if_both_ends_are_clear() {
        let mut world = WorldState::flat();
        assert!(world.set_block_state(BlockCoord::new(1, 64, 0), BLOCK_STATE_AIR + 1));
        assert!(world.set_block_state(BlockCoord::new(1, 65, 0), BLOCK_STATE_AIR + 1));
        assert!(!world.blocks_body(0.5, 64.0, 0.5));
        assert!(!world.blocks_body(2.5, 64.0, 0.5));
        assert!(!world.passage_clear((0.5, 64.0, 0.5), (2.5, 64.0, 0.5)));
    }

    #[test]
    fn the_clock_steps_once_and_caps_a_long_pause() {
        let mut world = WorldState::flat();
        let start = Instant::now();
        assert!(world.step_drops(start).relative.is_empty());
        revealed(&mut world, 7, 0.5, 200.0, 0.5, ItemStack::one(2));
        let jumped = world.step_drops(start + Duration::from_secs(10));
        assert!(jumped.relative.len() + jumped.absolute.len() <= 20);
        let y = world.drops()[0].y;
        assert!(y > 170.0, "y={y}");
        let again = world.step_drops(start + Duration::from_secs(10));
        assert!(again.relative.is_empty() && again.absolute.is_empty());
        assert!(!world.take_dirty());
    }

    #[test]
    fn a_drop_falls_onto_the_floor_then_rests() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 8, 0.5, 70.0, 0.5, ItemStack::one(2));
        let mut rested = false;
        for _ in 0..40 {
            now += Duration::from_millis(1_000);
            let events = world.step_drops(now);
            let y = world.drops()[0].y;
            if (y - 64.0).abs() < 0.02 && events.relative.is_empty() && events.absolute.is_empty() {
                rested = true;
                break;
            }
        }
        assert!(rested, "y={}", world.drops()[0].y);
        now += Duration::from_millis(1_000);
        let events = world.step_drops(now);
        assert!(events.relative.is_empty() && events.absolute.is_empty());
        assert!((world.drops()[0].y - 64.0).abs() < 0.02);
        assert!(!world.take_dirty());
    }

    #[test]
    fn pickup_waits_ten_ticks_and_matching_stacks_merge() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 4, 0.5, 64.0, 0.5, ItemStack::one(2));
        revealed(&mut world, 5, 0.5, 64.0, 0.5, ItemStack::one(2));
        revealed(&mut world, 6, 0.5, 64.0, 0.5, ItemStack::one(3));
        assert!(world.drops_near(0.5, 64.0, 0.5).is_empty());
        now += Duration::from_millis(50);
        let events = world.step_drops(now);
        assert_eq!(world.drops().len(), 2);
        assert!(events.removed.contains(&5));
        assert_eq!(
            world
                .drops()
                .iter()
                .find(|drop| drop.entity_id == 4)
                .unwrap()
                .stack
                .count,
            2
        );
        for _ in 0..8 {
            now += Duration::from_millis(50);
            world.step_drops(now);
        }
        assert!(world.drops_near(0.5, 64.0, 0.5).is_empty());
        now += Duration::from_millis(50);
        world.step_drops(now);
        let near = world.drops_near(0.5, 64.0, 0.5);
        assert_eq!(near.len(), 2);
    }

    #[test]
    fn a_full_stack_does_not_absorb_another() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        let mut full = ItemStack::one(2);
        full.count = 64;
        revealed(&mut world, 1, 2.5, 80.0, 2.5, full);
        revealed(&mut world, 2, 2.5, 80.0, 2.5, ItemStack::one(2));
        now += Duration::from_millis(50);
        world.step_drops(now);
        assert_eq!(world.drops().len(), 2);
    }

    #[test]
    fn priming_puts_the_body_at_the_centre_of_the_block() {
        let mut world = WorldState::flat();
        world.prime(3, BlockCoord::new(2, 64, -1), 80);
        assert_eq!(world.primed().len(), 1);
        let primed = world.primed()[0];
        assert_eq!(primed.entity_id, 3);
        assert_eq!(primed.fuse, 80);
        assert_eq!(
            primed.body,
            PrimedBody {
                x: 2.5,
                y: 64.0,
                z: -0.5,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
                on_ground: false,
            }
        );
    }

    #[test]
    fn the_fuse_is_counted_down_by_the_caller() {
        let mut world = WorldState::flat();
        world.prime(1, BlockCoord::new(0, 64, 0), 2);
        world.prime(2, BlockCoord::new(5, 64, 5), 1);
        for primed in world.primed_mut().iter_mut() {
            primed.fuse -= 1;
        }
        assert_eq!(world.primed()[0].fuse, 1);
        assert_eq!(world.primed()[1].fuse, 0);
    }

    #[test]
    fn drops_despawn_after_five_minutes() {
        let mut world = WorldState::flat();
        let mut now = Instant::now();
        world.step_drops(now);
        revealed(&mut world, 9, 0.5, 64.0, 0.5, ItemStack::one(2));
        for _ in 0..300 {
            now += Duration::from_millis(1_000);
            world.step_drops(now);
        }
        assert!(world.drops().is_empty());
    }

    fn sand() -> i32 {
        crate::domain::falling_states::FALLING_STATES[0]
    }

    #[test]
    fn a_falling_block_with_air_below_starts_and_one_on_stone_does_not() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 70, 0), sand());
        let started = world.check_falling(7, BlockCoord::new(0, 70, 0));
        assert_eq!(started, Some((7, sand(), 0.5, 70.0, 0.5)));
        assert_eq!(
            world.block_state(BlockCoord::new(0, 70, 0)),
            BLOCK_STATE_AIR
        );
        assert_eq!(world.falling().len(), 1);
        // Apoyada en la piedra del suelo no cae.
        world.set_block_state(BlockCoord::new(1, 64, 0), sand());
        assert_eq!(world.check_falling(8, BlockCoord::new(1, 64, 0)), None);
        assert_eq!(world.block_state(BlockCoord::new(1, 64, 0)), sand());
        assert_eq!(world.falling().len(), 1);
    }

    #[test]
    fn a_falling_block_falls_and_lands_placing_itself() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(2, 70, 2), sand());
        world
            .check_falling(9, BlockCoord::new(2, 70, 2))
            .expect("empieza a caer");
        let mut landed = None;
        for _ in 0..40 {
            let events = world.step_falling(1);
            if let Some(placed) = events.placed.first() {
                landed = Some((*placed, events.removed.clone()));
                break;
            }
        }
        let ((cell, state), removed) = landed.expect("aterriza");
        assert_eq!(cell, BlockCoord::new(2, 64, 2));
        assert_eq!(state, sand());
        assert_eq!(world.block_state(cell), sand());
        assert!(removed.contains(&9));
        assert!(world.falling().is_empty());
    }

    #[test]
    fn a_falling_block_that_lands_on_a_filled_cell_drops_an_item() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(4, 70, 4), sand());
        world
            .check_falling(12, BlockCoord::new(4, 70, 4))
            .expect("empieza a caer");
        // Se rellena la casilla de destino y la de debajo: no cabe, así que suelta
        // el objeto de arena en vez de colocarse.
        world.set_block_state(BlockCoord::new(4, 70, 4), BLOCK_STATE_AIR + 1);
        world.set_block_state(BlockCoord::new(4, 69, 4), BLOCK_STATE_AIR + 1);
        let events = world.step_falling(1);
        assert!(events.removed.contains(&12));
        assert!(events.placed.is_empty());
        // El tick tiene que anunciarlo: antes el objeto se quedaba oculto para siempre.
        assert_eq!(events.dropped.len(), 1);
        assert_eq!(events.dropped[0].entity_id, 12);
        assert_eq!(
            world.block_state(BlockCoord::new(4, 70, 4)),
            BLOCK_STATE_AIR + 1
        );
        assert!(world.falling().is_empty());
        world.reveal_drop(12);
        let drops = world.drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].stack, ItemStack::one(88));
    }

    #[test]
    fn an_overflowing_fluid_queue_keeps_no_duplicates() {
        let mut world = WorldState::flat();
        let cells: Vec<BlockCoord> = (0..80)
            .flat_map(|x| (0..80).map(move |z| BlockCoord::new(x, 100, z)))
            .collect();
        for cell in &cells {
            world.set_block_state(*cell, fluid::WATER);
        }
        assert!(world.fluids.len() > MAX_FLUID_UPDATES);
        world.step_fluids();
        // Las que quedaron para el siguiente tic se vuelven a despertar: no se duplican.
        for cell in &cells {
            world.wake_fluid(*cell);
        }
        let unique: HashSet<BlockCoord> = world.fluids.iter().copied().collect();
        assert_eq!(unique.len(), world.fluids.len());
        assert_eq!(world.fluid_pending.len(), world.fluids.len());
    }

    #[test]
    fn a_block_falling_into_the_void_is_removed() {
        let mut world = WorldState::flat();
        // Una columna vacía hasta el fondo del mundo.
        for y in MIN_Y..=70 {
            world.set_block_state(BlockCoord::new(6, y, 6), BLOCK_STATE_AIR);
        }
        world.set_block_state(BlockCoord::new(6, 70, 6), sand());
        world
            .check_falling(13, BlockCoord::new(6, 70, 6))
            .expect("empieza a caer");
        let mut removed = false;
        for _ in 0..2000 {
            if world.step_falling(1).removed.contains(&13) {
                removed = true;
                break;
            }
        }
        assert!(removed, "cae al vacío y se retira");
        assert!(world.falling().is_empty());
    }

    #[test]
    fn a_water_source_spreads_to_the_sides_and_falls() {
        let mut world = WorldState::flat();
        // Sobre suelo: se derrama a los cuatro lados.
        let source = BlockCoord::new(0, 80, 0);
        world.set_block_state(
            BlockCoord::new(0, 79, 0),
            crate::domain::flat_world::BLOCK_STATE_STONE,
        );
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        let changes = world.step_fluids();
        assert_eq!(changes.len(), 4);
        assert_eq!(world.block_state(source), fluid::WATER);
        for side in [
            source.offset((0, 0, -1)),
            source.offset((0, 0, 1)),
            source.offset((-1, 0, 0)),
            source.offset((1, 0, 0)),
        ] {
            assert_eq!(world.block_state(side), fluid::WATER + 1, "{side:?}");
        }

        // En el aire solo cae, en columna, y no se derrama.
        let high = BlockCoord::new(10, 70, 10);
        world.set_block_state(high, fluid::WATER);
        world.wake_fluid(high);
        world.step_fluids();
        assert_eq!(world.block_state(high.offset((0, -1, 0))), fluid::WATER + 8);
        assert_eq!(world.block_state(high.offset((1, 0, 0))), BLOCK_STATE_AIR);
    }

    #[test]
    fn chunk_block_states_overlay_negative_chunk_coordinates() {
        let mut world = WorldState::flat();
        let top = BlockCoord::new(-17, 63, -1);
        let bottom = BlockCoord::new(-32, -64, -16);
        world.set_block_state(top, fluid::WATER);
        world.set_block_state(bottom, fluid::LAVA);

        let states = world.chunk_block_states(-2, -1);
        let top_index = 7 * 4096 + 15 * 256 + 15 * 16 + 15;

        assert_eq!(states.len(), SECTION_COUNT * 4096);
        assert_eq!(states[0], fluid::LAVA);
        assert_eq!(states[top_index], fluid::WATER);
        assert_eq!(
            states[top_index - 1],
            crate::domain::flat_world::BLOCK_STATE_STONE
        );
        assert!(world.chunk_is_edited(-2, -1));
        assert!(!world.chunk_is_edited(-1, -1));
    }

    #[test]
    fn removing_the_source_lets_the_water_dry_up() {
        let mut world = WorldState::flat();
        let source = BlockCoord::new(4, 80, 4);
        world.set_block_state(
            BlockCoord::new(4, 79, 4),
            crate::domain::flat_world::BLOCK_STATE_STONE,
        );
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        world.step_fluids();
        assert_eq!(
            world.block_state(source.offset((0, 0, 1))),
            fluid::WATER + 1
        );
        // Sin fuente, el agua que fluía se seca.
        world.set_block_state(source, BLOCK_STATE_AIR);
        world.wake_fluid(source);
        for _ in 0..8 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(source), BLOCK_STATE_AIR);
        assert_eq!(world.block_state(source.offset((0, 0, 1))), BLOCK_STATE_AIR);
    }

    #[test]
    fn a_source_dropped_onto_the_ground_makes_one_puddle() {
        // Como vanilla: una fuente que cae sobre el suelo forma un charco de unos 113
        // bloques (rombo de radio 7), más la columna de caída. No se apila.
        let mut world = WorldState::flat();
        let source = BlockCoord::new(0, 90, 0);
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        for _ in 0..200 {
            world.step_fluids();
        }
        let mut count = 0usize;
        for x in -40..=40 {
            for y in 40..=95 {
                for z in -40..=40 {
                    if fluid::is_fluid(world.block_state(BlockCoord::new(x, y, z))) {
                        count += 1;
                    }
                }
            }
        }
        assert!((100..=160).contains(&count), "charco de {count} bloques");
    }

    #[test]
    fn water_going_down_a_slope_does_not_flood_the_bottom() {
        let mut world = WorldState::flat();
        // Dieciséis peldaños hacia +x. La fuente está en el más alto.
        for step in 0..16 {
            let y = 90 - step;
            for z in -8..=8 {
                world.set_block_state(BlockCoord::new(step, y, z), BLOCK_STATE_STONE);
            }
        }
        let source = BlockCoord::new(0, 91, 0);
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        for _ in 0..400 {
            world.step_fluids();
        }
        // El primer descenso sigue mojado, pero no reinicia un charco de radio 7
        // ni llega al último peldaño.
        assert!(fluid::is_water(
            world.block_state(BlockCoord::new(1, 90, 0))
        ));
        assert_eq!(
            world.block_state(BlockCoord::new(1, 90, 8)),
            BLOCK_STATE_AIR
        );
        assert_eq!(
            world.block_state(BlockCoord::new(15, 76, 0)),
            BLOCK_STATE_AIR
        );
    }

    #[test]
    fn water_on_a_floor_never_flows_past_seven_blocks() {
        // Regresión: el agua no puede extenderse sin límite (antes llenaba el mundo).
        let mut world = WorldState::flat();
        for x in -20..=20 {
            for z in -20..=20 {
                world.set_block_state(
                    BlockCoord::new(x, 79, z),
                    crate::domain::flat_world::BLOCK_STATE_STONE,
                );
            }
        }
        let source = BlockCoord::new(0, 80, 0);
        world.set_block_state(source, fluid::WATER);
        world.wake_fluid(source);
        for _ in 0..300 {
            world.step_fluids();
        }
        for x in -20..=20 {
            for z in -20..=20 {
                for y in 80..=84 {
                    let cell = BlockCoord::new(x, y, z);
                    if fluid::is_fluid(world.block_state(cell)) {
                        assert!(x.abs().max(z.abs()) <= 7, "agua fuera de rango en {cell:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_lava_source_flows_the_same_way() {
        let mut world = WorldState::flat();
        let source = BlockCoord::new(-3, 80, -3);
        world.set_block_state(
            BlockCoord::new(-3, 79, -3),
            crate::domain::flat_world::BLOCK_STATE_STONE,
        );
        world.set_block_state(source, fluid::LAVA);
        world.wake_fluid(source);
        world.step_fluids();
        // La lava baja dos niveles por bloque, como `LavaFluid` en vanilla.
        assert_eq!(world.block_state(source.offset((0, 0, 1))), fluid::LAVA + 2);
        world.set_block_state(source, BLOCK_STATE_AIR);
        world.wake_fluid(source);
        for _ in 0..8 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(source.offset((0, 0, 1))), BLOCK_STATE_AIR);
    }

    #[test]
    fn water_meeting_lava_makes_obsidian_cobble_or_stone() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(1, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        world.set_block_state(BlockCoord::new(1, 80, 0), fluid::WATER);
        world.step_fluids();
        assert_eq!(
            world.block_state(BlockCoord::new(0, 80, 0)),
            fluid::OBSIDIAN
        );

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(1, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        world.step_fluids();
        let flowing = BlockCoord::new(0, 80, 1);
        assert_eq!(world.block_state(flowing), fluid::LAVA + 2);
        world.set_block_state(BlockCoord::new(1, 80, 1), fluid::WATER);
        world.step_fluids();
        assert_eq!(world.block_state(flowing), fluid::COBBLESTONE);

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::WATER);
        world.set_block_state(BlockCoord::new(0, 81, 0), fluid::LAVA);
        world.step_fluids();
        assert_eq!(
            world.block_state(BlockCoord::new(0, 80, 0)),
            BLOCK_STATE_STONE
        );
        assert_eq!(world.block_state(BlockCoord::new(0, 81, 0)), fluid::LAVA);
    }

    #[test]
    fn lava_onto_flowing_water_keeps_the_stone() {
        // La lava se decide antes y anota piedra. El agua que fluye, sin alimento,
        // anota aire en la misma celda. Si gana la última escritura, la piedra
        // desaparece en el mismo tic en que se formó.
        let mut world = WorldState::flat();
        let water = BlockCoord::new(0, 80, 0);
        let lava = BlockCoord::new(0, 81, 0);
        world.set_block_state(lava, fluid::LAVA);
        world.set_block_state(water, fluid::WATER + 3);
        world.step_fluids();
        assert_eq!(world.block_state(water), BLOCK_STATE_STONE);
        assert_eq!(world.block_state(lava), fluid::LAVA);
        let beside = BlockCoord::new(1, 80, 0);
        world.set_block_state(beside, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(water), BLOCK_STATE_STONE);
        assert_eq!(world.block_state(beside), DIRT);
    }

    /// Tierra colocada junto a obsidiana, adoquín o piedra. El fluido que sigue
    /// activo al lado no se come ni el producto ni el bloque nuevo.
    #[test]
    fn a_block_placed_beside_a_fluid_product_stays() {
        let mut world = WorldState::flat();
        let lava = BlockCoord::new(0, 80, 0);
        let water = BlockCoord::new(1, 80, 0);
        world.set_block_state(lava.offset((0, -1, 0)), BLOCK_STATE_STONE);
        world.set_block_state(water.offset((0, -1, 0)), BLOCK_STATE_STONE);
        world.set_block_state(lava, fluid::LAVA);
        world.set_block_state(water, fluid::WATER);
        world.step_fluids();
        assert_eq!(world.block_state(lava), fluid::OBSIDIAN);
        let beside = BlockCoord::new(0, 80, -1);
        world.set_block_state(beside, DIRT);
        world.set_block_state(water, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(lava), fluid::OBSIDIAN);
        assert_eq!(world.block_state(beside), DIRT);
        assert_eq!(world.block_state(water), DIRT);

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(1, 79, 1), BLOCK_STATE_STONE);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        world.step_fluids();
        let flowing = BlockCoord::new(0, 80, 1);
        assert_eq!(world.block_state(flowing), fluid::LAVA + 2);
        world.set_block_state(BlockCoord::new(1, 80, 1), fluid::WATER);
        world.step_fluids();
        assert_eq!(world.block_state(flowing), fluid::COBBLESTONE);
        let beside = BlockCoord::new(-1, 80, 1);
        world.set_block_state(beside, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(flowing), fluid::COBBLESTONE);
        assert_eq!(world.block_state(beside), DIRT);

        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
        let stone = BlockCoord::new(0, 80, 0);
        world.set_block_state(stone, fluid::WATER);
        world.set_block_state(BlockCoord::new(0, 81, 0), fluid::LAVA);
        world.step_fluids();
        assert_eq!(world.block_state(stone), BLOCK_STATE_STONE);
        let beside = BlockCoord::new(1, 80, 0);
        world.set_block_state(beside, DIRT);
        for _ in 0..40 {
            world.step_fluids();
        }
        assert_eq!(world.block_state(stone), BLOCK_STATE_STONE);
        assert_eq!(world.block_state(beside), DIRT);
        assert_eq!(world.block_state(BlockCoord::new(0, 81, 0)), fluid::LAVA);
    }

    #[test]
    fn water_lets_the_body_through_and_covers_the_eyes_one_block_up() {
        let mut world = WorldState::flat();
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::WATER);
        assert!(!world.blocks_body(0.5, 80.0, 0.5));
        assert!(world.body_in_water(0.5, 80.0, 0.5));
        assert!(!world.eyes_in_water(0.5, 80.0, 0.5));
        world.set_block_state(BlockCoord::new(0, 81, 0), fluid::WATER);
        assert!(world.eyes_in_water(0.5, 80.0, 0.5));
        world.set_block_state(BlockCoord::new(0, 81, 0), BLOCK_STATE_AIR);
        world.set_block_state(BlockCoord::new(0, 80, 0), fluid::LAVA);
        assert!(world.body_in_lava(0.5, 80.0, 0.5));
        assert!(!world.body_in_water(0.5, 80.0, 0.5));
    }
}
