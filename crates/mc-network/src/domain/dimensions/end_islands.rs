//! Las islas del End: `EndIslandFunction` (la función de densidad `end_outer_islands`),
//! `DistanceToPointFunction` y `TheEndBiomeSource`.
//!
//! `end_outer_islands` usa un `SimplexNoise` creado con un `LegacyRandomSource(seed)`
//! (el LCG de `java.util.Random`) tras gastar 17 292 enteros, como
//! `RandomState.createEndIslandRandom`. El árbol de densidad no lleva la semilla, así
//! que el generador del End la fija en el hilo con `with_seed` antes de evaluar.

use std::cell::RefCell;
use std::rc::Rc;

/// Biomas del End en el orden de `TheEndBiomeSource.collectPossibleBiomes`.
pub const END_BIOMES: [&str; 5] = [
    "minecraft:the_end",
    "minecraft:end_highlands",
    "minecraft:end_midlands",
    "minecraft:small_end_islands",
    "minecraft:end_barrens",
];

const MULTIPLIER: i64 = 0x5_DEEC_E66D;
const ADDEND: i64 = 0xB;
const MASK: i64 = (1 << 48) - 1;

/// `LegacyRandomSource`: el LCG de 48 bits de `java.util.Random`.
#[derive(Debug, Clone)]
pub struct LegacyRandom {
    seed: i64,
}

impl LegacyRandom {
    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ MULTIPLIER) & MASK,
        }
    }

    pub fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(MULTIPLIER).wrapping_add(ADDEND)) & MASK;
        (self.seed >> (48 - bits)) as i32
    }

    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `BitRandomSource.nextInt(bound)`.
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let sample = self.next(31);
            let modulo = sample % bound;
            if sample - modulo + (bound - 1) >= 0 {
                return modulo;
            }
        }
    }

    pub fn next_double(&mut self) -> f64 {
        let upper = i64::from(self.next(26));
        let lower = i64::from(self.next(27));
        ((upper << 27) + lower) as f64 * f64::from(1.110_223E-16_f32)
    }
}

/// Gradientes de `GradientNoise.GRADIENT` (los 12 primeros bastan en 2D).
const GRADIENT: [(f64, f64); 12] = [
    (1.0, 1.0),
    (-1.0, 1.0),
    (1.0, -1.0),
    (-1.0, -1.0),
    (1.0, 0.0),
    (-1.0, 0.0),
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (0.0, 1.0),
    (0.0, -1.0),
];

/// `SimplexNoise` en 2D.
#[derive(Debug, Clone)]
pub struct SimplexNoise {
    perms: [u8; 256],
    offset_x: f64,
    offset_y: f64,
}

impl SimplexNoise {
    /// `new SimplexNoise(random, discardNoiseOffset)`.
    pub fn new(random: &mut LegacyRandom, discard_offset: bool) -> Self {
        let scale = if discard_offset { 0.0 } else { 256.0 };
        let offset_x = random.next_double() * scale;
        let offset_y = random.next_double() * scale;
        let _offset_z = random.next_double() * scale;
        let mut perms = [0u8; 256];
        for (index, value) in perms.iter_mut().enumerate() {
            *value = index as u8;
        }
        for index in 0..256usize {
            let offset = random.next_int_bounded(256 - index as i32) as usize;
            perms.swap(index, offset + index);
        }
        Self {
            perms,
            offset_x,
            offset_y,
        }
    }

    fn permute(&self, x: i32) -> i32 {
        i32::from(self.perms[(x & 0xFF) as usize])
    }

    fn corner(index: i32, x: f64, y: f64) -> f64 {
        let t = 0.5 - x * x - y * y;
        if t < 0.0 {
            return 0.0;
        }
        let t = t * t;
        let (gx, gy) = GRADIENT[index as usize];
        t * t * (gx * x + gy * y)
    }

