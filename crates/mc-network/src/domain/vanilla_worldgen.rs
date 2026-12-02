//! Evaluador del generador de terreno de vanilla 26.3. Carga los JSON de
//! `worldgen` (funciones de densidad, ruidos y ajustes del overworld), resuelve las
//! referencias entre funciones y evalúa el árbol en `f32` con el mismo orden de
//! operaciones que Java. Port de `DensityFunctions`, `NoiseChunk` (evaluación por
//! bloque), `BlendedNoise`, `SmearedPerlinNoise` y `CubicSpline`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::vanilla_density::{
    parse, Axis, BinaryOp, Density, RoundOp, Simple, Spline, SplinePoint, UnaryOp,
};
use super::vanilla_noise::{
    lerp3, wrap_coordinate, NoiseParameters, NormalNoise, Normalization, PerlinNoise,
};
use super::vanilla_random::{XoroshiroPositionalFactory, XoroshiroRandomSource};

const BLEND_XZ_MULTIPLIER: f64 = 684.412;
/// Java pasa `0.99998474F` (float) a un parámetro double: hay que reproducir ese redondeo.
const BLEND_LIMIT_FACTOR: f64 = 0.999_984_74_f32 as f64;
const BLEND_MAIN_FACTOR: f64 = 12.75;
const BLEND_LIMIT_FIRST_OCTAVE: i32 = -15;
const BLEND_MAIN_FIRST_OCTAVE: i32 = -7;
const TERRAIN_SEED_NAME: &str = "minecraft:terrain";

fn leaky_relu(value: f32, factor: f32) -> f32 {
    if value > 0.0 {
        value
    } else {
        value * factor
    }
}

/// Ruido de Perlin "smeared" del terreno antiguo (`SmearedPerlinNoise`): como el de
/// Perlin, pero la coordenada `y` se alarga dentro de cada banda de altura.
#[derive(Debug, Clone)]
struct SmearedPerlinNoise {
    base: PerlinNoise,
    fudge_y_scale: f64,
}

impl SmearedPerlinNoise {
    fn new(random: &mut XoroshiroRandomSource, fudge_y_scale: f64) -> Self {
        Self {
            base: PerlinNoise::new(random),
            fudge_y_scale,
        }
    }

    fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        // El fudge usa la coordenada original, no la envuelta con el desplazamiento.
        let original_y = y;
        let (offset_x, offset_y, offset_z) = self.base.offsets();
        let x = wrap_coordinate(x) + offset_x;
        let y = wrap_coordinate(y) + offset_y;
        let z = wrap_coordinate(z) + offset_z;
        let floor_x = x.floor() as i32;
        let floor_y = y.floor() as i32;
        let floor_z = z.floor() as i32;
        let relative_x = (x - f64::from(floor_x)) as f32;
        let relative_y = y - f64::from(floor_y);
        let relative_z = (z - f64::from(floor_z)) as f32;
        let fudged_y = (relative_y - self.compute_fudge_y(original_y, relative_y)) as f32;
        self.base.sample_with(
            (floor_x, floor_y, floor_z),
            [relative_x, fudged_y, relative_z],
            relative_y as f32,
        )
    }

    fn compute_fudge_y(&self, original_y: f64, relative_y: f64) -> f64 {
        let fudge_limit = if original_y >= 0.0 && original_y < relative_y {
            original_y
        } else {
            relative_y
        };
        let bands = (fudge_limit / self.fudge_y_scale + f64::from(1.0E-7_f32)).floor() as i32;
        f64::from(bands) * self.fudge_y_scale
    }
}

/// Pila de capas de Perlin "smeared", la estructura interna del terreno antiguo.
#[derive(Debug, Clone)]
struct SmearedStack {
    layers: Vec<(SmearedPerlinNoise, f64, f32)>,
}

impl SmearedStack {
    fn sample(&self, x: f64, y: f64, z: f64) -> f32 {
        let mut value = 0.0_f32;
        for (noise, frequency, amplitude) in &self.layers {
            value += amplitude * noise.get(x * frequency, y * frequency, z * frequency);
        }
        value
    }
}

/// `BlendedNoise.createFbm`: una octava por nivel, con la amplitud repartida hacia abajo.
fn create_fbm(
    random: &mut XoroshiroRandomSource,
    first_octave: i32,
    smear_scale_y: f64,
    mut value_factor: f64,
) -> SmearedStack {
    let octaves = -first_octave + 1;
    let mut factor = 1.0_f64;
    value_factor /= 2.0_f64.powi(octaves) - 1.0;
    let mut layers = Vec::with_capacity(octaves as usize);
    for _ in 0..octaves {
        layers.push((
            SmearedPerlinNoise::new(random, smear_scale_y * factor),
            factor,
            value_factor as f32,
        ));
        factor /= 2.0;
        value_factor *= 2.0;
    }
    SmearedStack { layers }
}

