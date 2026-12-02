//! Acuíferos de vanilla 26.3 (`Aquifer.NoiseBasedAquifer`).
//!
//! Cada hueco que deja la densidad (`final_density <= 0`) decide si es aire de cueva,
//! agua o lava. El mundo se divide en celdas de 16×12×16 con un punto al azar dentro de
//! cada una; cada punto tiene su nivel de fluido (el del mar, uno local o ninguno) según
//! el ruido de inundación y la superficie preliminar. Un bloque mira los puntos más
//! cercanos: si dos con niveles distintos están casi a la misma distancia, entre ellos
//! queda una pared de piedra (la barrera), y así hay lagos subterráneos a otra altura y
//! cuevas secas bajo el nivel del mar. Por debajo de y = -54 manda la lava.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::super::vanilla_density::Density;
use super::super::vanilla_random::XoroshiroPositionalFactory;
use super::super::vanilla_worldgen::VanillaWorldgen;

/// `DimensionType.WAY_BELOW_MIN_Y`: el nivel de un punto sin fluido.
const WAY_BELOW_MIN_Y: i32 = -2032 << 4;
/// Por debajo de esta `y` el fluido global es lava.
const LAVA_LEVEL: i32 = -54;
const SURFACE_OFFSETS: [(i32, i32); 13] = [
    (0, 0),
    (-2, -1),
    (-1, -1),
    (0, -1),
    (1, -1),
    (-3, 0),
    (-2, 0),
    (-1, 0),
    (1, 0),
    (-2, 1),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// `Aquifer.FluidStatus`: hasta qué altura llega el fluido y cuál es.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FluidStatus {
    level: i32,
    fluid: i32,
}

impl FluidStatus {
    /// `at(y)`: el fluido por debajo del nivel, aire encima.
    fn at(self, y: i32) -> i32 {
        if y < self.level {
            self.fluid
        } else {
            0
        }
    }
}

/// Las seis funciones de densidad de los acuíferos, en el orden de `AquiferSampler::noises`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AquiferNoise {
    Barrier,
    Floodedness,
    Spread,
    Lava,
    Exclusion,
    Surface,
}

impl AquiferNoise {
    pub const ALL: [AquiferNoise; 6] = [
        AquiferNoise::Barrier,
        AquiferNoise::Floodedness,
        AquiferNoise::Spread,
        AquiferNoise::Lava,
        AquiferNoise::Exclusion,
        AquiferNoise::Surface,
    ];
}

/// Quién evalúa las funciones de los acuíferos. El generador del overworld las tiene
/// compiladas en su programa de densidad (rápido y sin estado compartido entre hilos);
/// `Interpreted` usa el intérprete de árbol (pruebas, otros generadores).
pub trait AquiferEval {
    fn eval(&mut self, noise: AquiferNoise, x: i32, y: i32, z: i32) -> f64;
}

/// Evalúa con el intérprete de árbol de `VanillaWorldgen`.
pub struct Interpreted<'a> {
    pub worldgen: &'a VanillaWorldgen,
    pub sampler: &'a AquiferSampler,
}

impl AquiferEval for Interpreted<'_> {
    fn eval(&mut self, noise: AquiferNoise, x: i32, y: i32, z: i32) -> f64 {
        f64::from(self.worldgen.eval(self.sampler.noise(noise), x, y, z))
    }
}

/// Los ruidos y ajustes de los acuíferos de un `noise_settings`.
pub struct AquiferSampler {
    barrier: Arc<Density>,
    floodedness: Arc<Density>,
    spread: Arc<Density>,
    lava: Arc<Density>,
    exclusion: Arc<Density>,
    surface: Arc<Density>,
    factory: XoroshiroPositionalFactory,
    sea_level: i32,
    fluid: i32,
    lava_state: i32,
    default_block: i32,
}

impl std::fmt::Debug for AquiferSampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AquiferSampler")
            .field("sea_level", &self.sea_level)
            .finish()
    }
}