    /// `SimplexNoise.get(x, y)`.
    pub fn get(&self, x: f64, y: f64) -> f32 {
        let sqrt3 = 3.0f64.sqrt();
        let f2 = 0.5 * (sqrt3 - 1.0);
        let g2 = (3.0 - sqrt3) / 6.0;
        let xin = x + self.offset_x;
        let yin = y + self.offset_y;
        let s = (xin + yin) * f2;
        let i = (xin + s).floor() as i32;
        let j = (yin + s).floor() as i32;
        let t = f64::from(i + j) * g2;
        let x0 = xin - (f64::from(i) - t);
        let y0 = yin - (f64::from(j) - t);
        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let x1 = x0 - f64::from(i1) + g2;
        let y1 = y0 - f64::from(j1) + g2;
        let x2 = x0 - 1.0 + 2.0 * g2;
        let y2 = y0 - 1.0 + 2.0 * g2;
        let ii = i & 0xFF;
        let jj = j & 0xFF;
        let gi0 = self.permute(ii + self.permute(jj)) % 12;
        let gi1 = self.permute(ii + i1 + self.permute(jj + j1)) % 12;
        let gi2 = self.permute(ii + 1 + self.permute(jj + 1)) % 12;
        let n = Self::corner(gi0, x0, y0) + Self::corner(gi1, x1, y1) + Self::corner(gi2, x2, y2);
        (70.0 * n) as f32
    }
}

/// El ruido de las islas exteriores de una semilla.
#[derive(Debug, Clone)]
pub struct EndIslands {
    noise: SimplexNoise,
}

impl EndIslands {
    /// `EndIslandFunction.compileSampler`.
    pub fn new(seed: i64) -> Self {
        let mut random = LegacyRandom::new(seed);
        for _ in 0..17_292 {
            random.next_int();
        }
        Self {
            noise: SimplexNoise::new(&mut random, true),
        }
    }

    /// `EndIslandFunction.getHeightValue`: altura de la isla en una sección de 8×8.
    fn height_value(&self, section_x: i32, section_z: i32) -> f32 {
        // División y resto de Java (hacia cero), como el original.
        let chunk_x = section_x / 2;
        let chunk_z = section_z / 2;
        let sub_x = section_x % 2;
        let sub_z = section_z % 2;
        let mut offsets = -100.0f32;
        for xo in -12..=12i32 {
            for zo in -12..=12i32 {
                let total_x = i64::from(chunk_x + xo);
                let total_z = i64::from(chunk_z + zo);
                if total_x * total_x + total_z * total_z > 4096
                    && self.noise.get(total_x as f64, total_z as f64) < -0.9
                {
                    let size = ((total_x as f32).abs() * 3439.0 + (total_z as f32).abs() * 147.0)
                        % 13.0
                        + 9.0;
                    let xd = (sub_x - xo * 2) as f32;
                    let zd = (sub_z - zo * 2) as f32;
                    let value = (100.0 - (xd * xd + zd * zd).sqrt() * size).clamp(-100.0, 80.0);
                    offsets = offsets.max(value);
                }
            }
        }
        offsets
    }

    /// `EndIslandFunction.Sampler.sampleValue`: no depende de la `y`.
    pub fn sample(&self, x: i32, z: i32) -> f32 {
        (self.height_value(x / 8, z / 8) - 8.0) / 128.0
    }
}

thread_local! {
    /// Semilla del mundo que se está generando en este hilo.
    static SEED: RefCell<i64> = const { RefCell::new(0) };
    /// Las islas de la última semilla: crearlas cuesta 17 292 enteros.
    static ISLANDS: RefCell<Option<(i64, Rc<EndIslands>)>> = const { RefCell::new(None) };
}

/// Evalúa `body` con la semilla del mundo fijada para `end_outer_islands`.
pub fn with_seed<T>(seed: i64, body: impl FnOnce() -> T) -> T {
    let previous = SEED.with(|cell| cell.replace(seed));
    let result = body();
    SEED.with(|cell| *cell.borrow_mut() = previous);
    result
}

fn islands() -> Rc<EndIslands> {
    let seed = SEED.with(|cell| *cell.borrow());
    ISLANDS.with(|cell| {
        let mut cached = cell.borrow_mut();
        if let Some((stored, islands)) = cached.as_ref() {
            if *stored == seed {
                return islands.clone();
            }
        }
        let islands = Rc::new(EndIslands::new(seed));
        *cached = Some((seed, islands.clone()));
        islands
    })
}

