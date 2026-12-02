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
    /// Carga los registros de `worldgen` del data pack y fija la semilla del mundo.
    pub fn load(data_root: &Path, seed: i64) -> Result<Self, String> {
        let parsed = load_density_functions(&data_root.join("worldgen/density_function"))?;
        let mut functions: HashMap<String, Arc<Density>> = HashMap::new();
        for (name, node) in &parsed {
            let resolved = resolve_node(node, &parsed, &mut Vec::new())?;
            functions.insert(name.clone(), resolved);
        }
        let noise_params = load_noise_parameters(&data_root.join("worldgen/noise"))?;
        let state = XoroshiroRandomSource::new(seed).fork_positional();
        Ok(Self {
            shared: Arc::new(SharedWorldgen {
                functions,
                parsed,
                noise_params,
                data_root: data_root.to_path_buf(),
            }),
            state,
            noises: RefCell::new(Vec::new()),
            blended: RefCell::new(Vec::new()),
            cache: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            interpolated: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            hot_cache: RefCell::new(None),
            hot_interp: RefCell::new(None),
        })
    }

    /// Otro generador con los mismos árboles y la misma semilla, y las cachés vacías.
    /// Crear ocho desde cero releía el data pack entero en cada entrada.
    pub fn blank_copy(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            state: self.state,
            noises: RefCell::new(Vec::new()),
            blended: RefCell::new(Vec::new()),
            cache: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            interpolated: RefCell::new(FxMap::with_capacity_and_hasher(4096, FxBuild)),
            hot_cache: RefCell::new(None),
            hot_interp: RefCell::new(None),
        }
    }

    fn data_root(&self) -> &Path {
        &self.shared.data_root
    }

    /// Resuelve un árbol definido dentro de un ajuste (no del registro de funciones).
    pub fn resolve_inline(&self, value: &serde_json::Value) -> Result<Arc<Density>, String> {
        let node = parse(value)?;
        resolve_node(&node, &self.shared.parsed, &mut Vec::new())
    }

    /// El árbol resuelto de una función del registro, o error si no existe.
    pub fn resolved(&self, name: &str) -> Result<Arc<Density>, String> {
        self.shared
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no existe la función de densidad: {name}"))
    }

    /// Ruido normalizado de un nombre, creado una sola vez y compartido.
    pub fn noise(&self, name: &str) -> Arc<NormalNoise> {
        self.noise_for(name)
    }

    /// La fuente posicional del mundo, para derivar fuentes nuevas (bandas, vetas).
    pub fn positional_state(&self) -> XoroshiroPositionalFactory {
        self.state
    }

    /// Vacía la memoización por coordenada. Los ruidos ya creados se conservan.
    /// Se llama entre chunks: sin esto el mapa de celdas crece con el mundo y cada
    /// bloque siguiente busca en un mapa cada vez más grande.
    pub fn clear_caches(&self) {
        self.cache.borrow_mut().clear();
        self.interpolated.borrow_mut().clear();
        *self.hot_cache.borrow_mut() = None;
        *self.hot_interp.borrow_mut() = None;
    }

    fn noise_for(&self, name: &str) -> Arc<NormalNoise> {
        if let Some((_, noise)) = self
            .noises
            .borrow()
            .iter()
            .find(|(stored, _)| stored == name)
        {
            return Arc::clone(noise);
        }
        let parameters = self
            .shared
            .noise_params
            .get(name)
            .cloned()
            .unwrap_or_else(|| NoiseParameters::new(0, 1));
        let mut source = self.state.from_hash_of(name);
        let noise = Arc::new(NormalNoise::new(&parameters, &mut source));
        self.noises
            .borrow_mut()
            .push((name.to_owned(), Arc::clone(&noise)));
        noise
    }

    /// El terreno antiguo (`old_blended_noise`) para unos parámetros, creado una sola vez.
    fn blended_for(
        &self,
        id: usize,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> BlendedFbm {
        if let Some((_, existing)) = self
            .blended
            .borrow()
            .iter()
            .find(|(stored, _)| *stored == id)
        {
            return existing.clone();
        }
        let mut source = self.state.from_hash_of(TERRAIN_SEED_NAME);
        let fbm = BlendedFbm::new(
            xz_scale,
            y_scale,
            xz_factor,
            y_factor,
            smear_scale_multiplier,
            &mut source,
        );
        self.blended.borrow_mut().push((id, fbm.clone()));
        fbm
    }

    /// Un terreno antiguo nuevo para unos parámetros, sin pasar por la caché. Es el
    /// mismo que crea `blended_for`: la fuente sale siempre de `minecraft:terrain`.
    pub(crate) fn build_blended(
        &self,
        xz_scale: f64,
        y_scale: f64,
        xz_factor: f64,
        y_factor: f64,
        smear_scale_multiplier: f64,
    ) -> BlendedFbm {
        let mut source = self.state.from_hash_of(TERRAIN_SEED_NAME);
        BlendedFbm::new(
            xz_scale,
            y_scale,
            xz_factor,
            y_factor,
            smear_scale_multiplier,
            &mut source,
        )
    }

    /// Evalúa la función en un bloque, en `f32`, con el orden de operaciones de Java.
    pub fn eval(&self, node: &Density, x: i32, y: i32, z: i32) -> f32 {
        if let Density::Cache(inner) = node {
            let key = (node as *const Density as usize, x, y, z);
            if let Some((hot_key, hot_value)) = *self.hot_cache.borrow() {
                if hot_key == key {
                    return hot_value;
                }
            }
            if let Some(value) = self.cache.borrow().get(&key).copied() {
                *self.hot_cache.borrow_mut() = Some((key, value));
                return value;
            }
            let value = self.eval(inner, x, y, z);
            self.cache.borrow_mut().insert(key, value);
            *self.hot_cache.borrow_mut() = Some((key, value));
            return value;
        }
        match node {
            Density::Constant(value) => *value,
            Density::Reference(name) => match self.shared.functions.get(name) {
                Some(resolved) => self.eval(resolved, x, y, z),
                None => panic!("referencia sin resolver: {name}"),
            },
            Density::Unary { op, input } => {
                let value = self.eval(input, x, y, z);
                match op {
                    UnaryOp::Abs => value.abs(),
                    UnaryOp::Square => value * value,
                    UnaryOp::Cube => value * value * value,
                    UnaryOp::Sqrt => (value as f64).sqrt() as f32,
                    UnaryOp::HalfNegative => leaky_relu(value, 0.5),
                    UnaryOp::QuarterNegative => leaky_relu(value, 0.25),
                    UnaryOp::Reciprocal => 1.0 / value,
                    UnaryOp::Negate => -value,
                    UnaryOp::Squeeze => {
                        let clamped = value.clamp(-1.0, 1.0);
                        clamped / 2.0 - clamped * clamped * clamped / 24.0
                    }
                    UnaryOp::Log => (value as f64).ln() as f32,
                    UnaryOp::Sign => value.signum(),
                }
            }
            Density::Round {
                op,
                input,
                multiple,
            } => {
                let value = self.eval(input, x, y, z);
                let multiple = self.eval(multiple, x, y, z);
                if multiple == 0.0 {
                    value
                } else {
                    let quotient = value / multiple;
                    let rounded = match op {
                        RoundOp::Floor => quotient.floor(),
                        RoundOp::Round => (quotient + 0.5).floor(),
                        RoundOp::Ceil => quotient.ceil(),
                        RoundOp::Truncate => {
                            if quotient > 0.0 {
                                quotient.floor()
                            } else {
                                quotient.ceil()
                            }
                        }
                    };
                    rounded * multiple
                }
            }
            Density::Binary { op, left, right } => {
                let left = self.eval(left, x, y, z);
                let right = self.eval(right, x, y, z);
                match op {
                    BinaryOp::Add => left + right,
                    BinaryOp::Sub => left - right,
                    BinaryOp::Mul => left * right,
                    BinaryOp::Div => left / right,
                    BinaryOp::Min => left.min(right),
                    BinaryOp::Max => left.max(right),
                }
            }
            Density::Clamp { input, min, max } => self.eval(input, x, y, z).clamp(*min, *max),
            Density::Noise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                let noise = self.noise_for(noise);
                let shift_x = f64::from(self.eval(shift_x, x, y, z));
                let shift_z = f64::from(self.eval(shift_z, x, y, z));
                noise.get(
                    f64::from(x) * xz_scale + shift_x,
                    f64::from(y) * y_scale,
                    f64::from(z) * xz_scale + shift_z,
                )
            }
            Density::ShiftA(noise) => {
                let noise = self.noise_for(noise);
                noise.get(f64::from(x) * 0.25, 0.0, f64::from(z) * 0.25) * 4.0
            }
            Density::ShiftB(noise) => {
                let noise = self.noise_for(noise);
                noise.get(f64::from(z) * 0.25, f64::from(x) * 0.25, 0.0) * 4.0
            }
            Density::Gradient {
                axis,
                from_coordinate,
                to_coordinate,
                from_value,
                to_value,
            } => {
                let coordinate = match axis {
                    Axis::X => x,
                    Axis::Y => y,
                    Axis::Z => z,
                };
                let min = (*from_coordinate).min(*to_coordinate);
                let max = (*from_coordinate).max(*to_coordinate);
                let relative = coordinate.clamp(min, max) - from_coordinate;
                let factor = (to_value - from_value) / (to_coordinate - from_coordinate) as f32;
                from_value + relative as f32 * factor
            }
            Density::Lerp {
                alpha,
                first,
                second,
            } => {
                let alpha = self.eval(alpha, x, y, z);
                // Como el lerp compilado de vanilla: alfa 0 o 1 devuelven la rama directa.
                if alpha == 0.0 {
                    self.eval(first, x, y, z)
                } else if alpha == 1.0 {
                    self.eval(second, x, y, z)
                } else {
                    let first = self.eval(first, x, y, z);
                    let second = self.eval(second, x, y, z);
                    first + alpha * (second - first)
                }
            }
            Density::RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => {
                let value = self.eval(input, x, y, z);
                if value >= *min_inclusive && value < *max_exclusive {
                    self.eval(when_in_range, x, y, z)
                } else {
                    self.eval(when_out_of_range, x, y, z)
                }
            }
            Density::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let value = self.eval(input, x, y, z);
                let mut index = functions.len() - 1;
                for (position, threshold) in thresholds.iter().enumerate() {
                    if value < *threshold {
                        index = position;
                        break;
                    }
                }
                self.eval(&functions[index], x, y, z)
            }
            Density::Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
            } => self.eval_interpolated(input, *cell_size_xz, *cell_size_y, x, y, z),
            Density::Slice {
                axis,
                coordinate,
                input,
            } => match axis {
                Axis::X => self.eval(input, *coordinate, y, z),
                Axis::Y => self.eval(input, x, *coordinate, z),
                Axis::Z => self.eval(input, x, y, *coordinate),
            },
            Density::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                let upper = self.eval(upper_bound, x, 0, z);
                let top_y =
                    (f64::from(upper) / f64::from(*cell_height)).floor() as i32 * cell_height;
                if top_y <= *lower_bound {
                    return *lower_bound as f32;
                }
                let mut probe_y = top_y;
                while probe_y >= *lower_bound {
                    if self.eval(density, x, probe_y, z) > 0.0 {
                        return probe_y as f32;
                    }
                    probe_y -= cell_height;
                }
                *lower_bound as f32
            }
            Density::Spline(spline) => self.eval_spline(spline, x, y, z),
            Density::OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            } => {
                let id = node as *const Density as usize;
                let fbm = self.blended_for(
                    id,
                    *xz_scale,
                    *y_scale,
                    *xz_factor,
                    *y_factor,
                    *smear_scale_multiplier,
                );
                fbm.sample(x, y, z)
            }
            Density::Simple(simple) => match simple {
                Simple::Beardifier => 0.0,
                // El blender vacío: alfa 1 (se toma la rama segunda del lerp) y offset 0.
                Simple::BlendAlpha => 1.0,
                Simple::BlendOffset => 0.0,
            },
            Density::BlendDensity(input) => self.eval(input, x, y, z),
            Density::Cache(_) => unreachable!("la caché se evalúa antes del match"),
            // Las del End (`end_outer_islands`, `distance_to_point`) viven aparte.
            Density::Other(kind) => super::dimensions::end_islands::eval_other(kind, x, y, z),
        }
    }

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

