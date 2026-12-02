//! Ruido de gradiente de vanilla 26.3: `PerlinNoise` (con su tabla de permutación),
//! `NormalNoise` (octavas normalizadas) y la pila de capas `NoiseStack`.
//! Port de `GradientNoise`, `PerlinNoise`, `NormalNoise`, `NoiseStack` y `Mth`.
//! Las operaciones se hacen en `f32` y en el mismo orden que en Java para que el
//! resultado coincida bit a bit.

use super::vanilla_random::XoroshiroRandomSource;

/// Vectores de gradiente de `GradientNoise.GRADIENT` (x, y, z).
const GRADIENT: [[i32; 3]; 16] = [
    [1, 1, 0],
    [-1, 1, 0],
    [1, -1, 0],
    [-1, -1, 0],
    [1, 0, 1],
    [-1, 0, 1],
    [1, 0, -1],
    [-1, 0, -1],
    [0, 1, 1],
    [0, -1, 1],
    [0, 1, -1],
    [0, -1, -1],
    [1, 1, 0],
    [0, -1, 1],
    [-1, 1, 0],
    [0, -1, -1],
];

/// Límite de exactitud de la coordenada antes de que vanilla la envuelva.
const HALF_ROUND_OFF: f64 = f64::from_bits(16_777_216.0_f64.to_bits() - 1);
const WRAP_PERIOD: f64 = 3.355_443_2E7;
const STANDARD_DEVIATION: f64 = 0.270_224_783_124_521_1;
const TARGET_DEVIATION: f64 = 0.333_333_333_333_333_3;
const INPUT_FACTOR: f64 = 1.018_126_888_217_522_7;

pub fn wrap_coordinate(x: f64) -> f64 {
    if (-HALF_ROUND_OFF..HALF_ROUND_OFF).contains(&x) {
        x
    } else {
        x - (x / WRAP_PERIOD + 0.5).floor() * WRAP_PERIOD
    }
}

/// `Mth.smoothstep` en `f32`.
pub fn smoothstep(x: f32) -> f32 {
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// `Mth.lerp` en `f32`.
pub fn lerp(alpha: f32, p0: f32, p1: f32) -> f32 {
    p0 + alpha * (p1 - p0)
}

fn lerp2(alpha1: f32, alpha2: f32, x00: f32, x10: f32, x01: f32, x11: f32) -> f32 {
    lerp(alpha2, lerp(alpha1, x00, x10), lerp(alpha1, x01, x11))
}

/// Interpolación trilineal. `c` va en el orden de vanilla: 000, 100, 010, 110, 001, 101, 011, 111.
pub fn lerp3(alpha: [f32; 3], c: [f32; 8]) -> f32 {
    lerp(
        alpha[2],
        lerp2(alpha[0], alpha[1], c[0], c[1], c[2], c[3]),
        lerp2(alpha[0], alpha[1], c[4], c[5], c[6], c[7]),
    )
}
/// Ruido de Perlin de vanilla: permutación de 256 entradas y desplazamiento aleatorio.
#[derive(Debug, Clone)]
pub struct PerlinNoise {
    perms: [u8; 256],
    offset_x: f64,
    offset_y: f64,
    offset_z: f64,
}

impl PerlinNoise {
    pub fn new(random: &mut XoroshiroRandomSource) -> Self {
        let offset_x = random.next_double() * 256.0;
        let offset_y = random.next_double() * 256.0;
        let offset_z = random.next_double() * 256.0;
        let mut perms = [0u8; 256];
        for (index, slot) in perms.iter_mut().enumerate() {
            *slot = index as u8;
        }
        for index in 0..256 {
            let offset = random.next_int_bounded(256 - index as i32) as usize;
            perms.swap(index, offset + index);
        }
        Self {
            perms,
            offset_x,
            offset_y,
            offset_z,
        }
    }

    pub fn offsets(&self) -> (f64, f64, f64) {
        (self.offset_x, self.offset_y, self.offset_z)
    }

    fn permute(&self, x: i32) -> i32 {
        i32::from(self.perms[(x & 0xFF) as usize])
    }

    /// Valor del ruido en (x, y, z), como `PerlinNoise.get(x, y, z)` de vanilla.
    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let x = wrap_coordinate(x) + self.offset_x;
        let y = wrap_coordinate(y) + self.offset_y;
        let z = wrap_coordinate(z) + self.offset_z;
        let floor_x = x.floor() as i32;
        let floor_y = y.floor() as i32;
        let floor_z = z.floor() as i32;
        let relative_x = (x - f64::from(floor_x)) as f32;
        let relative_y = (y - f64::from(floor_y)) as f32;
        let relative_z = (z - f64::from(floor_z)) as f32;
        self.sample_and_lerp(
            (floor_x, floor_y, floor_z),
            [relative_x, relative_y, relative_z],
            relative_y,
        )
    }

    fn grad_dot(hash: i32, x: f32, y: f32, z: f32) -> f32 {
        let [gx, gy, gz] = GRADIENT[(hash & 15) as usize];
        gx as f32 * x + gy as f32 * y + gz as f32 * z
    }

    /// Valor del ruido con la celda `(x, y, z)` y las fracciones `relative`.
    /// `original_relative_y` es la fracción sin el ajuste del "smeared".
    pub fn sample_with(
        &self,
        cell: (i32, i32, i32),
        relative: [f32; 3],
        original_relative_y: f32,
    ) -> f32 {
        self.sample_and_lerp(cell, relative, original_relative_y)
    }

    fn sample_and_lerp(
        &self,
        cell: (i32, i32, i32),
        rel: [f32; 3],
        original_relative_y: f32,
    ) -> f32 {
        let (x, y, z) = cell;
        let [relative_x, relative_y, relative_z] = rel;
        let x0 = self.permute(x);
        let x1 = self.permute(x + 1);
        let xy00 = self.permute(x0 + y);
        let xy01 = self.permute(x0 + y + 1);
        let xy10 = self.permute(x1 + y);
        let xy11 = self.permute(x1 + y + 1);
        let d000 = Self::grad_dot(self.permute(xy00 + z), relative_x, relative_y, relative_z);
        let d100 = Self::grad_dot(
            self.permute(xy10 + z),
            relative_x - 1.0,
            relative_y,
            relative_z,
        );
        let d010 = Self::grad_dot(
            self.permute(xy01 + z),
            relative_x,
            relative_y - 1.0,
            relative_z,
        );
        let d110 = Self::grad_dot(
            self.permute(xy11 + z),
            relative_x - 1.0,
            relative_y - 1.0,
            relative_z,
        );
        let d001 = Self::grad_dot(
            self.permute(xy00 + z + 1),
            relative_x,
            relative_y,
            relative_z - 1.0,
        );
        let d101 = Self::grad_dot(
            self.permute(xy10 + z + 1),
            relative_x - 1.0,
            relative_y,
            relative_z - 1.0,
        );
        let d011 = Self::grad_dot(
            self.permute(xy01 + z + 1),
            relative_x,
            relative_y - 1.0,
            relative_z - 1.0,
        );
        let d111 = Self::grad_dot(
            self.permute(xy11 + z + 1),
            relative_x - 1.0,
            relative_y - 1.0,
            relative_z - 1.0,
        );
        let x_alpha = smoothstep(relative_x);
        let y_alpha = smoothstep(original_relative_y);
        let z_alpha = smoothstep(relative_z);
        lerp3(
            [x_alpha, y_alpha, z_alpha],
            [d000, d100, d010, d110, d001, d101, d011, d111],
        )
    }
}

