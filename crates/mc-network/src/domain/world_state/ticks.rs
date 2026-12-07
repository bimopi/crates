// Simulación de bloques sobre el mundo real: ticks programados, avisos a vecinos,
// ticks aleatorios por sección y placas de presión. La lógica está en
// `block_update`, `random_tick`, `fire` y `redstone`; aquí solo se adapta el mundo.

/// Radio en chunks alrededor de cada jugador con ticks aleatorios, como
/// `simulation-distance` (vanilla usa 10; el cliente de aquí pide como mucho 10).
pub const SIMULATION_DISTANCE: i32 = 8;
/// Los ticks aleatorios pueden calcular luz de chunks enteros. Se limita el trabajo
/// discrecional por tic sin retrasar placas, avisos ni ticks programados.
const RANDOM_TICK_BUDGET: Duration = Duration::from_millis(10);
/// Biomas que queman antes el fuego (`increased_fire_burnout` en su JSON).
const HUMID_BIOMES: [&str; 8] = [
    "minecraft:bamboo_jungle",
    "minecraft:jungle",
    "minecraft:mangrove_swamp",
    "minecraft:mushroom_fields",
    "minecraft:swamp",
    "minecraft:frozen_peaks",
    "minecraft:jagged_peaks",
    "minecraft:snowy_slopes",
];
/// Biomas sin lluvia (`has_precipitation: false` en el Overworld).
const DRY_BIOMES: [&str; 7] = [
    "minecraft:desert",
    "minecraft:savanna",
    "minecraft:savanna_plateau",
    "minecraft:windswept_savanna",
    "minecraft:badlands",
    "minecraft:eroded_badlands",
    "minecraft:wooded_badlands",
];
/// Hasta cuántos bloques por encima se busca un techo que tape la lluvia.
const RAIN_ROOF_SCAN: i32 = 64;

/// Una entidad para las placas de presión: dónde tiene los pies y si está viva.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityFeet {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub living: bool,
}

impl EntityFeet {
    fn cell(&self) -> BlockCoord {
        BlockCoord::new(self.x.floor() as i32, self.y.floor() as i32, self.z.floor() as i32)
    }
}

/// Lo que hizo un paso de bloques, para anunciarlo.
#[derive(Debug, Default, Clone)]
pub struct BlockTickEvents {
    /// `(posición, estado anterior, estado nuevo)` en orden de escritura.
    pub changed: Vec<(BlockCoord, i32, i32)>,
    /// Bloques rotos que sueltan su botín: posición y estado que tenían.
    pub broken: Vec<(BlockCoord, i32)>,
    /// TNT que hay que encender: casilla y mecha.
    pub primed: Vec<(BlockCoord, i32)>,
}

/// El mundo visto por la simulación de bloques.
struct WorldLevel<'a> {
    world: &'a mut WorldState,
    players: &'a [(f64, f64)],
    entities: &'a [EntityFeet],
    darken: i32,
    raining: bool,
    changed: Vec<(BlockCoord, i32, i32)>,
}

