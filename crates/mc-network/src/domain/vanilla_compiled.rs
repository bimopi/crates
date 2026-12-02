//! Árbol de densidad "compilado": la misma función que evalúa `VanillaWorldgen::eval`,
//! pero aplanada en una lista de nodos sin duplicados, con los ruidos ya creados y una
//! memoria por nodo en arrays en vez de mapas.
//!
//! Por qué es más rápido que recorrer el árbol de `Density`:
//!
//! - **Sin duplicados**: al resolver las referencias, cada uso de `continents`, `erosion`,
//!   `offset`… es una copia del subárbol. Aquí los subárboles iguales son un solo nodo
//!   (hash-consing), así que en un punto cada uno se calcula una vez.
//! - **Caché plana por columna** (`flat_cache`/`cache_2d` de vanilla): un nodo que no
//!   depende de `y` (los splines del relieve, el clima…) se guarda por columna y sirve
//!   para todas las alturas de esa columna. Antes se recalculaba en cada punto.
//! - **Sin búsquedas por nombre**: los ruidos y el terreno antiguo están indexados; antes
//!   cada muestra comparaba cadenas y clonaba el terreno antiguo (40 tablas de Perlin).
//! - **Esquinas de celda en una rejilla**: los nodos `interpolated` guardan las esquinas
//!   del chunk en curso en un array fijo, como `NoiseChunk`.
//!
//! El resultado es el mismo bit a bit: cada nodo hace las mismas operaciones `f32` en el
//! mismo orden; solo cambia cuántas veces se repiten. La parte inmutable
//! (`DensityProgram`) se comparte con `Arc` entre hilos; la memoria (`DensityScratch`) es
//! de cada hilo.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use super::dimensions::end_islands::EndIslands;
use super::vanilla_density::{Axis, BinaryOp, Density, RoundOp, Simple, Spline, UnaryOp};
use super::vanilla_noise::{lerp, lerp3, NormalNoise};
use super::vanilla_worldgen::{BlendedFbm, VanillaWorldgen};

/// Índice de un nodo dentro del programa.
pub type NodeId = u32;

/// Spline ya compilado: la coordenada es un nodo del programa.
#[derive(Debug, Clone)]
enum CSpline {
    Constant(f32),
    Multipoint {
        coordinate: NodeId,
        locations: Box<[f32]>,
        values: Box<[CSpline]>,
        derivatives: Box<[f32]>,
    },
}

/// Un nodo del programa. Mismas variantes que `Density`, con hijos por índice.
#[derive(Debug, Clone)]
enum Op {
    Constant(f32),
    Unary(UnaryOp, NodeId),
    Round {
        op: RoundOp,
        input: NodeId,
        multiple: NodeId,
    },
    Binary(BinaryOp, NodeId, NodeId),
    Clamp(NodeId, f32, f32),
    Noise {
        noise: u32,
        xz_scale: f64,
        y_scale: f64,
        shift_x: NodeId,
        shift_z: NodeId,
    },
    ShiftA(u32),
    ShiftB(u32),
    Gradient {
        axis: Axis,
        from_coordinate: i32,
        to_coordinate: i32,
        from_value: f32,
        to_value: f32,
    },
    Lerp(NodeId, NodeId, NodeId),
    RangeChoice {
        input: NodeId,
        min_inclusive: f32,
        max_exclusive: f32,
        when_in_range: NodeId,
        when_out_of_range: NodeId,
    },
    IntervalSelect {
        input: NodeId,
        thresholds: Box<[f32]>,
        functions: Box<[NodeId]>,
    },
    Interpolated {
        input: NodeId,
        cell_size_xz: i32,
        cell_size_y: i32,
        /// Rejilla de esquinas de este nodo en `DensityScratch`.
        slot: u32,
    },
    Slice {
        axis: Axis,
        coordinate: i32,
        input: NodeId,
    },
    FindTopSurface {
        density: NodeId,
        upper_bound: NodeId,
        lower_bound: i32,
        cell_height: i32,
    },
    Spline(Box<CSpline>),
    OldBlendedNoise(u32),
    /// `end_outer_islands`. No depende de `y`. El ruido vive en el programa.
    EndIslands,
    /// `distance_to_point` del End: distancia euclídea al origen, en `f32`.
    DistanceToPoint,
}

/// Rejilla de esquinas de un nodo `interpolated` dentro de un chunk de 16×16.
#[derive(Debug, Clone, Copy)]
struct SlotShape {
    cell_xz: i32,
    cell_y: i32,
    /// Esquinas por eje: `16 / cell_xz + 1` y `altura / cell_y + 1`. Cero si el tamaño
    /// de celda no encaja con el chunk (entonces no hay rejilla y se calcula siempre).
    count_xz: i32,
    count_y: i32,
    /// `log2` de los tamaños de celda si los dos son potencias de dos (siempre en el
    /// overworld: 4 y 8). Así la celda de un bloque sale con desplazamientos y máscaras
    /// en vez de divisiones enteras, que eran lo más caro de cada interpolación.
    shifts: Option<(u32, u32)>,
}