/// Los tres juegos de octavas del terreno antiguo: límite inferior, superior y principal.
#[derive(Debug, Clone)]
pub(crate) struct BlendedFbm {
    min_limit: SmearedStack,
    max_limit: SmearedStack,
    main: SmearedStack,
    xz_scale: f64,
    y_scale: f64,
    xz_factor: f64,
    y_factor: f64,
}

impl BlendedFbm {
    fn new(
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
        random: &mut XoroshiroRandomSource,
    ) -> Self {
        let y_multiplier = BLEND_XZ_MULTIPLIER * y_scale;
        let limit_smear_y = y_multiplier * smear_scale_multiplier;
        let main_smear_y = limit_smear_y / y_factor;
        Self {
            min_limit: create_fbm(
                random,
                BLEND_LIMIT_FIRST_OCTAVE,
                limit_smear_y,
                BLEND_LIMIT_FACTOR,
            ),
            max_limit: create_fbm(
                random,
                BLEND_LIMIT_FIRST_OCTAVE,
                limit_smear_y,
                BLEND_LIMIT_FACTOR,
            ),
            main: create_fbm(
                random,
                BLEND_MAIN_FIRST_OCTAVE,
                main_smear_y,
                BLEND_MAIN_FACTOR,
            ),
            xz_scale,
            y_scale,
            xz_factor,
            y_factor,
        }
    }

    /// Como `sample`, pero solo calcula el límite que el valor principal va a usar:
    /// con `choice` 0 o 1 el otro no entra en el resultado (como el `BlendedNoise` de
    /// vanilla, que se salta esas octavas). Da los mismos bits que `sample`.
    pub(crate) fn sample_lazy(&self, x: i32, y: i32, z: i32) -> f32 {
        let x = f64::from(x);
        let y = f64::from(y);
        let z = f64::from(z);
        let xz_multiplier = BLEND_XZ_MULTIPLIER * self.xz_scale;
        let y_multiplier = BLEND_XZ_MULTIPLIER * self.y_scale;
        let main = self.main.sample(
            x * xz_multiplier / self.xz_factor,
            y * y_multiplier / self.y_factor,
            z * xz_multiplier / self.xz_factor,
        );
        let choice = (main + 0.5).clamp(0.0, 1.0);
        if choice == 0.0 {
            self.min_limit
                .sample(x * xz_multiplier, y * y_multiplier, z * xz_multiplier)
        } else if choice == 1.0 {
            self.max_limit
                .sample(x * xz_multiplier, y * y_multiplier, z * xz_multiplier)
        } else {
            let min = self
                .min_limit
                .sample(x * xz_multiplier, y * y_multiplier, z * xz_multiplier);
            let max = self
                .max_limit
                .sample(x * xz_multiplier, y * y_multiplier, z * xz_multiplier);
            min + choice * (max - min)
        }
    }

    fn sample(&self, x: i32, y: i32, z: i32) -> f32 {
        let x = f64::from(x);
        let y = f64::from(y);
        let z = f64::from(z);
        let xz_multiplier = BLEND_XZ_MULTIPLIER * self.xz_scale;
        let y_multiplier = BLEND_XZ_MULTIPLIER * self.y_scale;
        let min = self
            .min_limit
            .sample(x * xz_multiplier, y * y_multiplier, z * xz_multiplier);
        let max = self
            .max_limit
            .sample(x * xz_multiplier, y * y_multiplier, z * xz_multiplier);
        let main = self.main.sample(
            x * xz_multiplier / self.xz_factor,
            y * y_multiplier / self.y_factor,
            z * xz_multiplier / self.xz_factor,
        );
        let choice = (main + 0.5).clamp(0.0, 1.0);
        // Como el lerp compilado de vanilla: alfa 0 o 1 devuelven la rama directa.
        if choice == 0.0 {
            min
        } else if choice == 1.0 {
            max
        } else {
            min + choice * (max - min)
        }
    }
}

/// Clave de una muestra en las cachés: el nodo (por dirección) y la posición.
type SampleKey = (usize, i32, i32, i32);
type FxMap<V> = HashMap<SampleKey, V, FxBuild>;

/// Árboles de densidad ya parseados. Se comparten entre generadores: el JSON no
/// depende de la semilla y parsearlo ocho veces era el segundo que tardaba cada entrada.
struct SharedWorldgen {
    functions: HashMap<String, Arc<Density>>,
    parsed: HashMap<String, Density>,
    noise_params: HashMap<String, NoiseParameters>,
    data_root: PathBuf,
}

