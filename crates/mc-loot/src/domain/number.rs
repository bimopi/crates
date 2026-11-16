use crate::ports::LootRandom;

/// Proveedor de números (`providers/number`). Solo los tipos que usan las tablas de
/// vanilla; los demás se cargan como constante 0 y se avisan al cargar.
#[derive(Debug, Clone, PartialEq)]
pub enum NumberProvider {
    Constant(f32),
    Uniform {
        min: Box<NumberProvider>,
        max: Box<NumberProvider>,
    },
    Binomial {
        n: Box<NumberProvider>,
        p: Box<NumberProvider>,
    },
}

impl NumberProvider {
    pub const ONE: Self = Self::Constant(1.0);

    /// `getInt`: las constantes se truncan hacia abajo; el uniforme entero es
    /// `Mth.nextInt(min, max)` con los dos extremos incluidos.
    pub fn int(&self, random: &mut dyn LootRandom) -> i32 {
        match self {
            Self::Constant(value) => value.floor() as i32,
            Self::Uniform { min, max } => {
                let min = min.int(random);
                let max = max.int(random);
                if min >= max {
                    min
                } else {
                    random.next_int(max - min + 1) + min
                }
            }
            Self::Binomial { n, p } => {
                let n = n.int(random);
                let p = p.float(random);
                (0..n).filter(|_| random.next_float() < p).count() as i32
            }
        }
    }

    /// `getFloat`: el uniforme es `Mth.nextFloat(min, max)`.
    pub fn float(&self, random: &mut dyn LootRandom) -> f32 {
        match self {
            Self::Constant(value) => *value,
            Self::Uniform { min, max } => {
                let min = min.float(random);
                let max = max.float(random);
                if min >= max {
                    min
                } else {
                    random.next_float() * (max - min) + min
                }
            }
            Self::Binomial { .. } => self.int(random) as f32,
        }
    }
}

/// Límite entero con extremos opcionales (`IntLimit`, `IntRange`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IntBound {
    pub min: Option<i32>,
    pub max: Option<i32>,
}

impl IntBound {
    pub fn clamp(self, value: i32) -> i32 {
        let value = self.min.map_or(value, |min| value.max(min));
        self.max.map_or(value, |max| value.min(max))
    }

    pub fn contains(self, value: i32) -> bool {
        self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::JavaRandom;

    #[test]
    fn uniform_int_stays_inside_both_bounds() {
        let provider = NumberProvider::Uniform {
            min: Box::new(NumberProvider::Constant(-6.0)),
            max: Box::new(NumberProvider::Constant(2.0)),
        };
        let mut random = JavaRandom::new(7);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..500 {
            let value = provider.int(&mut random);
            assert!((-6..=2).contains(&value));
            seen.insert(value);
        }
        assert_eq!(seen.len(), 9, "todos los valores salen");
    }

    #[test]
    fn bounds_clamp_and_contain() {
        let bound = IntBound {
            min: Some(0),
            max: None,
        };
        assert_eq!(bound.clamp(-4), 0);
        assert_eq!(bound.clamp(9), 9);
        assert!(bound.contains(0));
        assert!(!bound.contains(-1));
    }
}
