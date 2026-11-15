//! Aleatoriedad de vanilla 26.3: Xoroshiro128++, la fuente que usa el generador de
//! terreno y las fuentes posicionales (una por coordenada o por nombre).
//! Port de `XoroshiroRandomSource`, `Xoroshiro128PlusPlus`, `RandomSupport` y `Mth.getSeed`.

const FLOAT_UNIT: f32 = 5.960_464_5E-8;
const DOUBLE_UNIT: f64 = 1.110_223E-16_f32 as f64;

/// Constantes de la expansión de semilla de vanilla (de la semilla legacy a 128 bits).
const SEED_LO_XOR: i64 = 7_640_891_576_956_012_809;
const SEED_HI_ADD: i64 = -7_046_029_254_386_353_131;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Xoroshiro128PlusPlus {
    lo: i64,
    hi: i64,
}

impl Xoroshiro128PlusPlus {
    pub fn new(lo: i64, hi: i64) -> Self {
        if lo | hi == 0 {
            return Self {
                lo: SEED_HI_ADD,
                hi: SEED_LO_XOR,
            };
        }
        Self { lo, hi }
    }

    pub fn next_long(&mut self) -> i64 {
        let s0 = self.lo;
        let mut s1 = self.hi;
        let result = (s0.wrapping_add(s1) as u64).rotate_left(17) as i64;
        let result = result.wrapping_add(s0);
        s1 ^= s0;
        self.lo = (s0 as u64).rotate_left(49) as i64 ^ s1 ^ (s1 << 21);
        self.hi = (s1 as u64).rotate_left(28) as i64;
        result
    }
}

/// Mezcla de 64 bits de vanilla (Stafford variante 13).
pub fn mix_stafford13(mut z: i64) -> i64 {
    z = (z ^ ((z as u64) >> 30) as i64).wrapping_mul(-4_658_895_280_553_007_687);
    z = (z ^ ((z as u64) >> 27) as i64).wrapping_mul(-7_723_592_293_110_705_685);
    z ^ ((z as u64) >> 31) as i64
}

/// Semilla de 128 bits: la expansión de una semilla de 64 bits, mezclada.
fn upgrade_seed(seed: i64) -> (i64, i64) {
    let lo = seed ^ SEED_LO_XOR;
    let hi = lo.wrapping_add(SEED_HI_ADD);
    (mix_stafford13(lo), mix_stafford13(hi))
}

/// Semilla de 128 bits a partir del MD5 del nombre (bytes en orden de red).
fn seed_from_hash_of(name: &str) -> (i64, i64) {
    let digest = md5::compute(name.as_bytes()).0;
    let lo = i64::from_be_bytes(digest[..8].try_into().unwrap_or([0; 8]));
    let hi = i64::from_be_bytes(digest[8..].try_into().unwrap_or([0; 8]));
    (lo, hi)
}

/// `Mth.getSeed`: la semilla de una coordenada, con la aritmética de enteros de Java.
pub fn position_seed(x: i32, y: i32, z: i32) -> i64 {
    let seed = i64::from(x.wrapping_mul(3_129_871)) ^ (i64::from(z) * 116_129_781) ^ i64::from(y);
    let seed = seed
        .wrapping_mul(seed)
        .wrapping_mul(42_317_861)
        .wrapping_add(seed.wrapping_mul(11));
    seed >> 16
}

#[derive(Debug, Clone)]
pub struct XoroshiroRandomSource {
    generator: Xoroshiro128PlusPlus,
}

impl XoroshiroRandomSource {
    pub fn new(seed: i64) -> Self {
        let (lo, hi) = upgrade_seed(seed);
        Self {
            generator: Xoroshiro128PlusPlus::new(lo, hi),
        }
    }

    pub fn from_longs(lo: i64, hi: i64) -> Self {
        Self {
            generator: Xoroshiro128PlusPlus::new(lo, hi),
        }
    }

    pub fn next_long(&mut self) -> i64 {
        self.generator.next_long()
    }

    pub fn next_int(&mut self) -> i32 {
        self.generator.next_long() as i32
    }

    /// Entero en [0, bound) sin sesgo, como `nextInt(int)` de vanilla.
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "el límite debe ser positivo");
        let bound = u64::from(bound as u32);
        let mut random = u64::from(self.next_int() as u32);
        let mut product = random * bound;
        let mut fraction = product & 0xFFFF_FFFF;
        if fraction < bound {
            let start = ((1u64 << 32) - bound) % bound;
            while fraction < start {
                random = u64::from(self.next_int() as u32);
                product = random * bound;
                fraction = product & 0xFFFF_FFFF;
            }
        }
        (product >> 32) as i32
    }

    pub fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * FLOAT_UNIT
    }

    pub fn next_double(&mut self) -> f64 {
        self.next_bits(53) as f64 * DOUBLE_UNIT
    }

    fn next_bits(&mut self, bits: u32) -> u64 {
        (self.generator.next_long() as u64) >> (64 - bits)
    }

    /// Fuente de la que salen las fuentes posicionales de todo el generador.
    pub fn fork_positional(&mut self) -> XoroshiroPositionalFactory {
        let lo = self.generator.next_long();
        let hi = self.generator.next_long();
        XoroshiroPositionalFactory { lo, hi }
    }
}

/// Fuente posicional: cada coordenada o nombre produce su propia secuencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XoroshiroPositionalFactory {
    lo: i64,
    hi: i64,
}

impl XoroshiroPositionalFactory {
    pub fn at(&self, x: i32, y: i32, z: i32) -> XoroshiroRandomSource {
        XoroshiroRandomSource::from_longs(position_seed(x, y, z) ^ self.lo, self.hi)
    }

    pub fn from_hash_of(&self, name: &str) -> XoroshiroRandomSource {
        let (lo, hi) = seed_from_hash_of(name);
        XoroshiroRandomSource::from_longs(lo ^ self.lo, hi ^ self.hi)
    }

    pub fn from_seed(&self, seed: i64) -> XoroshiroRandomSource {
        XoroshiroRandomSource::from_longs(seed ^ self.lo, seed ^ self.hi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Valores sacados del servidor vanilla 26.3 (Java 25), con la misma semilla 12345.

    #[test]
    fn longs_match_vanilla() {
        let mut random = XoroshiroRandomSource::new(12345);
        assert_eq!(random.next_long(), -8_118_485_274_630_516_485);
        assert_eq!(random.next_long(), 8_241_557_746_459_281_790);
        assert_eq!(random.next_long(), 4_143_755_034_716_878_659);
    }

    #[test]
    fn bounded_ints_match_vanilla() {
        let mut random = XoroshiroRandomSource::new(12345);
        assert_eq!(random.next_int_bounded(100), 1);
        assert_eq!(random.next_int_bounded(100), 81);
        assert_eq!(random.next_int_bounded(100), 87);
    }

    #[test]
    fn doubles_match_vanilla() {
        let mut random = XoroshiroRandomSource::new(12345);
        assert_eq!(random.next_double(), 0.559_896_031_397_700_8);
    }

    #[test]
    fn positional_sources_match_vanilla() {
        let mut source = XoroshiroRandomSource::new(12345);
        let factory = source.fork_positional();
        assert_eq!(factory.at(1, 2, 3).next_long(), -5_850_280_193_347_195_112);
        assert_eq!(
            factory.from_hash_of("minecraft:terrain").next_long(),
            2_469_905_110_261_187_857
        );
        assert_eq!(factory.from_seed(42).next_long(), 782_221_843_136_418_875);
    }
}
