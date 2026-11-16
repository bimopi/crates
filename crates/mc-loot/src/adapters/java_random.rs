use crate::ports::LootRandom;

const MULTIPLIER: i64 = 0x5_DEEC_E66D;
const ADDEND: i64 = 0xB;
const MASK: i64 = (1 << 48) - 1;

/// `java.util.Random` / `LegacyRandomSource`: el generador lineal congruente de 48
/// bits. Misma semilla, misma secuencia que en Java, lo que permite comparar
/// tiradas con un oráculo de vanilla.
#[derive(Debug, Clone)]
pub struct JavaRandom {
    seed: i64,
}

impl JavaRandom {
    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ MULTIPLIER) & MASK,
        }
    }

    /// Semilla a partir del reloj, para tiradas de juego.
    pub fn from_time() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos() as i64);
        Self::new(nanos ^ 0x2545_F491_4F6C_DD1D)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(MULTIPLIER).wrapping_add(ADDEND)) & MASK;
        (self.seed >> (48 - bits)) as i32
    }
}

impl LootRandom for JavaRandom {
    fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "el límite debe ser positivo");
        if (bound as u32).is_power_of_two() {
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 {
                return value;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valores de `new java.util.Random(42)`.
    #[test]
    fn matches_java_util_random() {
        let mut random = JavaRandom::new(42);
        assert_eq!(random.next_int(10), 0);
        assert_eq!(random.next_int(10), 3);
        assert_eq!(random.next_int(10), 8);
        let mut random = JavaRandom::new(42);
        assert_eq!(random.next_float(), 0.727_563_7);
        let mut random = JavaRandom::new(42);
        assert_eq!(random.next_int(16), 11);
        let mut random = JavaRandom::new(7);
        assert_eq!(random.next_int(3), 1);
        assert_eq!(random.next_float(), 0.638_537_65);
        assert_eq!(random.next_int(1_000_000_007), 608_829_478);
    }
}
