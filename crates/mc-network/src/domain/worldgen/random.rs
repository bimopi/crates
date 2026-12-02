//! Aleatoriedad de la decoración de vanilla.
//!
//! `WorldgenRandom` extiende `LegacyRandomSource` y delega los bits en una fuente
//! Xoroshiro: `next(bits)` es `nextLong() >>> (64 - bits)`, pero `nextInt(bound)`,
//! `nextDouble()`... son los de `BitRandomSource` (el algoritmo de `java.util.Random`),
//! no los de Xoroshiro. Port de `WorldgenRandom`, `BitRandomSource`, `RandomSource` y
//! `MarsagliaPolarGaussian`.
//!
//! `LegacyRandom` es `LegacyRandomSource` (el LCG de `java.util.Random`), que vanilla usa
//! para el ruido de información de bioma de las flores (`Biome.BIOME_INFO_NOISE`).

use super::super::vanilla_random::XoroshiroRandomSource;

const FLOAT_UNIT: f32 = 5.960_464_5E-8;
const DOUBLE_UNIT: f64 = 1.110_223E-16_f32 as f64;

/// Lo que todas las fuentes de bits comparten: `BitRandomSource` y los métodos por
/// defecto de `RandomSource`.
pub trait BitRandom {
    /// `next(bits)`: los `bits` bits altos, como entero de Java (con signo).
    fn next_bits(&mut self, bits: u32) -> i32;
    /// `nextGaussian`.
    fn next_gaussian(&mut self) -> f64;

    fn next_int(&mut self) -> i32 {
        self.next_bits(32)
    }

    /// `nextInt(bound)` de `BitRandomSource`.
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            // Vanilla lanzaría; aquí se devuelve 0 para no tumbar la generación con un
            // data pack mal hecho.
            return 0;
        }
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next_bits(31))) >> 31) as i32;
        }
        loop {
            let sample = self.next_bits(31);
            let modulo = sample % bound;
            if sample.wrapping_sub(modulo).wrapping_add(bound - 1) >= 0 {
                return modulo;
            }
        }
    }

    fn next_long(&mut self) -> i64 {
        let upper = i64::from(self.next_bits(32));
        let lower = i64::from(self.next_bits(32));
        (upper << 32).wrapping_add(lower)
    }

    fn next_bool(&mut self) -> bool {
        self.next_bits(1) != 0
    }

    fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * FLOAT_UNIT
    }

    fn next_double(&mut self) -> f64 {
        let upper = i64::from(self.next_bits(26));
        let lower = i64::from(self.next_bits(27));
        ((upper << 27) + lower) as f64 * DOUBLE_UNIT
    }

    /// `nextIntBetweenInclusive` y `Mth.randomBetweenInclusive`.
    fn between_inclusive(&mut self, min: i32, max: i32) -> i32 {
        self.next_int_bounded(max - min + 1) + min
    }

    /// `Mth.nextInt(random, min, max)`: `min` si el rango está vacío.
    fn mth_next_int(&mut self, min: i32, max: i32) -> i32 {
        if min >= max {
            min
        } else {
            self.next_int_bounded(max - min + 1) + min
        }
    }
}

/// La gaussiana de Marsaglia que guarda el segundo valor para la siguiente llamada.
#[derive(Debug, Clone, Default)]
struct Gaussian {
    next: Option<f64>,
}

impl Gaussian {
    fn sample<R: BitRandom + ?Sized>(&mut self, random: &mut R) -> f64 {
        if let Some(value) = self.next.take() {
            return value;
        }
        loop {
            let x = 2.0 * random.next_double() - 1.0;
            let y = 2.0 * random.next_double() - 1.0;
            let radius = x * x + y * y;
            if radius < 1.0 && radius != 0.0 {
                let multiplier = (-2.0 * radius.ln() / radius).sqrt();
                self.next = Some(y * multiplier);
                return x * multiplier;
            }
        }
    }
}

/// `WorldgenRandom(new XoroshiroRandomSource(...))`: la fuente de la decoración.
#[derive(Debug, Clone)]
pub struct WorldgenRandom {
    source: XoroshiroRandomSource,
    gaussian: Gaussian,
}

impl WorldgenRandom {
    pub fn new(seed: i64) -> Self {
        Self {
            source: XoroshiroRandomSource::new(seed),
            gaussian: Gaussian::default(),
        }
    }

    /// `setSeed`: Xoroshiro vuelve a expandir la semilla. `WorldgenRandom` no reinicia
    /// la gaussiana de `LegacyRandomSource` (sobrescribe `setSeed`), y aquí tampoco.
    pub fn set_seed(&mut self, seed: i64) {
        self.source = XoroshiroRandomSource::new(seed);
    }