/// Extrapolación lineal fuera del rango de un spline (`CubicSpline.linearExtend`).
fn linear_extend(input: f32, value: f32, derivative: f32, location: f32) -> f32 {
    if derivative == 0.0 {
        value
    } else {
        value + derivative * (input - location)
    }
}

fn json_files(dir: &Path, prefix: &str, out: &mut HashMap<String, PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = if prefix.is_empty() {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("")
                .to_owned()
        } else {
            format!(
                "{prefix}/{}",
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("")
            )
        };
        if path.is_dir() {
            json_files(&path, &name, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            out.insert(name, path);
        }
    }
}

/// Carga las funciones de densidad del data pack, sin resolver referencias.
fn load_density_functions(dir: &Path) -> Result<HashMap<String, Density>, String> {
    let mut files = HashMap::new();
    json_files(dir, "", &mut files);
    let mut parsed: HashMap<String, Density> = HashMap::new();
    for (name, path) in &files {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        parsed.insert(format!("minecraft:{name}"), parse(&value)?);
    }
    Ok(parsed)
}

/// Sustituye las referencias por el árbol apuntado, detectando ciclos.
fn resolve_node(
    node: &Density,
    parsed: &HashMap<String, Density>,
    stack: &mut Vec<String>,
) -> Result<Arc<Density>, String> {
    let mut boxed = |input: &Density| -> Result<Box<Density>, String> {
        resolve_node(input, parsed, stack).map(|tree| Box::new((*tree).clone()))
    };
    let tree = match node {
        Density::Reference(name) => {
            if stack.iter().any(|seen| seen == name) {
                return Err(format!("ciclo de referencias en {name}"));
            }
            stack.push(name.clone());
            let target = parsed
                .get(name)
                .ok_or_else(|| format!("referencia sin archivo: {name}"))?;
            let tree = resolve_node(target, parsed, stack)?;
            stack.pop();
            return Ok(tree);
        }
        Density::Unary { op, input } => Arc::new(Density::Unary {
            op: *op,
            input: boxed(input)?,
        }),
        Density::Round {
            op,
            input,
            multiple,
        } => Arc::new(Density::Round {
            op: *op,
            input: boxed(input)?,
            multiple: boxed(multiple)?,
        }),
        Density::Binary { op, left, right } => Arc::new(Density::Binary {
            op: *op,
            left: boxed(left)?,
            right: boxed(right)?,
        }),
        Density::Clamp { input, min, max } => Arc::new(Density::Clamp {
            input: boxed(input)?,
            min: *min,
            max: *max,
        }),
        Density::Noise {
            noise,
            xz_scale,
            y_scale,
            shift_x,
            shift_z,
        } => Arc::new(Density::Noise {
            noise: noise.clone(),
            xz_scale: *xz_scale,
            y_scale: *y_scale,
            shift_x: boxed(shift_x)?,
            shift_z: boxed(shift_z)?,
        }),
        Density::Lerp {
            alpha,
            first,
            second,
        } => Arc::new(Density::Lerp {
            alpha: boxed(alpha)?,
            first: boxed(first)?,
            second: boxed(second)?,
        }),
        Density::RangeChoice {
            input,
            min_inclusive,
            max_exclusive,
            when_in_range,
            when_out_of_range,
        } => Arc::new(Density::RangeChoice {
            input: boxed(input)?,
            min_inclusive: *min_inclusive,
            max_exclusive: *max_exclusive,
            when_in_range: boxed(when_in_range)?,
            when_out_of_range: boxed(when_out_of_range)?,
        }),
        Density::IntervalSelect {
            input,
            thresholds,
            functions,
        } => Arc::new(Density::IntervalSelect {
            input: boxed(input)?,
            thresholds: thresholds.clone(),
            functions: functions
                .iter()
                .map(&mut boxed)
                .collect::<Result<Vec<Box<Density>>, String>>()?
                .into_iter()
                .map(|boxed_tree| *boxed_tree)
                .collect(),
        }),
        Density::Cache(input) => Arc::new(Density::Cache(boxed(input)?)),
        Density::BlendDensity(input) => Arc::new(Density::BlendDensity(boxed(input)?)),
        Density::Interpolated {
            input,
            cell_size_xz,
            cell_size_y,
        } => Arc::new(Density::Interpolated {
            input: boxed(input)?,
            cell_size_xz: *cell_size_xz,
            cell_size_y: *cell_size_y,
        }),
        Density::Slice {
            axis,
            coordinate,
            input,
        } => Arc::new(Density::Slice {
            axis: *axis,
            coordinate: *coordinate,
            input: boxed(input)?,
        }),
        Density::FindTopSurface {
            density,
            upper_bound,
            lower_bound,
            cell_height,
        } => Arc::new(Density::FindTopSurface {
            density: boxed(density)?,
            upper_bound: boxed(upper_bound)?,
            lower_bound: *lower_bound,
            cell_height: *cell_height,
        }),
        Density::Spline(spline) => {
            Arc::new(Density::Spline(resolve_spline(spline, parsed, stack)?))
        }
        leaf @ (Density::Constant(_)
        | Density::ShiftA(_)
        | Density::ShiftB(_)
        | Density::Gradient { .. }
        | Density::OldBlendedNoise { .. }
        | Density::Simple(_)
        | Density::Other(_)) => Arc::new(leaf.clone()),
    };
    Ok(tree)
}