/// Octava de `NormalNoise`: su índice, frecuencia y amplitud (con signo).
#[derive(Debug, Clone, Copy, PartialEq)]
struct OctaveInfo {
    index: i32,
    frequency: f64,
    amplitude: f64,
}

impl OctaveInfo {
    fn seed(&self) -> String {
        format!("octave_{}", self.index)
    }

    fn abs_amplitude(&self) -> f64 {
        self.amplitude.abs()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Normalization {
    Disabled,
    Enabled,
    Legacy,
}

/// Parámetros de un `NormalNoise` tal como vienen del JSON de `worldgen/noise`.
#[derive(Debug, Clone, PartialEq)]
pub struct NoiseParameters {
    pub base_amplitude: f64,
    pub base_octave: i32,
    pub octave_count: i32,
    pub normalize: Normalization,
    pub amplitude_modifiers: Vec<f64>,
}

impl NoiseParameters {
    pub fn new(base_octave: i32, octave_count: i32) -> Self {
        Self {
            base_amplitude: 1.0,
            base_octave,
            octave_count,
            normalize: Normalization::Enabled,
            amplitude_modifiers: Vec::new(),
        }
    }
}

fn amplitude_modifier(modifiers: &[f64], index: usize) -> f64 {
    if modifiers.is_empty() {
        1.0
    } else {
        modifiers[index]
    }
}

fn build_octaves(
    base_octave: i32,
    base_amplitude: f64,
    octave_count: i32,
    normalize: bool,
    modifiers: &[f64],
) -> Vec<OctaveInfo> {
    let mut frequency = 2.0_f64.powi(base_octave);
    let mut amplitude = base_amplitude;
    if normalize {
        amplitude *= 0.5_f64.powi(-(octave_count - 1)) / (0.5_f64.powi(-octave_count) - 1.0);
    }
    let mut octaves = Vec::new();
    for i in 0..octave_count {
        let modifier = amplitude_modifier(modifiers, i as usize);
        if modifier != 0.0 {
            octaves.push(OctaveInfo {
                index: base_octave + i,
                frequency,
                amplitude: amplitude * modifier,
            });
        }
        frequency *= 2.0;
        amplitude *= 0.5;
    }
    octaves
}

fn estimate_deviation(octaves: &[OctaveInfo]) -> f64 {
    let mut variance = 0.0;
    for octave in octaves {
        let layer_deviation = STANDARD_DEVIATION * octave.abs_amplitude();
        variance += layer_deviation * layer_deviation;
    }
    variance.sqrt()
}

fn compute_normalization_factor(target_amplitude: f64, octaves: &[OctaveInfo]) -> f64 {
    let input_deviation = estimate_deviation(octaves);
    if input_deviation == 0.0 {
        return 0.0;
    }
    let input_sum_deviation = input_deviation * 2.0_f64.sqrt();
    let target_deviation = target_amplitude * TARGET_DEVIATION;
    target_deviation / input_sum_deviation
}

fn parity_expected_deviation(octave_span: i32) -> f64 {
    0.1 * (1.0 + 1.0 / f64::from(octave_span + 1))
}

fn compute_parity_normalization_factor(
    base_amplitude: f64,
    octave_count: i32,
    modifiers: &[f64],
) -> f64 {
    let mut min_octave = i32::MAX;
    let mut max_octave = i32::MIN;
    for i in 0..octave_count {
        if amplitude_modifier(modifiers, i as usize) != 0.0 {
            min_octave = min_octave.min(i);
            max_octave = max_octave.max(i);
        }
    }
    base_amplitude * 0.5 * TARGET_DEVIATION / parity_expected_deviation(max_octave - min_octave)
}

/// Ruido normalizado: suma de dos juegos de octavas de Perlin, como `NormalNoise` de vanilla.
#[derive(Debug, Clone)]
pub struct NormalNoise {
    layers: Vec<(PerlinNoise, f64, f32)>,
}

impl NormalNoise {
    /// Construye el ruido a partir de sus parámetros y de la fuente aleatoria del mundo.
    pub fn new(parameters: &NoiseParameters, random: &mut XoroshiroRandomSource) -> Self {
        let normalize = parameters.normalize != Normalization::Disabled;
        let octaves = build_octaves(
            parameters.base_octave,
            parameters.base_amplitude,
            parameters.octave_count,
            normalize,
            &parameters.amplitude_modifiers,
        );
        let target_amplitude: f64 = octaves.iter().map(OctaveInfo::abs_amplitude).sum();
        let mut normalization_factor = compute_normalization_factor(target_amplitude, &octaves);
        if parameters.normalize == Normalization::Legacy && normalization_factor != 0.0 {
            let parity = compute_parity_normalization_factor(
                parameters.base_amplitude,
                parameters.octave_count,
                &parameters.amplitude_modifiers,
            );
            normalization_factor = parity;
        }

        let first_random = random.fork_positional();
        let second_random = random.fork_positional();
        let mut layers = Vec::with_capacity(octaves.len() * 2);
        for octave in &octaves {
            let seed = octave.seed();
            let first = PerlinNoise::new(&mut first_random.from_hash_of(&seed));
            let second = PerlinNoise::new(&mut second_random.from_hash_of(&seed));
            let value_factor = (normalization_factor * octave.amplitude) as f32;
            layers.push((first, octave.frequency, value_factor));
            layers.push((second, octave.frequency * INPUT_FACTOR, value_factor));
        }
        Self { layers }
    }

    /// Valor del ruido en (x, y, z), como `NoiseStack.get` sobre las capas de Perlin.
    pub fn get(&self, x: f64, y: f64, z: f64) -> f32 {
        let mut value = 0.0_f32;
        for (noise, frequency, amplitude) in &self.layers {
            value += amplitude * noise.get(x * frequency, y * frequency, z * frequency);
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Bits de `float` sacados del vanilla 26.3 (Java 25), semilla 12345.

    #[test]
    fn perlin_matches_vanilla_bit_for_bit() {
        let perlin = PerlinNoise::new(&mut XoroshiroRandomSource::new(12345));
        assert_eq!(perlin.get(1.5, 2.25, -3.75).to_bits(), 1_054_723_834_u32);
        assert_eq!(
            perlin.get(100.3, -7.9, 55.5).to_bits(),
            (-1_112_314_609_i32) as u32
        );
        assert_eq!(
            perlin.get(-1000.125, 300.5, 0.0).to_bits(),
            (-1_091_930_098_i32) as u32
        );
    }

    #[test]
    fn normal_noise_matches_vanilla_bit_for_bit() {
        let mut random = XoroshiroRandomSource::new(12345);
        let noise = NormalNoise::new(&NoiseParameters::new(-4, 4), &mut random);
        assert_eq!(noise.get(1.5, 2.25, -3.75).to_bits(), 1_023_227_960_u32);
        assert_eq!(
            noise.get(100.3, -7.9, 55.5).to_bits(),
            (-1_099_392_323_i32) as u32
        );
    }
}