/// La parte inmutable: los nodos, sus ruidos y qué depende de `y`.
pub struct DensityProgram {
    ops: Vec<Op>,
    /// ¿El valor del nodo cambia con `y`? Si no, se memoriza por columna.
    uses_y: Vec<bool>,
    /// ¿Merece memoria? Las constantes y los gradientes son más baratos que mirarla.
    memo: Vec<bool>,
    noises: Vec<Arc<NormalNoise>>,
    blended: Vec<BlendedFbm>,
    slots: Vec<SlotShape>,
    min_y: i32,
    /// Islas exteriores del End, si el programa las usa.
    end_islands: Option<EndIslands>,
}

/// Construye un `DensityProgram` a partir de árboles de `Density` ya resueltos.
pub struct DensityCompiler<'a> {
    worldgen: &'a VanillaWorldgen,
    ops: Vec<Op>,
    uses_y: Vec<bool>,
    dedup: HashMap<String, NodeId>,
    noise_names: Vec<String>,
    noises: Vec<Arc<NormalNoise>>,
    blended_keys: Vec<String>,
    blended: Vec<BlendedFbm>,
    slots: Vec<SlotShape>,
    min_y: i32,
    height: i32,
    end_islands: Option<EndIslands>,
}

impl<'a> DensityCompiler<'a> {
    /// Un compilador para un mundo con el marco vertical `min_y..min_y + height`.
    pub fn new(worldgen: &'a VanillaWorldgen, min_y: i32, height: i32) -> Self {
        Self {
            worldgen,
            ops: Vec::new(),
            uses_y: Vec::new(),
            dedup: HashMap::new(),
            noise_names: Vec::new(),
            noises: Vec::new(),
            blended_keys: Vec::new(),
            blended: Vec::new(),
            slots: Vec::new(),
            min_y,
            height,
            end_islands: None,
        }
    }

    /// Prepara `end_outer_islands` con la semilla del mundo. Sin esto, un árbol del
    /// End no se puede compilar. El Nether no la necesita.
    pub fn enable_end_islands(&mut self, seed: i64) {
        self.end_islands = Some(EndIslands::new(seed));
    }

    /// Añade un árbol y devuelve su nodo raíz. Dos árboles iguales dan el mismo nodo.
    pub fn add(&mut self, density: &Density) -> Result<NodeId, String> {
        self.node(density)
    }

    /// Termina el programa.
    pub fn finish(self) -> DensityProgram {
        let memo = self
            .ops
            .iter()
            .map(|op| !matches!(op, Op::Constant(_) | Op::Gradient { .. }))
            .collect();
        DensityProgram {
            ops: self.ops,
            uses_y: self.uses_y,
            memo,
            noises: self.noises,
            blended: self.blended,
            slots: self.slots,
            min_y: self.min_y,
            end_islands: self.end_islands,
        }
    }

    fn noise_index(&mut self, name: &str) -> u32 {
        if let Some(index) = self.noise_names.iter().position(|stored| stored == name) {
            return index as u32;
        }
        self.noise_names.push(name.to_owned());
        self.noises.push(self.worldgen.noise(name));
        (self.noises.len() - 1) as u32
    }

    /// Inserta un nodo, o devuelve el que ya era igual.
    fn intern(&mut self, op: Op, uses_y: bool) -> NodeId {
        let mut key = String::new();
        let _ = write!(key, "{op:?}");
        if let Some(&id) = self.dedup.get(&key) {
            return id;
        }
        let id = self.ops.len() as NodeId;
        self.ops.push(op);
        self.uses_y.push(uses_y);
        self.dedup.insert(key, id);
        id
    }

    fn y(&self, id: NodeId) -> bool {
        self.uses_y[id as usize]
    }

    fn spline(&mut self, spline: &Spline) -> Result<(CSpline, bool), String> {
        Ok(match spline {
            Spline::Constant(value) => (CSpline::Constant(*value), false),
            Spline::Multipoint { coordinate, points } => {
                let coordinate = self.node(coordinate)?;
                let mut uses_y = self.y(coordinate);
                let mut values = Vec::with_capacity(points.len());
                for point in points {
                    let (value, value_y) = self.spline(&point.value)?;
                    uses_y |= value_y;
                    values.push(value);
                }
                (
                    CSpline::Multipoint {
                        coordinate,
                        locations: points.iter().map(|point| point.location).collect(),
                        values: values.into_boxed_slice(),
                        derivatives: points.iter().map(|point| point.derivative).collect(),
                    },
                    uses_y,
                )
            }
        })
    }