impl super::level::BlockLevel for WorldLevel<'_> {
    fn state(&self, position: BlockCoord) -> i32 {
        self.world.block_state(position)
    }

    fn set(&mut self, position: BlockCoord, state: i32) -> bool {
        let old = self.world.block_state(position);
        if !self.world.set_block_state(position, state) {
            return false;
        }
        self.changed.push((position, old, state));
        true
    }

    fn sim(&mut self) -> &mut super::scheduled_ticks::BlockSimulation {
        &mut self.world.block_sim
    }

    fn sim_ref(&self) -> &super::scheduled_ticks::BlockSimulation {
        &self.world.block_sim
    }

    fn light(&mut self, position: BlockCoord) -> (u8, u8) {
        self.world.light_at(position)
    }

    fn sky_darken(&self) -> i32 {
        self.darken
    }

    fn is_raining(&self) -> bool {
        self.raining
    }

    fn raining_at(&self, position: BlockCoord) -> bool {
        self.raining && self.world.open_to_rain(position)
    }

    fn difficulty(&self) -> i32 {
        self.world.difficulty
    }

    fn entities_on(&self, position: BlockCoord) -> (u32, u32) {
        let mut all = 0;
        let mut living = 0;
        for entity in self.entities {
            if entity.cell() == position {
                all += 1;
                if entity.living {
                    living += 1;
                }
            }
        }
        (all, living)
    }

    fn increased_fire_burnout(&self, position: BlockCoord) -> bool {
        let biome = self.world.column_at(position.x, position.z).biome;
        HUMID_BIOMES.contains(&biome.registry_name())
    }

    fn simulates(&self, position: BlockCoord) -> bool {
        self.world.is_simulated(position)
    }

    fn dimension(&self) -> super::dimensions::Dimension {
        self.world.dimension
    }

    fn can_spread_fire_around(&self, position: BlockCoord) -> bool {
        let radius = self.world.game_rules.int("fire_spread_radius_around_player");
        if radius < 0 {
            return true;
        }
        if radius == 0 {
            return false;
        }
        let max_sq = f64::from(radius) * f64::from(radius);
        let (x, z) = (f64::from(position.x) + 0.5, f64::from(position.z) + 0.5);
        self.players.iter().any(|&(px, pz)| {
            let (dx, dz) = (px - x, pz - z);
            dx * dx + dz * dz <= max_sq
        })
    }

    fn tnt_explodes(&self) -> bool {
        self.world.game_rules.bool("tnt_explodes")
    }
}

/// El mundo como vista de señal: conoce la salida guardada de los comparadores.
impl super::redstone::signal::SignalView for WorldState {
    fn state_at(&self, position: BlockCoord) -> i32 {
        self.block_state(position)
    }

    fn comparator_output(&self, position: BlockCoord) -> Option<u8> {
        self.block_sim.comparator_outputs.get(&position).copied()
    }
}

impl WorldState {
    /// Cambios del polvo de redstone alrededor de `origin` (sin aplicarlos).
    pub fn wire_changes(&self, origin: BlockCoord) -> Vec<super::redstone::Change> {
        super::redstone::refresh_view(origin, self)
    }

    /// Luz de cielo y de bloque de una celda para el tic. Si el chunk ya tiene luz
    /// propagada, esa. Si no (acaba de generarse o la decoración la tiró), la columna:
    /// el cielo baja en vertical y la luz de bloque solo viaja por esa columna. No
    /// construye la luz de los vecinos: eso es lo que alargaba el tic a 40–90 ms al
    /// entrar. El paquete del chunk sigue calculando la luz completa en `prefill_light`.
    pub fn light_at(&self, position: BlockCoord) -> (u8, u8) {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        if !self.terrain.contains_key(&chunk) {
            return (15, 0);
        }
        if let Some(light) = self.light_cache.get(&chunk) {
            let x = position.x.rem_euclid(16) as usize;
            let z = position.z.rem_euclid(16) as usize;
            return (
                light::sky_at(light, x, position.y, z),
                light::block_at(light, x, position.y, z),
            );
        }
        self.column_light(position)
    }

    /// Luz sin propagar a los lados. El cielo resta la opacidad desde el techo hasta
    /// la celda. Una fuente en la misma columna llega restando opacidad, como el aire
    /// que resta 1 por bloque.
    fn column_light(&self, position: BlockCoord) -> (u8, u8) {
        let top = self.column_at(position.x, position.z).sky_top.max(position.y);
        let mut sky = 15u8;
        for y in (position.y..=top).rev() {
            let state = self.block_state(BlockCoord::new(position.x, y, position.z));
            sky = sky.saturating_sub(light::state_light(state).1);
        }
        let mut block = 0u8;
        for dy in -15i32..=15 {
            let y = position.y + dy;
            if !is_in_world(y) {
                continue;
            }
            let emitter = BlockCoord::new(position.x, y, position.z);
            let (emit, _) = light::state_light(self.block_state(emitter));
            if emit == 0 {
                continue;
            }
            let mut level = emit;
            let step = -dy.signum();
            let mut at = y;
            while at != position.y && level > 0 {
                at += step;
                let damp = light::state_light(self.block_state(BlockCoord::new(position.x, at, position.z)))
                    .1
                    .max(1);
                level = level.saturating_sub(damp);
            }
            block = block.max(level);
        }
        (sky, block)
    }