fn resolve_spline(
    spline: &Spline,
    parsed: &HashMap<String, Density>,
    stack: &mut Vec<String>,
) -> Result<Spline, String> {
    match spline {
        Spline::Constant(value) => Ok(Spline::Constant(*value)),
        Spline::Multipoint { coordinate, points } => Ok(Spline::Multipoint {
            coordinate: resolve_node(coordinate, parsed, stack)
                .map(|tree| Box::new((*tree).clone()))?,
            points: points
                .iter()
                .map(|point| -> Result<SplinePoint, String> {
                    Ok(SplinePoint {
                        location: point.location,
                        value: resolve_spline(&point.value, parsed, stack)?,
                        derivative: point.derivative,
                    })
                })
                .collect::<Result<Vec<SplinePoint>, String>>()?,
        }),
    }
}

/// Carga los parámetros de los ruidos nombrados (`worldgen/noise/*.json`).
fn load_noise_parameters(dir: &Path) -> Result<HashMap<String, NoiseParameters>, String> {
    let mut files = HashMap::new();
    json_files(dir, "", &mut files);
    let mut parameters = HashMap::new();
    for (name, path) in &files {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let mut noise = NoiseParameters::new(
            value
                .get("base_octave")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| format!("{} sin base_octave", path.display()))? as i32,
            value
                .get("octave_count")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(1) as i32,
        );
        if let Some(amplitude) = value
            .get("base_amplitude")
            .and_then(serde_json::Value::as_f64)
        {
            noise.base_amplitude = amplitude;
        }
        match value.get("normalize") {
            Some(serde_json::Value::Bool(true)) | None => noise.normalize = Normalization::Enabled,
            Some(serde_json::Value::Bool(false)) => noise.normalize = Normalization::Disabled,
            Some(serde_json::Value::String(word)) if word == "legacy" => {
                noise.normalize = Normalization::Legacy
            }
            Some(other) => return Err(format!("normalize no válido: {other}")),
        }
        if let Some(modifiers) = value
            .get("amplitude_modifiers")
            .and_then(serde_json::Value::as_array)
        {
            noise.amplitude_modifiers = modifiers
                .iter()
                .map(|entry| entry.as_f64().unwrap_or(1.0))
                .collect();
        }
        parameters.insert(format!("minecraft:{name}"), noise);
    }
    Ok(parameters)
}