    fn node(&mut self, density: &Density) -> Result<NodeId, String> {
        Ok(match density {
            Density::Constant(value) => self.intern(Op::Constant(*value), false),
            Density::Reference(name) => {
                let resolved = self.worldgen.resolved(name)?;
                self.node(&resolved)?
            }
            // La memoria es automática: cada nodo se calcula una vez por punto.
            Density::Cache(input) | Density::BlendDensity(input) => self.node(input)?,
            Density::Unary { op, input } => {
                let input = self.node(input)?;
                let uses_y = self.y(input);
                self.intern(Op::Unary(*op, input), uses_y)
            }
            Density::Round {
                op,
                input,
                multiple,
            } => {
                let input = self.node(input)?;
                let multiple = self.node(multiple)?;
                let uses_y = self.y(input) || self.y(multiple);
                self.intern(
                    Op::Round {
                        op: *op,
                        input,
                        multiple,
                    },
                    uses_y,
                )
            }
            Density::Binary { op, left, right } => {
                let left = self.node(left)?;
                let right = self.node(right)?;
                let uses_y = self.y(left) || self.y(right);
                self.intern(Op::Binary(*op, left, right), uses_y)
            }
            Density::Clamp { input, min, max } => {
                let input = self.node(input)?;
                let uses_y = self.y(input);
                self.intern(Op::Clamp(input, *min, *max), uses_y)
            }
            Density::Noise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                let shift_x = self.node(shift_x)?;
                let shift_z = self.node(shift_z)?;
                let noise = self.noise_index(noise);
                // Con `y_scale` 0 la coordenada `y` del ruido es siempre ±0, que da lo mismo.
                let uses_y = *y_scale != 0.0 || self.y(shift_x) || self.y(shift_z);
                self.intern(
                    Op::Noise {
                        noise,
                        xz_scale: *xz_scale,
                        y_scale: *y_scale,
                        shift_x,
                        shift_z,
                    },
                    uses_y,
                )
            }
            Density::ShiftA(noise) => {
                let noise = self.noise_index(noise);
                self.intern(Op::ShiftA(noise), false)
            }
            Density::ShiftB(noise) => {
                let noise = self.noise_index(noise);
                self.intern(Op::ShiftB(noise), false)
            }
            Density::Gradient {
                axis,
                from_coordinate,
                to_coordinate,
                from_value,
                to_value,
            } => self.intern(
                Op::Gradient {
                    axis: *axis,
                    from_coordinate: *from_coordinate,
                    to_coordinate: *to_coordinate,
                    from_value: *from_value,
                    to_value: *to_value,
                },
                *axis == Axis::Y,
            ),
            Density::Lerp {
                alpha,
                first,
                second,
            } => {
                let alpha = self.node(alpha)?;
                let first = self.node(first)?;
                let second = self.node(second)?;
                let uses_y = self.y(alpha) || self.y(first) || self.y(second);
                self.intern(Op::Lerp(alpha, first, second), uses_y)
            }
            Density::RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => {
                let input = self.node(input)?;
                let when_in_range = self.node(when_in_range)?;
                let when_out_of_range = self.node(when_out_of_range)?;
                let uses_y = self.y(input) || self.y(when_in_range) || self.y(when_out_of_range);
                self.intern(
                    Op::RangeChoice {
                        input,
                        min_inclusive: *min_inclusive,
                        max_exclusive: *max_exclusive,
                        when_in_range,
                        when_out_of_range,
                    },
                    uses_y,
                )
            }
            Density::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let input = self.node(input)?;
                let mut uses_y = self.y(input);
                let mut ids = Vec::with_capacity(functions.len());
                for function in functions {
                    let id = self.node(function)?;
                    uses_y |= self.y(id);
                    ids.push(id);
                }
                self.intern(
                    Op::IntervalSelect {
                        input,
                        thresholds: thresholds.clone().into_boxed_slice(),
                        functions: ids.into_boxed_slice(),
                    },
                    uses_y,
                )
            }
            Density::Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
            } => {
                let input = self.node(input)?;
                let (cell_xz, cell_y) = (*cell_size_xz, *cell_size_y);
                // La rejilla se busca antes de crear el nodo: el mismo `input` y tamaño
                // comparten rejilla (y nodo).
                let probe = Op::Interpolated {
                    input,
                    cell_size_xz: cell_xz,
                    cell_size_y: cell_y,
                    slot: u32::MAX,
                };
                let mut probe_key = String::new();
                let _ = write!(probe_key, "{probe:?}");
                if let Some(&id) = self.dedup.get(&probe_key) {
                    return Ok(id);
                }
                let fits = cell_xz > 0
                    && cell_y > 0
                    && 16 % cell_xz == 0
                    && self.min_y.rem_euclid(cell_y) == 0
                    && self.height % cell_y == 0;
                let slot = self.slots.len() as u32;
                self.slots.push(SlotShape {
                    cell_xz,
                    cell_y,
                    count_xz: if fits { 16 / cell_xz + 1 } else { 0 },
                    count_y: if fits { self.height / cell_y + 1 } else { 0 },
                    shifts: (fits
                        && (cell_xz as u32).is_power_of_two()
                        && (cell_y as u32).is_power_of_two())
                    .then(|| (cell_xz.trailing_zeros(), cell_y.trailing_zeros())),
                });
                let id = self.ops.len() as NodeId;
                self.ops.push(Op::Interpolated {
                    input,
                    cell_size_xz: cell_xz,
                    cell_size_y: cell_y,
                    slot,
                });
                self.uses_y.push(true);
                self.dedup.insert(probe_key, id);
                id
            }
            Density::Slice {
                axis,
                coordinate,
                input,
            } => {
                let input = self.node(input)?;
                let uses_y = *axis != Axis::Y && self.y(input);
                self.intern(
                    Op::Slice {
                        axis: *axis,
                        coordinate: *coordinate,
                        input,
                    },
                    uses_y,
                )
            }
            Density::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => {
                let density = self.node(density)?;
                let upper_bound = self.node(upper_bound)?;
                self.intern(
                    Op::FindTopSurface {
                        density,
                        upper_bound,
                        lower_bound: *lower_bound,
                        cell_height: *cell_height,
                    },
                    false,
                )
            }
            Density::Spline(spline) => {
                let (spline, uses_y) = self.spline(spline)?;
                self.intern(Op::Spline(Box::new(spline)), uses_y)
            }
            Density::OldBlendedNoise {
                xz_scale,
                y_scale,
                xz_factor,
                y_factor,
                smear_scale_multiplier,
            } => {
                let mut key = String::new();
                let _ = write!(key, "{xz_scale:?} {y_scale:?} {xz_factor:?} {y_factor:?} {smear_scale_multiplier:?}");
                let index = match self.blended_keys.iter().position(|stored| *stored == key) {
                    Some(index) => index,
                    None => {
                        self.blended_keys.push(key);
                        self.blended.push(self.worldgen.build_blended(
                            *xz_scale,
                            *y_scale,
                            *xz_factor,
                            *y_factor,
                            *smear_scale_multiplier,
                        ));
                        self.blended.len() - 1
                    }
                };
                self.intern(Op::OldBlendedNoise(index as u32), true)
            }
            Density::Simple(simple) => {
                let value = match simple {
                    Simple::Beardifier => 0.0,
                    // El blender vacío: alfa 1 y offset 0, como en `VanillaWorldgen::eval`.
                    Simple::BlendAlpha => 1.0,
                    Simple::BlendOffset => 0.0,
                };
                self.intern(Op::Constant(value), false)
            }
            Density::Other(kind) => match kind.as_str() {
                "end_outer_islands" => {
                    if self.end_islands.is_none() {
                        return Err("end_outer_islands sin semilla".to_owned());
                    }
                    // No depende de y: una muestra sirve para toda la columna.
                    self.intern(Op::EndIslands, false)
                }
                "distance_to_point" => self.intern(Op::DistanceToPoint, true),
                other => return Err(format!("función de densidad no soportada: {other}")),
            },
        })
    }
}