impl AquiferSampler {
    /// Lee la sección `aquifers` del ajuste de ruido. `None` si el ajuste no tiene
    /// acuíferos (el Nether y el End): entonces vale el fluido global.
    pub fn load(
        worldgen: &VanillaWorldgen,
        data_root: &std::path::Path,
        settings: &str,
    ) -> Result<Option<Self>, String> {
        let path = data_root.join(format!("worldgen/noise_settings/{settings}.json"));
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let Some(aquifers) = value
            .get("aquifers")
            .filter(|aquifers| aquifers.is_object())
        else {
            return Ok(None);
        };
        let resolve = |field: &str| -> Result<Arc<Density>, String> {
            let entry = aquifers
                .get(field)
                .ok_or_else(|| format!("aquifers sin \"{field}\""))?;
            match entry {
                serde_json::Value::String(name) => worldgen.resolved(name),
                inline => worldgen.resolve_inline(inline),
            }
        };
        let sea_level = value
            .get("sea_level")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(63) as i32;
        let mut aquifer_random = worldgen
            .positional_state()
            .from_hash_of("minecraft:aquifer");
        Ok(Some(Self {
            barrier: resolve("barrier")?,
            floodedness: resolve("fluid_level_floodedness")?,
            spread: resolve("fluid_level_spread")?,
            lava: resolve("lava")?,
            exclusion: resolve("exclusion")?,
            surface: resolve("surface_level")?,
            factory: aquifer_random.fork_positional(),
            sea_level,
            fluid: super::super::fluid::WATER,
            lava_state: super::super::fluid::LAVA,
            default_block: super::super::flat_world::BLOCK_STATE_STONE,
        }))
    }

    /// El árbol de una de sus funciones (para compilarla aparte).
    pub fn noise(&self, noise: AquiferNoise) -> &Arc<Density> {
        match noise {
            AquiferNoise::Barrier => &self.barrier,
            AquiferNoise::Floodedness => &self.floodedness,
            AquiferNoise::Spread => &self.spread,
            AquiferNoise::Lava => &self.lava,
            AquiferNoise::Exclusion => &self.exclusion,
            AquiferNoise::Surface => &self.surface,
        }
    }

    /// El `FluidPicker` global: lava bajo y = -54, el mar debajo de su nivel.
    fn global(&self, y: i32) -> FluidStatus {
        if y < LAVA_LEVEL.min(self.sea_level) {
            FluidStatus {
                level: LAVA_LEVEL,
                fluid: self.lava_state,
            }
        } else {
            FluidStatus {
                level: self.sea_level,
                fluid: self.fluid,
            }
        }
    }

    /// Rellena los huecos de un chunk (estados en el orden del paquete, aire donde la
    /// densidad no puso piedra). `density` da `final_density` de un bloque: solo se pide
    /// donde hace falta comprobar una barrera.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_chunk(
        &self,
        noise: &mut dyn AquiferEval,
        chunk_x: i32,
        chunk_z: i32,
        min_y: i32,
        height: i32,
        density: &dyn Fn(i32, i32, i32) -> f64,
        states: &mut [i32],
    ) {
        let mut chunk = ChunkAquifer::new(self, noise, chunk_x, chunk_z, min_y, height);
        let max_y = min_y + height - 1;
        for local_y in 0..height {
            let y = min_y + local_y;
            for local_z in 0..16 {
                for local_x in 0..16 {
                    let index =
                        (local_y as usize) * 256 + (local_z as usize) * 16 + local_x as usize;
                    if states[index] != 0 {
                        continue;
                    }
                    let (x, z) = (chunk_x * 16 + local_x, chunk_z * 16 + local_z);
                    let state = chunk.substance(x, y, z, density);
                    states[index] = state.unwrap_or(self.default_block);
                }
            }
        }
        let _ = max_y;
    }
}

/// El estado de un chunk: puntos de las celdas, sus fluidos y la superficie por celda
/// de 4×4 (las cachés de `NoiseBasedAquifer`).
struct ChunkAquifer<'a> {
    config: &'a AquiferSampler,
    noise: RefCell<&'a mut dyn AquiferEval>,
    locations: HashMap<(i32, i32, i32), (i32, i32, i32)>,
    statuses: HashMap<(i32, i32, i32), FluidStatus>,
    surfaces: HashMap<(i32, i32), i32>,
    skip_above: i32,
}

fn grid_xz(block: i32) -> i32 {
    block >> 4
}

fn grid_y(block: i32) -> i32 {
    block.div_euclid(12)
}

fn similarity(first: i32, second: i32) -> f64 {
    1.0 - f64::from(second - first) / 25.0
}