/// El generador de un mundo: árboles resueltos, parámetros de ruido y semilla.
pub struct VanillaWorldgen {
    shared: Arc<SharedWorldgen>,
    state: XoroshiroPositionalFactory,
    /// Pocos ruidos por mundo: una lista corta gana a un `HashMap` con candado en cada bloque.
    noises: RefCell<Vec<(String, Arc<NormalNoise>)>>,
    blended: RefCell<Vec<(usize, BlendedFbm)>>,
    cache: RefCell<FxMap<f32>>,
    /// Esquinas ya calculadas de cada celda de interpolación, por nodo y esquina.
    /// Vanilla muestrea una celda una vez y luego interpola; sin esto cada bloque
    /// repetiría el recorrido del árbol para sus ocho esquinas.
    interpolated: RefCell<FxMap<[f32; 8]>>,
    /// La última muestra. El relleno del chunk recorre una celda de 4×8×4 seguida,
    /// y esa celda son decenas de bloques con la misma clave.
    hot_cache: RefCell<Option<(SampleKey, f32)>>,
    hot_interp: RefCell<Option<(SampleKey, [f32; 8])>>,
}

// Los `RefCell` no son `Sync`, así que `Arc<VanillaWorldgen>` no podría moverse a
// otro hilo. Cada generador se usa desde un solo hilo (el que genera sus chunks) y
// sus `Arc` se mueven juntos: no hay dos hilos evaluando el mismo generador.
unsafe impl Send for VanillaWorldgen {}
unsafe impl Sync for VanillaWorldgen {}

/// El router del overworld: clima (por columna) y densidad final (por bloque).
pub struct Router {
    world: Arc<VanillaWorldgen>,
    pub temperature: Arc<Density>,
    pub vegetation: Arc<Density>,
    pub continents: Arc<Density>,
    pub erosion: Arc<Density>,
    pub depth: Arc<Density>,
    pub ridges: Arc<Density>,
    pub chunk_surface_level: Arc<Density>,
    pub final_density: Arc<Density>,
}

impl Router {
    /// Crea el router de un conjunto de ajustes (`overworld`, `nether`, ...).
    pub fn build(world: &Arc<VanillaWorldgen>, settings: &str) -> Result<Router, String> {
        let path = world
            .data_root()
            .join(format!("worldgen/noise_settings/{settings}.json"));
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let router = value
            .get("noise_router")
            .ok_or("noise_settings sin noise_router")?;
        let resolve = |field: &str| -> Result<Arc<Density>, String> {
            let value = router
                .get(field)
                .ok_or_else(|| format!("noise_router sin \"{field}\""))?;
            // Referencia por nombre o definición directa en el ajuste.
            match value {
                serde_json::Value::String(name) => world.resolved(name),
                inline => world.resolve_inline(inline),
            }
        };
        Ok(Router {
            world: world.clone(),
            temperature: resolve("temperature")?,
            vegetation: resolve("vegetation")?,
            continents: resolve("continents")?,
            erosion: resolve("erosion")?,
            depth: resolve("depth")?,
            ridges: resolve("ridges")?,
            chunk_surface_level: resolve("chunk_surface_level")?,
            final_density: resolve("final_density")?,
        })
    }

    /// Valor de un campo del router en un bloque.
    pub fn sample(&self, name: &str, x: i32, y: i32, z: i32) -> f32 {
        let node = match name {
            "temperature" => &self.temperature,
            "vegetation" => &self.vegetation,
            "continents" => &self.continents,
            "erosion" => &self.erosion,
            "depth" => &self.depth,
            "ridges" => &self.ridges,
            "chunk_surface_level" => &self.chunk_surface_level,
            "final_density" => &self.final_density,
            other => panic!("campo de router desconocido: {other}"),
        };
        self.world.eval(node, x, y, z)
    }
}
impl VanillaWorldgen {

    /// Interpolación trilineal de una celda, como `InterpolatedFunction.sampleValue`.
    fn eval_interpolated(
        &self,
        input: &Density,
        cell_xz: i32,
        cell_y: i32,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        let in_cell_x = x.rem_euclid(cell_xz);
        let in_cell_y = y.rem_euclid(cell_y);
        let in_cell_z = z.rem_euclid(cell_xz);
        if in_cell_x == 0 && in_cell_y == 0 && in_cell_z == 0 {
            return self.eval(input, x, y, z);
        }
        let base_x = x - in_cell_x;
        let base_y = y - in_cell_y;
        let base_z = z - in_cell_z;
        let alpha_x = (in_cell_x as f32) / (cell_xz as f32);
        let alpha_y = (in_cell_y as f32) / (cell_y as f32);
        let alpha_z = (in_cell_z as f32) / (cell_xz as f32);
        let corners = self.cell_corners(input, base_x, base_y, base_z, cell_xz, cell_y);
        lerp3([alpha_x, alpha_y, alpha_z], corners)
    }