/// Rejilla de esquinas de un nodo `interpolated` para el chunk en curso.
#[derive(Debug, Clone, Default)]
struct Grid {
    values: Vec<f32>,
    stamps: Vec<u64>,
}

/// La memoria de un hilo: el valor de cada nodo en el punto (o la columna) actual y las
/// esquinas del chunk en curso. Se reutiliza entre chunks sin volver a reservar.
pub struct DensityScratch {
    values: Vec<f32>,
    stamps: Vec<u64>,
    counter: u64,
    x: i32,
    y: i32,
    z: i32,
    point_stamp: u64,
    column_stamp: u64,
    /// Origen del chunk cuyas esquinas se guardan, si hay uno.
    chunk: Option<(i32, i32)>,
    chunk_stamp: u64,
    grids: Vec<Grid>,
}

impl DensityScratch {
    pub fn new(program: &DensityProgram) -> Self {
        let nodes = program.ops.len();
        let grids = program
            .slots
            .iter()
            .map(|shape| {
                let size = (shape.count_xz * shape.count_xz * shape.count_y) as usize;
                Grid {
                    values: vec![0.0; size],
                    stamps: vec![0; size],
                }
            })
            .collect();
        Self {
            values: vec![0.0; nodes],
            stamps: vec![0; nodes],
            counter: 1,
            x: i32::MIN,
            y: i32::MIN,
            z: i32::MIN,
            point_stamp: 1,
            column_stamp: 1,
            chunk: None,
            chunk_stamp: 1,
            grids,
        }
    }

    /// Fija el chunk cuyas esquinas se guardan en las rejillas. Las de antes se olvidan.
    pub fn set_chunk(&mut self, chunk_x: i32, chunk_z: i32) {
        self.chunk = Some((chunk_x * 16, chunk_z * 16));
        self.chunk_stamp += 1;
    }