/// `FLOWING_UPDATE_SIMULARITY`: solo decide si se programa un tick de fluido.
#[allow(dead_code)]
fn flowing_similarity() -> f64 {
    similarity(100, 144)
}

fn clamped_map(value: f64, from_min: f64, from_max: f64, to_min: f64, to_max: f64) -> f64 {
    let t = ((value - from_min) / (from_max - from_min)).clamp(0.0, 1.0);
    to_min + t * (to_max - to_min)
}

fn map(value: f64, from_min: f64, from_max: f64, to_min: f64, to_max: f64) -> f64 {
    to_min + (value - from_min) / (from_max - from_min) * (to_max - to_min)
}

impl<'a> ChunkAquifer<'a> {
    fn new(
        config: &'a AquiferSampler,
        noise: &'a mut dyn AquiferEval,
        chunk_x: i32,
        chunk_z: i32,
        min_y: i32,
        height: i32,
    ) -> Self {
        let mut chunk = Self {
            config,
            noise: RefCell::new(noise),
            locations: HashMap::new(),
            statuses: HashMap::new(),
            surfaces: HashMap::new(),
            skip_above: i32::MAX,
        };
        // El techo por encima del que no hay acuíferos locales: la superficie más alta
        // de la zona más un margen (`skipSamplingAboveY`).
        let (min_x, max_x) = (chunk_x * 16, chunk_x * 16 + 15);
        let (min_z, max_z) = (chunk_z * 16, chunk_z * 16 + 15);
        let min_grid_x = grid_xz(min_x - 5);
        let max_grid_x = grid_xz(max_x - 5) + 1;
        let min_grid_z = grid_xz(min_z - 5);
        let max_grid_z = grid_xz(max_z - 5) + 1;
        let mut max_surface = i32::MIN;
        let mut qx = (min_grid_x << 4) >> 2;
        while qx <= ((max_grid_x << 4) + 9) >> 2 {
            let mut qz = (min_grid_z << 4) >> 2;
            while qz <= ((max_grid_z << 4) + 9) >> 2 {
                max_surface = max_surface.max(chunk.surface_level(qx << 2, qz << 2));
                qz += 1;
            }
            qx += 1;
        }
        let adjusted = max_surface + 8;
        let skip_grid_y = grid_y(adjusted + 12) + 1;
        chunk.skip_above = skip_grid_y * 12 + 11 - 1;
        let _ = (min_y, height);
        chunk
    }

    /// Superficie preliminar en la celda de 4×4 del bloque.
    fn surface_level(&mut self, block_x: i32, block_z: i32) -> i32 {
        let (qx, qz) = ((block_x >> 2) << 2, (block_z >> 2) << 2);
        if let Some(&level) = self.surfaces.get(&(qx, qz)) {
            return level;
        }
        let level = self.eval(AquiferNoise::Surface, qx, 0, qz).floor() as i32;
        self.surfaces.insert((qx, qz), level);
        level
    }

    fn location(&mut self, grid: (i32, i32, i32)) -> (i32, i32, i32) {
        if let Some(&location) = self.locations.get(&grid) {
            return location;
        }
        let mut random = self.config.factory.at(grid.0, grid.1, grid.2);
        let x = (grid.0 << 4) + random.next_int_bounded(10);
        let y = grid.1 * 12 + random.next_int_bounded(9);
        let z = (grid.2 << 4) + random.next_int_bounded(10);
        self.locations.insert(grid, (x, y, z));
        (x, y, z)
    }

    fn status(&mut self, grid: (i32, i32, i32)) -> FluidStatus {
        if let Some(&status) = self.statuses.get(&grid) {
            return status;
        }
        let (x, y, z) = self.location(grid);
        let status = self.compute_fluid(x, y, z);
        self.statuses.insert(grid, status);
        status
    }

    fn eval(&self, noise: AquiferNoise, x: i32, y: i32, z: i32) -> f64 {
        self.noise.borrow_mut().eval(noise, x, y, z)
    }