    /// `setDecorationSeed`: la semilla de la decoración de un chunk.
    pub fn set_decoration_seed(&mut self, seed: i64, block_x: i32, block_z: i32) -> i64 {
        self.set_seed(seed);
        let x_scale = self.next_long() | 1;
        let z_scale = self.next_long() | 1;
        let result = (i64::from(block_x).wrapping_mul(x_scale))
            .wrapping_add(i64::from(block_z).wrapping_mul(z_scale))
            ^ seed;
        self.set_seed(result);
        result
    }

    /// `setFeatureSeed`: la semilla de una característica dentro de su paso.
    pub fn set_feature_seed(&mut self, decoration_seed: i64, index: i32, step: i32) {
        let result = decoration_seed
            .wrapping_add(i64::from(index))
            .wrapping_add(10_000 * i64::from(step));
        self.set_seed(result);
    }

    /// `setLargeFeatureSeed`: la de los carvers y estructuras grandes.
    pub fn set_large_feature_seed(&mut self, seed: i64, chunk_x: i32, chunk_z: i32) {
        self.set_seed(seed);
        let x_scale = self.next_long();
        let z_scale = self.next_long();
        let result = i64::from(chunk_x).wrapping_mul(x_scale)
            ^ i64::from(chunk_z).wrapping_mul(z_scale)
            ^ seed;
        self.set_seed(result);
    }
}

impl BitRandom for WorldgenRandom {
    fn next_bits(&mut self, bits: u32) -> i32 {
        ((self.source.next_long() as u64) >> (64 - bits)) as i32
    }

    fn next_gaussian(&mut self) -> f64 {
        let mut gaussian = std::mem::take(&mut self.gaussian);
        let value = gaussian.sample(self);
        self.gaussian = gaussian;
        value
    }
}

/// `LegacyRandomSource`: el LCG de `java.util.Random`.
#[derive(Debug, Clone)]
pub struct LegacyRandom {
    seed: i64,
    gaussian: Gaussian,
}

const LCG_MULTIPLIER: i64 = 0x5_DEEC_E66D;
const LCG_MASK: i64 = (1 << 48) - 1;

impl LegacyRandom {
    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ LCG_MULTIPLIER) & LCG_MASK,
            gaussian: Gaussian::default(),
        }
    }

    /// `consumeCount`: descarta `rounds` enteros.
    pub fn consume(&mut self, rounds: usize) {
        for _ in 0..rounds {
            self.next_int();
        }
    }
}

impl BitRandom for LegacyRandom {
    fn next_bits(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(LCG_MULTIPLIER).wrapping_add(11)) & LCG_MASK;
        (self.seed >> (48 - bits)) as i32
    }

    fn next_gaussian(&mut self) -> f64 {
        let mut gaussian = std::mem::take(&mut self.gaussian);
        let value = gaussian.sample(self);
        self.gaussian = gaussian;
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_lcg_coincide_con_java_util_random() {
        // `new java.util.Random(42)`: nextInt() = -1170105035, nextInt(10) = 3 (Java 25).
        let mut random = LegacyRandom::new(42);
        assert_eq!(random.next_int(), -1_170_105_035);
        let mut random = LegacyRandom::new(42);
        assert_eq!(random.next_int_bounded(10), 0);
        assert_eq!(random.next_int_bounded(10), 3);
        let mut random = LegacyRandom::new(42);
        // Java da 0.7275636800328681; vanilla multiplica por `1.110223E-16F` y difiere poco.
        assert!((random.next_double() - 0.727_563_680_032_868_1).abs() < 1e-6);
    }

    #[test]
    fn worldgen_usa_los_bits_altos_de_xoroshiro() {
        let mut worldgen = WorldgenRandom::new(12345);
        let mut raw = XoroshiroRandomSource::new(12345);
        let expected = ((raw.next_long() as u64) >> 33) as i32;
        assert_eq!(worldgen.next_bits(31), expected);
    }

    #[test]
    fn la_semilla_de_decoracion_es_determinista() {
        let mut a = WorldgenRandom::new(0);
        let mut b = WorldgenRandom::new(99);
        let seed_a = a.set_decoration_seed(1234, 16, -32);
        let seed_b = b.set_decoration_seed(1234, 16, -32);
        assert_eq!(seed_a, seed_b);
        a.set_feature_seed(seed_a, 3, 6);
        b.set_feature_seed(seed_b, 3, 6);
        assert_eq!(a.next_int_bounded(16), b.next_int_bounded(16));
        assert_ne!(seed_a, a.set_decoration_seed(1234, 32, -32));
    }

    #[test]
    fn el_entero_acotado_queda_en_rango() {
        let mut random = WorldgenRandom::new(7);
        for bound in [1, 2, 3, 7, 16, 100, 1 << 20] {
            for _ in 0..200 {
                let value = random.next_int_bounded(bound);
                assert!((0..bound).contains(&value));
            }
        }
    }
}