    fn fresh(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// Se mueve a un punto. Devuelve lo necesario para volver al anterior.
    #[inline]
    fn enter(&mut self, x: i32, y: i32, z: i32) -> (i32, i32, i32, u64, u64) {
        let saved = (self.x, self.y, self.z, self.point_stamp, self.column_stamp);
        if x != self.x || z != self.z {
            self.column_stamp = self.fresh();
            self.point_stamp = self.fresh();
        } else if y != self.y {
            self.point_stamp = self.fresh();
        }
        self.x = x;
        self.y = y;
        self.z = z;
        saved
    }

    /// Vuelve al punto anterior. Sus valores memorizados siguen siendo válidos: un
    /// nodo reescrito en otro punto lleva otra marca.
    #[inline]
    fn leave(&mut self, saved: (i32, i32, i32, u64, u64)) {
        (self.x, self.y, self.z, self.point_stamp, self.column_stamp) = saved;
    }

    /// Valor de un nodo en un bloque.
    #[inline]
    pub fn sample(
        &mut self,
        program: &DensityProgram,
        node: NodeId,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        if x != self.x || y != self.y || z != self.z {
            self.enter(x, y, z);
        }
        self.eval(program, node)
    }

    /// Esquina de la rejilla de un nodo `interpolated` (posición de bloque de la esquina).
    /// La calcula una vez por chunk si cae dentro; si no, la calcula sin guardarla.
    pub fn corner(
        &mut self,
        program: &DensityProgram,
        node: NodeId,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        let Op::Interpolated { input, slot, .. } = program.ops[node as usize] else {
            return self.sample(program, node, x, y, z);
        };
        self.corner_value(program, input, slot, x, y, z)
    }

    /// Índice en la rejilla de la esquina `(x, y, z)`, si cae dentro del chunk en curso.
    #[inline]
    fn grid_index(
        &self,
        program: &DensityProgram,
        shape: SlotShape,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<usize> {
        let (min_x, min_z) = self.chunk?;
        if shape.count_xz == 0 || x < min_x || z < min_z || y < program.min_y {
            return None;
        }
        let i = (x - min_x) / shape.cell_xz;
        let k = (z - min_z) / shape.cell_xz;
        let j = (y - program.min_y) / shape.cell_y;
        if i < shape.count_xz && k < shape.count_xz && j < shape.count_y {
            Some(((k * shape.count_xz + i) * shape.count_y + j) as usize)
        } else {
            None
        }
    }

    fn corner_value(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        let shape = program.slots[slot as usize];
        let index = self.grid_index(program, shape, x, y, z);
        self.corner_at(program, input, slot, index, x, y, z)
    }

    /// La esquina con su índice de rejilla ya calculado (o `None` si no tiene).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn corner_at(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        index: Option<usize>,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        if let Some(index) = index {
            let grid = &self.grids[slot as usize];
            if grid.stamps[index] == self.chunk_stamp {
                return grid.values[index];
            }
        }
        let saved = self.enter(x, y, z);
        let value = self.eval(program, input);
        self.leave(saved);
        if let Some(index) = index {
            let grid = &mut self.grids[slot as usize];
            grid.values[index] = value;
            grid.stamps[index] = self.chunk_stamp;
        }
        value
    }