    /// `computeFluid` del punto de una celda.
    fn compute_fluid(&mut self, x: i32, y: i32, z: i32) -> FluidStatus {
        let global = self.config.global(y);
        let mut lowest = i32::MAX;
        let top = y + 12;
        let bottom = y - 12;
        let mut center_under_fluid = false;
        for (ox, oz) in SURFACE_OFFSETS {
            let (sx, sz) = (x + (ox << 4), z + (oz << 4));
            let surface = self.surface_level(sx, sz);
            let adjusted = surface + 8;
            let start = ox == 0 && oz == 0;
            if start && bottom > adjusted {
                return global;
            }
            let pokes = top > adjusted;
            if pokes || start {
                let at_surface = self.config.global(adjusted);
                if at_surface.at(adjusted) != 0 {
                    if start {
                        center_under_fluid = true;
                    }
                    if pokes {
                        return at_surface;
                    }
                }
            }
            lowest = lowest.min(surface);
        }
        let level = self.surface_fluid_level(x, y, z, global, lowest, center_under_fluid);
        FluidStatus {
            level,
            fluid: self.fluid_type(x, y, z, global, level),
        }
    }

    fn surface_fluid_level(
        &self,
        x: i32,
        y: i32,
        z: i32,
        global: FluidStatus,
        lowest: i32,
        center_under: bool,
    ) -> i32 {
        let (partial, full) = if self.eval(AquiferNoise::Exclusion, x, y, z) > 0.0 {
            (-1.0, -1.0)
        } else {
            let below = lowest + 8 - y;
            let factor = if center_under {
                clamped_map(f64::from(below), 0.0, 64.0, 1.0, 0.0)
            } else {
                0.0
            };
            let noise = self
                .eval(AquiferNoise::Floodedness, x, y, z)
                .clamp(-1.0, 1.0);
            let full_threshold = map(factor, 1.0, 0.0, -0.3, 0.8);
            let partial_threshold = map(factor, 1.0, 0.0, -0.8, 0.4);
            (noise - partial_threshold, noise - full_threshold)
        };
        if full > 0.0 {
            global.level
        } else if partial > 0.0 {
            let cell = (x.div_euclid(16), y.div_euclid(40), z.div_euclid(16));
            let middle = cell.1 * 40 + 20;
            let spread = self.eval(AquiferNoise::Spread, cell.0, cell.1, cell.2) * 10.0;
            let quantized = (spread / 3.0).floor() as i32 * 3;
            lowest.min(middle + quantized)
        } else {
            WAY_BELOW_MIN_Y
        }
    }

    fn fluid_type(&self, x: i32, y: i32, z: i32, global: FluidStatus, level: i32) -> i32 {
        if level <= -10 && level != WAY_BELOW_MIN_Y && global.fluid != self.config.lava_state {
            let cell = (x.div_euclid(64), y.div_euclid(40), z.div_euclid(64));
            if self.eval(AquiferNoise::Lava, cell.0, cell.1, cell.2).abs() > 0.3 {
                return self.config.lava_state;
            }
        }
        global.fluid
    }

    /// `computeSubstance` para un bloque sin piedra: `Some(estado)` (aire, agua o lava)
    /// o `None` si toca piedra (una barrera entre dos acuíferos).
    fn substance(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        density: &dyn Fn(i32, i32, i32) -> f64,
    ) -> Option<i32> {
        let global = self.config.global(y);
        if y > self.skip_above {
            return Some(global.at(y));
        }
        if global.at(y) == self.config.lava_state {
            return Some(self.config.lava_state);
        }
        let anchor = (grid_xz(x - 5), grid_y(y + 1), grid_xz(z - 5));
        let mut closest = [(i32::MAX, (0, 0, 0)); 4];
        for gx in 0..=1 {
            for gy in -1..=1 {
                for gz in 0..=1 {
                    let grid = (anchor.0 + gx, anchor.1 + gy, anchor.2 + gz);
                    let location = self.location(grid);
                    let (dx, dy, dz) = (location.0 - x, location.1 - y, location.2 - z);
                    let distance = dx * dx + dy * dy + dz * dz;
                    // Inserción ordenada con `>=`, como el Java (los empates desplazan).
                    if let Some(slot) = closest.iter().position(|(known, _)| *known >= distance) {
                        closest.copy_within(slot..3, slot + 1);
                        closest[slot] = (distance, grid);
                    }
                }
            }
        }
        let status1 = self.status(closest[0].1);
        let similarity12 = similarity(closest[0].0, closest[1].0);
        let fluid = status1.at(y);
        if similarity12 <= 0.0 {
            return Some(fluid);
        }
        if fluid == self.config.fluid
            && self.config.global(y - 1).at(y - 1) == self.config.lava_state
        {
            return Some(fluid);
        }
        let block_density = density(x, y, z);
        let mut barrier = f64::NAN;
        let status2 = self.status(closest[1].1);
        if block_density + similarity12 * self.pressure(x, y, z, &mut barrier, status1, status2)
            > 0.0
        {
            return None;
        }
        let status3 = self.status(closest[2].1);
        let similarity13 = similarity(closest[0].0, closest[2].0);
        if similarity13 > 0.0
            && block_density
                + similarity12
                    * similarity13
                    * self.pressure(x, y, z, &mut barrier, status1, status3)
                > 0.0
        {
            return None;
        }
        let similarity23 = similarity(closest[1].0, closest[2].0);
        if similarity23 > 0.0
            && block_density
                + similarity12
                    * similarity23
                    * self.pressure(x, y, z, &mut barrier, status2, status3)
                > 0.0
        {
            return None;
        }
        Some(fluid)
    }