/// Las funciones de densidad que solo usa el End (`Density::Other`).
///
/// `distance_to_point` solo aparece en `end/islands.json`, con el punto (0, 0, 0) y la
/// métrica euclídea; el árbol de densidad no guarda sus parámetros, así que se toman
/// esos.
pub fn eval_other(kind: &str, x: i32, y: i32, z: i32) -> f32 {
    match kind {
        "end_outer_islands" => islands().sample(x, z),
        "distance_to_point" => {
            let (dx, dy, dz) = (-x as f32, -y as f32, -z as f32);
            (dx * dx + dy * dy + dz * dz).sqrt()
        }
        other => panic!("función de densidad no soportada: {other}"),
    }
}

/// `TheEndBiomeSource.getNoiseBiome` para una posición de bloque. `erosion` es el campo
/// del router (en el End, `end/islands`).
pub fn end_biome(
    block_x: i32,
    block_y: i32,
    block_z: i32,
    mut erosion: impl FnMut(i32, i32, i32) -> f32,
) -> &'static str {
    let chunk_x = i64::from(block_x >> 4);
    let chunk_z = i64::from(block_z >> 4);
    if chunk_x * chunk_x + chunk_z * chunk_z <= 4096 {
        return END_BIOMES[0];
    }
    let weird_x = ((block_x >> 4) * 2 + 1) * 8;
    let weird_z = ((block_z >> 4) * 2 + 1) * 8;
    let height = f64::from(erosion(weird_x, block_y, weird_z));
    if height > 0.25 {
        END_BIOMES[1]
    } else if height >= -0.0625 {
        END_BIOMES[2]
    } else if height < -0.21875 {
        END_BIOMES[3]
    } else {
        END_BIOMES[4]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_lcg_es_el_de_java() {
        // `new java.util.Random(42).nextInt()` = -1170105035, y `nextInt(10)` = 0.
        let mut random = LegacyRandom::new(42);
        assert_eq!(random.next_int(), -1_170_105_035);
        let mut random = LegacyRandom::new(42);
        assert_eq!(random.next_int_bounded(10), 0);
        // `new Random(0).nextDouble()` = 0.730967787376657.
        let mut random = LegacyRandom::new(0);
        assert!((random.next_double() - 0.730_967_787_376_657).abs() < 1e-15);
    }

    #[test]
    fn la_isla_central_y_el_vacio() {
        let islands = EndIslands::new(1234);
        // La isla central no es de esta función (va aparte en `end/islands`): en el
        // centro solo queda el mínimo, -100.
        assert_eq!(islands.sample(0, 0), (-100.0 - 8.0) / 128.0);
        // Hay islas exteriores en algún sitio lejos del centro.
        let found = (0..200).any(|step| islands.sample(1100 + step * 40, step * 25) > 0.0);
        assert!(found, "ninguna isla exterior");
        // Determinista.
        assert_eq!(
            islands.sample(5000, -7000),
            EndIslands::new(1234).sample(5000, -7000)
        );
    }

    #[test]
    fn el_bioma_del_centro_es_the_end() {
        assert_eq!(end_biome(0, 64, 0, |_, _, _| 1.0), "minecraft:the_end");
        assert_eq!(
            end_biome(5000, 64, 0, |_, _, _| 1.0),
            "minecraft:end_highlands"
        );
        assert_eq!(
            end_biome(5000, 64, 0, |_, _, _| 0.0),
            "minecraft:end_midlands"
        );
        assert_eq!(
            end_biome(5000, 64, 0, |_, _, _| -0.1),
            "minecraft:end_barrens"
        );
        assert_eq!(
            end_biome(5000, 64, 0, |_, _, _| -0.5),
            "minecraft:small_end_islands"
        );
    }

    #[test]
    fn la_semilla_del_hilo_se_restaura() {
        with_seed(7, || {
            assert_eq!(eval_other("end_outer_islands", 0, 0, 0), -0.843_75);
        });
        assert_eq!(eval_other("distance_to_point", 3, 0, 4), 5.0);
    }
}