    /// Las ocho esquinas de una celda de interpolación, calculadas una sola vez.
    /// El relleno del chunk las reutiliza en un bucle cerrado en vez de volver a entrar
    /// en `eval` por cada bloque.
    pub(crate) fn cell_corners(
        &self,
        input: &Density,
        base_x: i32,
        base_y: i32,
        base_z: i32,
        cell_xz: i32,
        cell_y: i32,
    ) -> [f32; 8] {
        let key = (input as *const Density as usize, base_x, base_y, base_z);
        if let Some((hot_key, hot_corners)) = *self.hot_interp.borrow() {
            if hot_key == key {
                return hot_corners;
            }
        }
        if let Some(corners) = self.interpolated.borrow().get(&key).copied() {
            *self.hot_interp.borrow_mut() = Some((key, corners));
            return corners;
        }
        // Se suelta el préstamo antes de calcular: `eval` vuelve a entrar aquí.
        let corners = [
            self.eval(input, base_x, base_y, base_z),
            self.eval(input, base_x + cell_xz, base_y, base_z),
            self.eval(input, base_x, base_y + cell_y, base_z),
            self.eval(input, base_x + cell_xz, base_y + cell_y, base_z),
            self.eval(input, base_x, base_y, base_z + cell_xz),
            self.eval(input, base_x + cell_xz, base_y, base_z + cell_xz),
            self.eval(input, base_x, base_y + cell_y, base_z + cell_xz),
            self.eval(input, base_x + cell_xz, base_y + cell_y, base_z + cell_xz),
        ];
        self.interpolated.borrow_mut().insert(key, corners);
        *self.hot_interp.borrow_mut() = Some((key, corners));
        corners
    }

    /// Valor de un spline en la posición del bloque: la coordenada es otra función.
    fn eval_spline(&self, spline: &Spline, x: i32, y: i32, z: i32) -> f32 {
        match spline {
            Spline::Constant(value) => *value,
            Spline::Multipoint { coordinate, points } => {
                // Casi todos los splines del overworld tienen menos de 16 puntos. Reservar
                // el array evita un `Vec` nuevo en cada muestra de las esquinas.
                let mut stack = [0f32; 16];
                let locations: Vec<f32>;
                let locations: &[f32] = if points.len() <= stack.len() {
                    for (index, point) in points.iter().enumerate() {
                        stack[index] = point.location;
                    }
                    &stack[..points.len()]
                } else {
                    locations = points.iter().map(|point| point.location).collect();
                    &locations
                };
                let input = self.eval(coordinate, x, y, z);
                // El inicio del intervalo es la última localización menor o igual que
                // el valor: primera localización mayor, menos uno.
                let count_above = locations
                    .iter()
                    .filter(|location| input < **location)
                    .count();
                let lower = locations.len() - count_above;
                let last = points.len() - 1;
                if lower == 0 {
                    let first = self.eval_spline(&points[0].value, x, y, z);
                    linear_extend(input, first, points[0].derivative, locations[0])
                } else if lower > last {
                    let value = self.eval_spline(&points[last].value, x, y, z);
                    linear_extend(input, value, points[last].derivative, locations[last])
                } else {
                    let start = lower - 1;
                    let x1 = locations[start];
                    let x2 = locations[start + 1];
                    let t = (input - x1) / (x2 - x1);
                    let y1 = self.eval_spline(&points[start].value, x, y, z);
                    let y2 = self.eval_spline(&points[start + 1].value, x, y, z);
                    let d1 = points[start].derivative;
                    let d2 = points[start + 1].derivative;
                    let a = d1 * (x2 - x1) - (y2 - y1);
                    let b = -d2 * (x2 - x1) + (y2 - y1);
                    super::vanilla_noise::lerp(t, y1, y2)
                        + t * (1.0 - t) * super::vanilla_noise::lerp(t, a, b)
                }
            }
        }
    }
}
include!("vanilla_worldgen/load_to_load_density_functions.rs");
include!("vanilla_worldgen/resolve_node_to_write_u8.rs");
include!("vanilla_worldgen/data_root_to_every_noise_setting_router.rs");