    /// `calculatePressure`: cuánto empuja la barrera entre dos acuíferos.
    fn pressure(
        &self,
        x: i32,
        y: i32,
        z: i32,
        barrier: &mut f64,
        first: FluidStatus,
        second: FluidStatus,
    ) -> f64 {
        let (a, b) = (first.at(y), second.at(y));
        let (water, lava) = (self.config.fluid, self.config.lava_state);
        if (a == lava && b == water) || (a == water && b == lava) {
            return 2.0;
        }
        let diff = (first.level - second.level).abs();
        if diff == 0 {
            return 0.0;
        }
        let average = 0.5 * (f64::from(first.level) + f64::from(second.level));
        let above = f64::from(y) + 0.5 - average;
        let towards_middle = f64::from(diff) / 2.0 - above.abs();
        let gradient = if above > 0.0 {
            if towards_middle > 0.0 {
                towards_middle / 1.5
            } else {
                towards_middle / 2.5
            }
        } else {
            let center = 3.0 + towards_middle;
            if center > 0.0 {
                center / 3.0
            } else {
                center / 10.0
            }
        };
        let noise = if (-2.0..=2.0).contains(&gradient) {
            if barrier.is_nan() {
                *barrier = self.eval(AquiferNoise::Barrier, x, y, z);
            }
            *barrier
        } else {
            0.0
        };
        2.0 * (noise + gradient)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_estado_de_fluido_corta_en_su_nivel() {
        let status = FluidStatus {
            level: 63,
            fluid: 89,
        };
        assert_eq!(status.at(62), 89);
        assert_eq!(status.at(63), 0);
    }

    #[test]
    fn la_similitud_y_los_mapas_siguen_a_vanilla() {
        assert_eq!(similarity(10, 10), 1.0);
        assert_eq!(similarity(0, 25), 0.0);
        assert!((flowing_similarity() - (1.0 - 44.0 / 25.0)).abs() < 1e-12);
        assert_eq!(clamped_map(80.0, 0.0, 64.0, 1.0, 0.0), 0.0);
        assert_eq!(map(0.0, 1.0, 0.0, -0.3, 0.8), 0.8);
    }

    #[test]
    fn la_lava_manda_bajo_menos_cincuenta_y_cuatro() {
        let Some(root) = super::super::tests::data_root() else {
            return;
        };
        let Ok(worldgen) = VanillaWorldgen::load(&root, 1) else {
            return;
        };
        let sampler = AquiferSampler::load(&worldgen, &root, "overworld")
            .expect("ajuste")
            .expect("con acuíferos");
        assert_eq!(
            sampler.global(-60).at(-60),
            super::super::super::fluid::LAVA
        );
        assert_eq!(sampler.global(0).at(0), super::super::super::fluid::WATER);
        assert_eq!(sampler.global(70).at(70), 0);
        let mut states = vec![0i32; 384 * 256];
        sampler.fill_chunk(
            &mut Interpreted {
                worldgen: &worldgen,
                sampler: &sampler,
            },
            0,
            0,
            -64,
            384,
            &|_, _, _| -1.0,
            &mut states,
        );
        // Todo era hueco: bajo -54 hay lava y arriba del todo aire.
        assert_eq!(states[0], super::super::super::fluid::LAVA);
        assert_eq!(states[383 * 256], 0);
    }
}