    /// Interpolación de un bloque cuya celda entera cae en la rejilla del chunk, con
    /// desplazamientos en vez de divisiones. Mismas operaciones `f32` que el camino
    /// general de `compute`; `None` si no se puede (y entonces lo hace el general).
    #[inline]
    fn interpolate_in_grid(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<f32> {
        let (min_x, min_z) = self.chunk?;
        let shape = program.slots[slot as usize];
        let (shift_xz, shift_y) = shape.shifts?;
        let (local_x, local_y, local_z) = (x - min_x, y - program.min_y, z - min_z);
        if local_x < 0 || local_y < 0 || local_z < 0 {
            return None;
        }
        let (i, j, k) = (local_x >> shift_xz, local_y >> shift_y, local_z >> shift_xz);
        let in_cell_x = local_x & (shape.cell_xz - 1);
        let in_cell_y = local_y & (shape.cell_y - 1);
        let in_cell_z = local_z & (shape.cell_xz - 1);
        let step_x = shape.count_y as usize;
        let step_z = (shape.count_xz * shape.count_y) as usize;
        if in_cell_x == 0 && in_cell_y == 0 && in_cell_z == 0 {
            if i >= shape.count_xz || j >= shape.count_y || k >= shape.count_xz {
                return None;
            }
            let index = k as usize * step_z + i as usize * step_x + j as usize;
            return Some(self.corner_at(program, input, slot, Some(index), x, y, z));
        }
        if i + 1 >= shape.count_xz || j + 1 >= shape.count_y || k + 1 >= shape.count_xz {
            return None;
        }
        let (cell_xz, cell_y) = (shape.cell_xz, shape.cell_y);
        let (base_x, base_y, base_z) = (x - in_cell_x, y - in_cell_y, z - in_cell_z);
        let base = k as usize * step_z + i as usize * step_x + j as usize;
        let offsets = [
            (0, 0, 0),
            (1, 0, 0),
            (0, 1, 0),
            (1, 1, 0),
            (0, 0, 1),
            (1, 0, 1),
            (0, 1, 1),
            (1, 1, 1),
        ];
        let mut corners = [0.0; 8];
        for (corner, (dx, dy, dz)) in corners.iter_mut().zip(offsets) {
            let index = base + dx * step_x + dy + dz * step_z;
            let grid = &self.grids[slot as usize];
            *corner = if grid.stamps[index] == self.chunk_stamp {
                grid.values[index]
            } else {
                self.corner_at(
                    program,
                    input,
                    slot,
                    Some(index),
                    base_x + dx as i32 * cell_xz,
                    base_y + dy as i32 * cell_y,
                    base_z + dz as i32 * cell_xz,
                )
            };
        }
        let alpha = [
            (in_cell_x as f32) / (cell_xz as f32),
            (in_cell_y as f32) / (cell_y as f32),
            (in_cell_z as f32) / (cell_xz as f32),
        ];
        Some(lerp3(alpha, corners))
    }

    /// Las ocho esquinas de la celda con origen `base`, en el orden de `lerp3`. Si la
    /// celda entera cae en la rejilla, los índices salen del de la primera esquina.
    fn cell_corners(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        (base_x, base_y, base_z): (i32, i32, i32),
    ) -> [f32; 8] {
        let shape = program.slots[slot as usize];
        let (cell_xz, cell_y) = (shape.cell_xz, shape.cell_y);
        let offsets = [
            (0, 0, 0),
            (1, 0, 0),
            (0, 1, 0),
            (1, 1, 0),
            (0, 0, 1),
            (1, 0, 1),
            (0, 1, 1),
            (1, 1, 1),
        ];
        let base = self.grid_index(program, shape, base_x, base_y, base_z);
        let far = self.grid_index(
            program,
            shape,
            base_x + cell_xz,
            base_y + cell_y,
            base_z + cell_xz,
        );
        let mut corners = [0.0; 8];
        match (base, far) {
            (Some(base), Some(_)) => {
                let step_x = shape.count_y as usize;
                let step_z = (shape.count_xz * shape.count_y) as usize;
                for (corner, (dx, dy, dz)) in corners.iter_mut().zip(offsets) {
                    let index = base + dx * step_x + dy + dz * step_z;
                    *corner = self.corner_at(
                        program,
                        input,
                        slot,
                        Some(index),
                        base_x + dx as i32 * cell_xz,
                        base_y + dy as i32 * cell_y,
                        base_z + dz as i32 * cell_xz,
                    );
                }
            }
            _ => {
                for (corner, (dx, dy, dz)) in corners.iter_mut().zip(offsets) {
                    *corner = self.corner_value(
                        program,
                        input,
                        slot,
                        base_x + dx as i32 * cell_xz,
                        base_y + dy as i32 * cell_y,
                        base_z + dz as i32 * cell_xz,
                    );
                }
            }
        }
        corners
    }

    /// Evalúa un nodo en el punto actual, con la memoria por punto o por columna.
    #[inline]
    fn eval(&mut self, program: &DensityProgram, node: NodeId) -> f32 {
        let index = node as usize;
        if !program.memo[index] {
            return self.compute(program, node);
        }
        let stamp = if program.uses_y[index] {
            self.point_stamp
        } else {
            self.column_stamp
        };
        if self.stamps[index] == stamp {
            return self.values[index];
        }
        let value = self.compute(program, node);
        self.values[index] = value;
        self.stamps[index] = stamp;
        value
    }

    /// Valor de un nodo en otro punto, volviendo luego al actual.
    fn eval_at(&mut self, program: &DensityProgram, node: NodeId, x: i32, y: i32, z: i32) -> f32 {
        let saved = self.enter(x, y, z);
        let value = self.eval(program, node);
        self.leave(saved);
        value
    }

    /// Las mismas operaciones que `VanillaWorldgen::eval`, en el mismo orden.
    fn compute(&mut self, program: &DensityProgram, node: NodeId) -> f32 {
        let (x, y, z) = (self.x, self.y, self.z);
        match &program.ops[node as usize] {
            Op::Constant(value) => *value,
            Op::Unary(op, input) => {
                let value = self.eval(program, *input);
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
            Op::Round {
                op,
                input,
                multiple,
            } => {
                let value = self.eval(program, *input);
                let multiple = self.eval(program, *multiple);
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
            Op::Binary(op, left, right) => {
                let left = self.eval(program, *left);
                let right = self.eval(program, *right);
                match op {
                    BinaryOp::Add => left + right,
                    BinaryOp::Sub => left - right,
                    BinaryOp::Mul => left * right,
                    BinaryOp::Div => left / right,
                    BinaryOp::Min => left.min(right),
                    BinaryOp::Max => left.max(right),
                }
            }
            Op::Clamp(input, min, max) => self.eval(program, *input).clamp(*min, *max),
            Op::Noise {
                noise,
                xz_scale,
                y_scale,
                shift_x,
                shift_z,
            } => {
                let shift_x = f64::from(self.eval(program, *shift_x));
                let shift_z = f64::from(self.eval(program, *shift_z));
                program.noises[*noise as usize].get(
                    f64::from(x) * xz_scale + shift_x,
                    f64::from(y) * y_scale,
                    f64::from(z) * xz_scale + shift_z,
                )
            }
            Op::ShiftA(noise) => {
                program.noises[*noise as usize].get(f64::from(x) * 0.25, 0.0, f64::from(z) * 0.25)
                    * 4.0
            }
            Op::ShiftB(noise) => {
                program.noises[*noise as usize].get(f64::from(z) * 0.25, f64::from(x) * 0.25, 0.0)
                    * 4.0
            }
            Op::Gradient {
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
            Op::Lerp(alpha, first, second) => {
                let alpha = self.eval(program, *alpha);
                // Como el lerp compilado de vanilla: alfa 0 o 1 devuelven la rama directa.
                if alpha == 0.0 {
                    self.eval(program, *first)
                } else if alpha == 1.0 {
                    self.eval(program, *second)
                } else {
                    let first = self.eval(program, *first);
                    let second = self.eval(program, *second);
                    first + alpha * (second - first)
                }
            }
            Op::RangeChoice {
                input,
                min_inclusive,
                max_exclusive,
                when_in_range,
                when_out_of_range,
            } => {
                let value = self.eval(program, *input);
                if value >= *min_inclusive && value < *max_exclusive {
                    self.eval(program, *when_in_range)
                } else {
                    self.eval(program, *when_out_of_range)
                }
            }
            Op::IntervalSelect {
                input,
                thresholds,
                functions,
            } => {
                let value = self.eval(program, *input);
                let mut index = functions.len() - 1;
                for (position, threshold) in thresholds.iter().enumerate() {
                    if value < *threshold {
                        index = position;
                        break;
                    }
                }
                self.eval(program, functions[index])
            }
            Op::Interpolated {
                input,
                cell_size_xz,
                cell_size_y,
                slot,
            } => self.interpolated(program, *input, *cell_size_xz, *cell_size_y, *slot),
            Op::Slice {
                axis,
                coordinate,
                input,
            } => match axis {
                Axis::X => self.eval_at(program, *input, *coordinate, y, z),
                Axis::Y => self.eval_at(program, *input, x, *coordinate, z),
                Axis::Z => self.eval_at(program, *input, x, y, *coordinate),
            },
            Op::FindTopSurface {
                density,
                upper_bound,
                lower_bound,
                cell_height,
            } => self.find_top_surface(program, *density, *upper_bound, *lower_bound, *cell_height),
            Op::Spline(spline) => self.spline(program, spline),
            Op::OldBlendedNoise(index) => program.blended[*index as usize].sample_lazy(x, y, z),
            Op::EndIslands => program
                .end_islands
                .as_ref()
                .expect("end_outer_islands compilado sin ruido")
                .sample(x, z),
            Op::DistanceToPoint => {
                // La misma cuenta que `end_islands::eval_other`: el signo no cambia el cuadrado.
                let (dx, dy, dz) = (-x as f32, -y as f32, -z as f32);
                (dx * dx + dy * dy + dz * dz).sqrt()
            }
        }
    }

    /// Un nodo `interpolated` en el punto actual (fuera de `compute` para que su marco de
    /// pila, con las esquinas, no pese en cada nodo sencillo).
    #[inline(never)]
    fn interpolated(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        cell_xz: i32,
        cell_y: i32,
        slot: u32,
    ) -> f32 {
        let (x, y, z) = (self.x, self.y, self.z);
        if let Some(value) = self.interpolate_in_grid(program, input, slot, x, y, z) {
            return value;
        }
        let in_cell_x = x.rem_euclid(cell_xz);
        let in_cell_y = y.rem_euclid(cell_y);
        let in_cell_z = z.rem_euclid(cell_xz);
        if in_cell_x == 0 && in_cell_y == 0 && in_cell_z == 0 {
            return self.corner_value(program, input, slot, x, y, z);
        }
        let base_x = x - in_cell_x;
        let base_y = y - in_cell_y;
        let base_z = z - in_cell_z;
        let alpha = [
            (in_cell_x as f32) / (cell_xz as f32),
            (in_cell_y as f32) / (cell_y as f32),
            (in_cell_z as f32) / (cell_xz as f32),
        ];
        let corners = self.cell_corners(program, input, slot, (base_x, base_y, base_z));
        lerp3(alpha, corners)
    }

    /// `find_top_surface`: la primera celda desde arriba con densidad positiva.
    #[inline(never)]
    fn find_top_surface(
        &mut self,
        program: &DensityProgram,
        density: NodeId,
        upper_bound: NodeId,
        lower_bound: i32,
        cell_height: i32,
    ) -> f32 {
        let (x, z) = (self.x, self.z);
        let upper = self.eval_at(program, upper_bound, x, 0, z);
        let top_y = (f64::from(upper) / f64::from(cell_height)).floor() as i32 * cell_height;
        if top_y <= lower_bound {
            return lower_bound as f32;
        }
        let mut probe_y = top_y;
        while probe_y >= lower_bound {
            if self.eval_at(program, density, x, probe_y, z) > 0.0 {
                return probe_y as f32;
            }
            probe_y -= cell_height;
        }
        lower_bound as f32
    }

    fn spline(&mut self, program: &DensityProgram, spline: &CSpline) -> f32 {
        match spline {
            CSpline::Constant(value) => *value,
            CSpline::Multipoint {
                coordinate,
                locations,
                values,
                derivatives,
            } => {
                let input = self.eval(program, *coordinate);
                // El inicio del intervalo es la última localización menor o igual que
                // el valor: primera localización mayor, menos uno.
                let count_above = locations
                    .iter()
                    .filter(|location| input < **location)
                    .count();
                let lower = locations.len() - count_above;
                let last = locations.len() - 1;
                if lower == 0 {
                    let first = self.spline(program, &values[0]);
                    linear_extend(input, first, derivatives[0], locations[0])
                } else if lower > last {
                    let value = self.spline(program, &values[last]);
                    linear_extend(input, value, derivatives[last], locations[last])
                } else {
                    let start = lower - 1;
                    let x1 = locations[start];
                    let x2 = locations[start + 1];
                    let t = (input - x1) / (x2 - x1);
                    let y1 = self.spline(program, &values[start]);
                    let y2 = self.spline(program, &values[start + 1]);
                    let d1 = derivatives[start];
                    let d2 = derivatives[start + 1];
                    let a = d1 * (x2 - x1) - (y2 - y1);
                    let b = -d2 * (x2 - x1) + (y2 - y1);
                    lerp(t, y1, y2) + t * (1.0 - t) * lerp(t, a, b)
                }
            }
        }
    }
}

fn leaky_relu(value: f32, factor: f32) -> f32 {
    if value > 0.0 {
        value
    } else {
        value * factor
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::data_pack::game_data_dir;
    use crate::domain::vanilla_worldgen::Router;

    /// El programa compilado da los mismos bits que el intérprete de árbol, función a
    /// función, en puntos sueltos y en bloques seguidos de una misma columna.
    #[test]
    fn the_compiled_program_matches_the_tree_interpreter_bit_for_bit() {
        let Some(root) = game_data_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let world = Arc::new(VanillaWorldgen::load(&root, 12_345).expect("generador"));
        let router = Router::build(&world, "overworld").expect("router");
        let trees = [
            ("final_density", router.final_density.clone()),
            ("temperature", router.temperature.clone()),
            ("vegetation", router.vegetation.clone()),
            ("continents", router.continents.clone()),
            ("erosion", router.erosion.clone()),
            ("depth", router.depth.clone()),
            ("ridges", router.ridges.clone()),
            (
                "preliminary",
                world
                    .resolved("minecraft:overworld/preliminary_surface_level")
                    .unwrap(),
            ),
            (
                "copper",
                world
                    .resolved("minecraft:overworld/ore_vein/copper_density")
                    .unwrap(),
            ),
            (
                "noodle",
                world.resolved("minecraft:overworld/caves/noodle").unwrap(),
            ),
        ];
        let mut compiler = DensityCompiler::new(&world, -64, 384);
        let ids: Vec<NodeId> = trees
            .iter()
            .map(|(_, tree)| compiler.add(tree).unwrap())
            .collect();
        let program = compiler.finish();
        let mut scratch = DensityScratch::new(&program);
        scratch.set_chunk(3, -2);
        let mut points = vec![
            (0, 64, 0),
            (1000, -30, 2000),
            (-9999, 300, 999),
            (5, 5, 5),
            (255, -64, 255),
        ];
        for y in (-64..320).step_by(7) {
            points.push((3 * 16 + 5, y, -2 * 16 + 9));
            points.push((3 * 16 + 4, y, -2 * 16 + 8));
        }
        for &(x, y, z) in &points {
            for ((name, tree), id) in trees.iter().zip(&ids) {
                let expected = world.eval(tree, x, y, z);
                let got = scratch.sample(&program, *id, x, y, z);
                assert_eq!(
                    got.to_bits(),
                    expected.to_bits(),
                    "{name} en ({x}, {y}, {z}): {got} contra {expected}"
                );
            }
        }
    }

    /// Nether y End, incluidas las islas (`end_outer_islands`) y la distancia al origen.
    #[test]
    fn nether_and_end_match_the_tree_interpreter_bit_for_bit() {
        let Some(root) = game_data_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let seed = 12_345i64;
        let world = Arc::new(VanillaWorldgen::load(&root, seed).expect("generador"));
        for (settings, min_y, height) in [("nether", 0, 128), ("end", 0, 128)] {
            let router = Router::build(&world, settings).expect("router");
            let trees = [
                ("final_density", router.final_density.clone()),
                ("temperature", router.temperature.clone()),
                ("vegetation", router.vegetation.clone()),
                ("continents", router.continents.clone()),
                ("erosion", router.erosion.clone()),
                ("depth", router.depth.clone()),
                ("ridges", router.ridges.clone()),
            ];
            let mut compiler = DensityCompiler::new(&world, min_y, height);
            if settings == "end" {
                compiler.enable_end_islands(seed);
            }
            let ids: Vec<NodeId> = trees
                .iter()
                .map(|(_, tree)| compiler.add(tree).unwrap())
                .collect();
            let program = compiler.finish();
            let mut scratch = DensityScratch::new(&program);
            scratch.set_chunk(2, -1);
            let mut points = vec![
                (0, 32, 0),
                (8, 64, 8),
                (64, 1, -32),
                (2000, 40, -1500),
                (1100, 20, 25),
            ];
            for y in (0..128).step_by(9) {
                points.push((2 * 16 + 5, y, -1 * 16 + 9));
                points.push((2 * 16 + 4, y, -1 * 16 + 8));
            }
            crate::domain::dimensions::end_islands::with_seed(seed, || {
                for &(x, y, z) in &points {
                    for ((name, tree), id) in trees.iter().zip(&ids) {
                        let expected = world.eval(tree, x, y, z);
                        let got = scratch.sample(&program, *id, x, y, z);
                        assert_eq!(
                            got.to_bits(),
                            expected.to_bits(),
                            "{settings} {name} en ({x}, {y}, {z}): {got} contra {expected}"
                        );
                    }
                }
            });
        }
    }
}
