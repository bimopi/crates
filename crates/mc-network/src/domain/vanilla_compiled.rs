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
include!("vanilla_compiled/new_to_node.rs");
include!("vanilla_compiled/new_to_nether_and_end_match.rs");