/// Hasher rápido para claves de enteros. El de la librería estándar es SipHash, pensado
/// contra ataques, y aquí la clave es un puntero y tres coordenadas.
#[derive(Clone, Copy, Default)]
struct FxBuild;

impl BuildHasher for FxBuild {
    type Hasher = FxHasher;

    fn build_hasher(&self) -> FxHasher {
        FxHasher(0)
    }
}

struct FxHasher(u64);

impl Hasher for FxHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let mut offset = 0;
        while offset + 8 <= bytes.len() {
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[offset..offset + 8]);
            self.write_u64(u64::from_le_bytes(chunk));
            offset += 8;
        }
        for &byte in &bytes[offset..] {
            self.write_u8(byte);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = self
            .0
            .wrapping_add(value)
            .rotate_left(5)
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_u8(&mut self, value: u8) {
        self.write_u64(u64::from(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La carpeta de datos del juego, o `None` si no hay ninguna configurada.
    fn data_root() -> Option<PathBuf> {
        crate::adapters::data_pack::game_data_dir()
    }

    const POINTS: [(i32, i32, i32); 9] = [
        (0, 64, 0),
        (63, 70, -127),
        (1000, -30, 2000),
        (-9999, 300, 999),
        (555, 10, -55),
        (1, 200, 1),
        (0, 120, 0),
        (255, -64, 255),
        (5, 5, 5),
    ];

    // Bits de `float` sacados del servidor vanilla 26.3 (Java 25), semilla 12345,
    // en los puntos POINTS. Cada fila es una función del router o del registro.
    const EXPECTED: [(&str, [u32; 9]); 17] = [
        (
            "final_density",
            [
                (-1_103_088_576_i32) as u32,
                1_031_637_379,
                1_040_576_708,
                (-1_127_431_712_i32) as u32,
                (-1_130_712_923_i32) as u32,
                (-1_091_917_141_i32) as u32,
                (-1_091_917_141_i32) as u32,
                1_025_083_178,
                (-1_144_501_225_i32) as u32,
            ],
        ),
        (
            "temperature",
            [
                (-1_129_261_056_i32) as u32,
                (-1_121_445_238_i32) as u32,
                (-1_086_643_853_i32) as u32,
                (-1_094_316_584_i32) as u32,
                (-1_095_955_079_i32) as u32,
                (-1_128_845_162_i32) as u32,
                (-1_129_261_056_i32) as u32,
                (-1_105_655_168_i32) as u32,
                (-1_127_757_252_i32) as u32,
            ],
        ),
        (
            "vegetation",
            [
                1_059_852_602,
                1_060_492_770,
                (-1_110_756_727_i32) as u32,
                (-1_128_159_724_i32) as u32,
                1_058_289_586,
                1_059_887_613,
                1_059_852_602,
                1_057_897_222,
                1_059_976_026,
            ],
        ),
        (
            "continents",
            [
                (-1_093_903_887_i32) as u32,
                (-1_111_137_367_i32) as u32,
                1_034_939_654,
                (-1_098_753_646_i32) as u32,
                1_057_684_834,
                (-1_093_935_467_i32) as u32,
                (-1_093_903_887_i32) as u32,
                (-1_111_951_637_i32) as u32,
                (-1_093_789_337_i32) as u32,
            ],
        ),
        (
            "erosion",
            [
                (-1_086_670_314_i32) as u32,
                (-1_087_991_224_i32) as u32,
                1_061_348_023,
                1_056_982_756,
                (-1_089_317_154_i32) as u32,
                (-1_086_659_193_i32) as u32,
                (-1_086_670_314_i32) as u32,
                (-1_089_232_911_i32) as u32,
                (-1_086_590_523_i32) as u32,
            ],
        ),
        (
            "depth",
            [
                (-1_107_464_024_i32) as u32,
                1_049_323_463,
                1_060_552_615,
                (-1_074_014_454_i32) as u32,
                1_060_752_824,
                (-1_080_568_054_i32) as u32,
                (-1_089_491_435_i32) as u32,
                1_066_763_396,
                1_051_501_526,
            ],
        ),
        (
            "ridges",
            [
                1_042_329_255,
                1_053_913_126,
                1_052_948_499,
                1_009_936_864,
                1_046_170_424,
                1_042_873_508,
                1_042_329_255,
                (-1_095_844_623_i32) as u32,
                1_043_322_798,
            ],
        ),
        (
            "chunk_surface_level",
            [
                1_107_296_256,
                1_119_879_168,
                1_111_490_560,
                1_107_296_256,
                1_118_842_880,
                1_107_296_256,
                1_107_296_256,
                1_116_860_416,
                1_107_296_256,
            ],
        ),
        (
            "minecraft:overworld/sloped_cheese",
            [
                (-1_088_946_956_i32) as u32,
                1_086_590_125,
                1_095_759_920,
                (-1_057_311_357_i32) as u32,
                1_095_065_160,
                (-1_063_986_356_i32) as u32,
                (-1_073_213_726_i32) as u32,
                1_106_303_475,
                1_084_769_172,
            ],
        ),
        (
            "minecraft:overworld/factor",
            [
                1_081_920_717,
                1_085_211_379,
                1_083_577_467,
                1_081_920_717,
                1_082_748_466,
                1_081_920_717,
                1_081_920_717,
                1_086_953_882,
                1_081_920_717,
            ],
        ),
        ("minecraft:overworld/jaggedness", [0; 9]),
        (
            "minecraft:overworld/offset",
            [
                (-1_088_442_859_i32) as u32,
                (-1_103_548_302_i32) as u32,
                (-1_090_174_887_i32) as u32,
                (-1_088_442_859_i32) as u32,
                (-1_102_526_178_i32) as u32,
                (-1_088_442_859_i32) as u32,
                (-1_088_442_859_i32) as u32,
                (-1_096_159_762_i32) as u32,
                (-1_088_442_859_i32) as u32,
            ],
        ),
        (
            "minecraft:overworld/preliminary_surface_level",
            [
                1_107_296_256,
                1_119_879_168,
                1_111_490_560,
                1_107_296_256,
                1_118_830_592,
                1_107_296_256,
                1_107_296_256,
                1_116_733_440,
                1_107_296_256,
            ],
        ),
        (
            "minecraft:overworld/ridges_folded",
            [
                (-1_090_028_286_i32) as u32,
                1_047_044_322,
                1_041_256_560,
                (-1_082_678_516_i32) as u32,
                (-1_095_299_283_i32) as u32,
                (-1_090_436_474_i32) as u32,
                (-1_090_028_286_i32) as u32,
                1_019_440_416,
                (-1_091_027_844_i32) as u32,
            ],
        ),
        (
            "minecraft:overworld/caves/entrances",
            [
                1_043_984_786,
                1_044_724_128,
                1_057_843_052,
                1_032_517_398,
                1_047_653_939,
                1_044_697_451,
                1_050_617_290,
                1_050_900_977,
                (-1_128_857_330_i32) as u32,
            ],
        ),
        (
            "minecraft:overworld/caves/noodle",
            [
                1_040_540_147,
                1_049_076_841,
                1_054_252_634,
                1_049_244_141,
                1_115_684_864,
                1_115_684_864,
                1_049_818_200,
                1_115_684_864,
                1_057_425_826,
            ],
        ),
        (
            "minecraft:overworld/caves/spaghetti_roughness_function",
            [
                1_013_434_840,
                (-1_161_230_070_i32) as u32,
                1_016_424_291,
                (-1_131_790_123_i32) as u32,
                1_023_638_453,
                998_360_219,
                (-1_144_603_178_i32) as u32,
                (-1_150_523_563_i32) as u32,
                1_001_693_304,
            ],
        ),
    ];

    #[test]
    fn the_overworld_router_matches_vanilla_bit_for_bit() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let world = Arc::new(
            VanillaWorldgen::load(&root, 12_345)
                .expect("no se pudo cargar el generador de vanilla"),
        );
        let router = Router::build(&world, "overworld").expect("router del overworld");
        let mut failures = Vec::new();
        for (name, expected) in EXPECTED {
            for (point, expected_value) in POINTS.iter().zip(expected) {
                let value = match world.shared.functions.get(name) {
                    Some(node) => world.eval(node, point.0, point.1, point.2),
                    None => router.sample(name, point.0, point.1, point.2),
                };
                if value.to_bits() != expected_value {
                    failures.push(format!(
                        "{name} en {point:?}: {} (bits {:#010x}) contra {:#010x}",
                        value,
                        value.to_bits(),
                        expected_value
                    ));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} desajustes:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[test]
    fn every_noise_setting_router_resolves() {
        let Some(root) = data_root() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let world = Arc::new(
            VanillaWorldgen::load(&root, 7).expect("no se pudo cargar el generador de vanilla"),
        );
        // Los ajustes con el mismo formato de clima que el overworld.
        for settings in ["overworld", "caves", "large_biomes", "amplified"] {
            Router::build(&world, settings).unwrap_or_else(|error| panic!("{settings}: {error}"));
        }
    }
}