    /// ¿Le cae la lluvia a la casilla? Cielo abierto y bioma con lluvia, sin mirar si
    /// llueve ahora (`isRainingAt` sin el clima).
    pub fn open_to_rain(&self, position: BlockCoord) -> bool {
        if self.dimension != super::dimensions::Dimension::Overworld {
            return false;
        }
        let column = self.column_at(position.x, position.z);
        let name = column.biome.registry_name();
        if column.biome.snowy() || DRY_BIOMES.contains(&name) {
            return false;
        }
        if position.y < column.sky_top {
            return false;
        }
        let top = (MIN_Y + WORLD_HEIGHT as i32 - 1).min(position.y + RAIN_ROOF_SCAN);
        for y in position.y + 1..=top {
            let state = self.block_state(BlockCoord::new(position.x, y, position.z));
            if (!super::heightmap::is_air(state) && !super::foliage::passes_through(state))
                || fluid::is_fluid(state)
            {
                return false;
            }
        }
        true
    }

    /// Daño que hace el fuego que toca el cuerpo, si lo toca (el de almas, el doble).
    pub fn body_in_fire(&self, x: f64, y: f64, z: f64) -> Option<f32> {
        let damage = std::cell::Cell::new(None);
        self.body_hits(x, y, z, |position| {
            let state = self.block_state(position);
            if super::block_state::is(state, "soul_fire") {
                damage.set(Some(super::fire::SOUL_FIRE_DAMAGE));
            } else if super::block_state::is(state, "fire") && damage.get().is_none() {
                damage.set(Some(super::fire::FIRE_DAMAGE));
            }
            false
        });
        damage.get()
    }

    /// El azar compartido de la simulación de bloques (mechas de TNT, fuego...).
    pub fn block_random(&mut self) -> &mut super::scheduled_ticks::TickRandom {
        &mut self.block_sim.random
    }

    /// Ticks programados pendientes, para diagnóstico.
    pub fn scheduled_tick_count(&self) -> usize {
        self.block_sim.ticks.len()
    }

    /// Un tic de bloques: placas pisadas, avisos y ticks programados, y los ticks
    /// aleatorios de los chunks que rodean a `players` (x, z).
    pub fn step_blocks(&mut self, players: &[(f64, f64)], entities: &[EntityFeet]) -> BlockTickEvents {
        let darken = super::level::sky_darken(self.time, self.weather);
        let raining =
            self.dimension == super::dimensions::Dimension::Overworld && self.weather != weather::CLEAR;
        let candidates = self.random_tick_candidates(players);
        let mut level = WorldLevel {
            world: self,
            players,
            entities,
            darken,
            raining,
            changed: Vec::new(),
        };
        for entity in entities {
            super::redstone::components::entity_inside(&mut level, entity.cell());
        }
        super::block_update::run_tick(&mut level);
        let random_started = Instant::now();
        for position in candidates {
            if random_started.elapsed() >= RANDOM_TICK_BUDGET {
                break;
            }
            // El estado puede haber cambiado por un tick anterior del mismo tic.
            let state = super::level::BlockLevel::state(&level, position);
            if super::random_tick::is_randomly_ticking(state) {
                super::random_tick::random_tick(&mut level, position, state);
            }
        }
        super::block_update::process_changes(&mut level);
        let changed = std::mem::take(&mut level.changed);
        BlockTickEvents {
            changed,
            broken: std::mem::take(&mut self.block_sim.broken),
            primed: std::mem::take(&mut self.block_sim.primed),
        }
    }

    /// Dispensadores y soltadores que dispararon con la redstone desde la última vez.
    pub fn take_dispensed(&mut self) -> Vec<BlockCoord> {
        std::mem::take(&mut self.block_sim.dispensed)
    }

    /// Las celdas que eligen los ticks aleatorios este tic: `RANDOM_TICK_SPEED` por
    /// sección de cada chunk cercano, quedándose solo con las que tienen tick.
    fn random_tick_candidates(&mut self, players: &[(f64, f64)]) -> Vec<BlockCoord> {
        let speed = self.game_rules.int("random_tick_speed").max(0) as usize;
        if speed == 0 || players.is_empty() {
            return Vec::new();
        }
        let mut chunks = HashSet::new();
        for &(x, z) in players {
            let (center_x, center_z) = (chunk_coord(x), chunk_coord(z));
            for dx in -SIMULATION_DISTANCE..=SIMULATION_DISTANCE {
                for dz in -SIMULATION_DISTANCE..=SIMULATION_DISTANCE {
                    let chunk = (center_x + dx, center_z + dz);
                    if self.terrain.contains_key(&chunk) {
                        chunks.insert(chunk);
                    }
                }
            }
        }
        let mut chunks: Vec<(i32, i32)> = chunks.into_iter().collect();
        chunks.sort_unstable();
        // Cuando se agota el presupuesto, el mismo extremo del mapa no se queda
        // con todos los ticks por ser el primero en orden de coordenadas.
        if !chunks.is_empty() {
            let offset = (self.block_sim.game_time as usize) % chunks.len();
            chunks.rotate_left(offset);
        }
        let mut candidates = Vec::new();
        let random = &mut self.block_sim.random;
        for chunk in chunks {
            let Some(terrain) = self.terrain.get(&chunk) else {
                continue;
            };
            let edits = self.chunk_overrides.get(&chunk);
            for section in 0..SECTION_COUNT {
                for _ in 0..speed {
                    let pick = random.next_int(4096) as usize;
                    // Mismo orden que el terreno y las ediciones: altura·256 + z·16 + x.
                    let index = section * 4096 + pick;
                    let state = edits
                        .and_then(|cells| cells.get(&index).copied())
                        .unwrap_or_else(|| i32::from(terrain.block_states[index]));
                    if super::random_tick::is_randomly_ticking(state) {
                        let position = BlockCoord::new(
                            chunk.0 * 16 + (pick & 15) as i32,
                            MIN_Y + (index / 256) as i32,
                            chunk.1 * 16 + ((pick >> 4) & 15) as i32,
                        );
                        candidates.push(position);
                    }
                }
            }
        }
        candidates
    }
}

#[cfg(test)]
mod block_tick_tests {
    use super::*;
    use crate::domain::block_state;

    #[test]
    fn random_ticks_reach_the_chunks_around_a_player_and_grow_crops() {
        let mut world = WorldState::flat();
        let farmland = block_state::with_int(block_state::default_state("farmland"), "moisture", 7);
        let wheat = block_state::default_state("wheat");
        for x in 0..16 {
            for z in 0..16 {
                world.set_block_state(BlockCoord::new(x, 63, z), farmland);
                world.set_block_state(BlockCoord::new(x, 64, z), wheat);
            }
        }
        // Agua al lado para que la tierra no se seque.
        world.set_block_state(BlockCoord::new(16, 63, 8), fluid::WATER);
        let started = Instant::now();
        for _ in 0..2000 {
            world.step_blocks(&[(8.0, 8.0)], &[]);
        }
        let per_tick = started.elapsed() / 2000;
        println!("tic de bloques con 81 chunks: {per_tick:?}");
        let grown = (0..16)
            .flat_map(|x| (0..16).map(move |z| BlockCoord::new(x, 64, z)))
            .filter(|&cell| block_state::get_int(world.block_state(cell), "age") > Some(0))
            .count();
        // ~375 ticks aleatorios caen en el campo y cada uno crece 1 de cada 6
        // (tierra húmeda, filas en las dos direcciones): unos 60 crecimientos.
        assert!((20..=120).contains(&grown), "crecieron {grown} de 256");
        // Sin jugadores no hay ticks aleatorios.
        let mut idle = WorldState::flat();
        idle.set_block_state(BlockCoord::new(0, 63, 0), farmland);
        idle.set_block_state(BlockCoord::new(0, 64, 0), wheat);
        for _ in 0..500 {
            idle.step_blocks(&[], &[]);
        }
        assert_eq!(idle.block_state(BlockCoord::new(0, 64, 0)), wheat);
    }

    #[test]
    fn a_cold_chunk_answers_light_from_its_column_without_filling_the_cache() {
        let world = WorldState::flat();
        let (sky, block) = world.light_at(BlockCoord::new(0, 80, 0));
        assert_eq!((sky, block), (15, 0));
        let (underground, _) = world.light_at(BlockCoord::new(0, 40, 0));
        assert_eq!(underground, 0);
        assert!(
            !world.light_cache.contains_key(&(0, 0)),
            "el tic no debe construir la luz propagada"
        );
    }
}
