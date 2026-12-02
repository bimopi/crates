//! Encantamientos del data pack (`enchantment/*.json`) y la lógica de
//! `EnchantmentHelper` que usan la mesa de encantamientos y el yunque.

use super::crafting::Ingredient;
use super::item_stack::ItemStack;

/// Coste lineal por nivel (`Enchantment.Cost`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cost {
    pub base: i32,
    pub per_level: i32,
}

impl Cost {
    pub fn at(self, level: i32) -> i32 {
        self.base + self.per_level * (level - 1)
    }
}

/// Un encantamiento del data pack, con lo que importa fuera de sus efectos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnchantmentDef {
    /// Nombre completo (`minecraft:sharpness`).
    pub name: String,
    pub max_level: i32,
    pub weight: i32,
    pub anvil_cost: i32,
    pub min_cost: Cost,
    pub max_cost: Cost,
    /// Objetos que admite (`supported_items`).
    pub supported: Ingredient,
    /// Objetos con los que sale en la mesa (`primary_items`); vacío = los admitidos.
    pub primary: Option<Ingredient>,
    /// Encantamientos incompatibles (`exclusive_set`, ya resuelto).
    pub exclusive: Vec<String>,
}

impl EnchantmentDef {
    /// `Enchantment.canEnchant`: el objeto está entre los admitidos.
    pub fn can_enchant(&self, stack: ItemStack) -> bool {
        self.supported.test(stack)
    }

    /// `isPrimaryItem`.
    pub fn is_primary(&self, stack: ItemStack) -> bool {
        self.can_enchant(stack)
            && self
                .primary
                .as_ref()
                .is_none_or(|primary| primary.test(stack))
    }
}

/// Todos los encantamientos y los tags que usa la mesa.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnchantmentRegistry {
    pub defs: Vec<EnchantmentDef>,
    /// `#minecraft:in_enchanting_table`, en su orden (cuenta para el azar).
    pub in_table: Vec<String>,
    /// `#minecraft:curse`.
    pub curses: Vec<String>,
}

impl EnchantmentRegistry {
    pub fn get(&self, name: &str) -> Option<&EnchantmentDef> {
        let name = super::components::full_name(name);
        self.defs.iter().find(|def| def.name == name)
    }

    /// `Enchantment.areCompatible`: distintos y ninguno en el conjunto exclusivo del otro.
    pub fn compatible(&self, a: &str, b: &str) -> bool {
        if a == b {
            return false;
        }
        let excludes = |x: &str, y: &str| {
            self.get(x)
                .is_some_and(|def| def.exclusive.iter().any(|name| name == y))
        };
        !excludes(a, b) && !excludes(b, a)
    }

    pub fn is_curse(&self, name: &str) -> bool {
        self.curses.iter().any(|curse| curse == name)
    }
}

/// `java.util.Random` (lo que vanilla usa como `LegacyRandomSource`).
#[derive(Debug, Clone)]
pub struct JavaRandom {
    seed: i64,
}

impl JavaRandom {
    const MULTIPLIER: i64 = 0x5DEECE66D;

    pub fn new(seed: i64) -> Self {
        Self {
            seed: (seed ^ Self::MULTIPLIER) & ((1 << 48) - 1),
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(Self::MULTIPLIER).wrapping_add(0xB)) & ((1 << 48) - 1);
        (self.seed >> (48 - bits)) as i32
    }

    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        if bound & (bound - 1) == 0 {
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let value = bits % bound;
            if bits - value + (bound - 1) >= 0 {
                return value;
            }
        }
    }

    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }
}

/// `EnchantmentHelper.getEnchantmentCost`: coste de la fila `slot` con `bookcases` estanterías.
pub fn enchantment_cost(
    random: &mut JavaRandom,
    slot: i32,
    bookcases: i32,
    stack: ItemStack,
) -> i32 {
    if stack.properties().enchantable <= 0 {
        return 0;
    }
    let bookcases = bookcases.min(15);
    let selected =
        random.next_int_bounded(8) + 1 + (bookcases >> 1) + random.next_int_bounded(bookcases + 1);
    match slot {
        0 => (selected / 3).max(1),
        1 => selected * 2 / 3 + 1,
        _ => selected.max(bookcases * 2),
    }
}

/// `EnchantmentHelper.selectEnchantment` con los encantamientos de la mesa.
pub fn select_enchantments(
    registry: &EnchantmentRegistry,
    random: &mut JavaRandom,
    stack: ItemStack,
    cost: i32,
) -> Vec<(String, i32)> {
    let mut results = Vec::new();
    let enchantable = stack.properties().enchantable;
    if enchantable <= 0 {
        return results;
    }
    let mut cost = cost
        + 1
        + random.next_int_bounded(enchantable / 4 + 1)
        + random.next_int_bounded(enchantable / 4 + 1);
    let span = (random.next_float() + random.next_float() - 1.0) * 0.15;
    cost = ((cost as f32 + cost as f32 * span).round() as i32).max(1);
    let mut available = available_enchantments(registry, cost, stack);
    if available.is_empty() {
        return results;
    }
    if let Some(pick) = weighted_pick(registry, random, &available) {
        results.push(pick);
    }
    while random.next_int_bounded(50) <= cost {
        if let Some((last, _)) = results.last() {
            let last = last.clone();
            available.retain(|(name, _)| registry.compatible(&last, name));
        }
        if available.is_empty() {
            break;
        }
        if let Some(pick) = weighted_pick(registry, random, &available) {
            results.push(pick);
        }
        cost /= 2;
    }
    results
}

/// `getAvailableEnchantmentResults`: para cada encantamiento de la mesa, el nivel
/// más alto cuyo coste encaja.
fn available_enchantments(
    registry: &EnchantmentRegistry,
    value: i32,
    stack: ItemStack,
) -> Vec<(String, i32)> {
    let is_book = mc_registry::domain::item_registry::item_name(stack.item_id) == Some("book");
    let mut results = Vec::new();
    for name in &registry.in_table {
        let Some(def) = registry.get(name) else {
            continue;
        };
        if !is_book && !def.is_primary(stack) {
            continue;
        }
        for level in (1..=def.max_level).rev() {
            if value >= def.min_cost.at(level) && value <= def.max_cost.at(level) {
                results.push((def.name.clone(), level));
                break;
            }
        }
    }
    results
}

/// `WeightedRandom.getRandomItem`.
fn weighted_pick(
    registry: &EnchantmentRegistry,
    random: &mut JavaRandom,
    options: &[(String, i32)],
) -> Option<(String, i32)> {
    let weight = |name: &str| registry.get(name).map_or(0, |def| def.weight);
    let total: i32 = options.iter().map(|(name, _)| weight(name)).sum();
    if total <= 0 {
        return None;
    }
    let mut roll = random.next_int_bounded(total);
    for option in options {
        roll -= weight(&option.0);
        if roll < 0 {
            return Some(option.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_random_matches_the_jdk() {
        // new Random(42): nextInt() = -1170105035, nextInt(10) = 0, nextFloat ≈ 0.7275637.
        let mut random = JavaRandom::new(42);
        assert_eq!(random.next_int(), -1170105035);
        let mut random = JavaRandom::new(42);
        assert_eq!(random.next_int_bounded(10), 0);
        let mut random = JavaRandom::new(42);
        assert!((random.next_float() - 0.727_563_7).abs() < 1e-6);
    }

    fn registry() -> EnchantmentRegistry {
        let pick = mc_registry::domain::item_registry::item_id("diamond_pickaxe").unwrap();
        let def = |name: &str, max_level, exclusive: Vec<&str>| EnchantmentDef {
            name: name.to_owned(),
            max_level,
            weight: 10,
            anvil_cost: 1,
            min_cost: Cost {
                base: 1,
                per_level: 10,
            },
            max_cost: Cost {
                base: 51,
                per_level: 10,
            },
            supported: Ingredient::new(vec![pick]),
            primary: None,
            exclusive: exclusive.into_iter().map(str::to_owned).collect(),
        };
        EnchantmentRegistry {
            defs: vec![
                def("minecraft:efficiency", 5, vec![]),
                def("minecraft:fortune", 3, vec!["minecraft:silk_touch"]),
                def("minecraft:silk_touch", 1, vec!["minecraft:fortune"]),
            ],
            in_table: vec![
                "minecraft:efficiency".into(),
                "minecraft:fortune".into(),
                "minecraft:silk_touch".into(),
            ],
            curses: Vec::new(),
        }
    }

    #[test]
    fn the_table_never_mixes_exclusive_enchantments() {
        let registry = registry();
        assert!(!registry.compatible("minecraft:fortune", "minecraft:silk_touch"));
        assert!(registry.compatible("minecraft:fortune", "minecraft:efficiency"));
        let pick =
            ItemStack::one(mc_registry::domain::item_registry::item_id("diamond_pickaxe").unwrap());
        for seed in 0..200 {
            let mut random = JavaRandom::new(seed);
            let chosen = select_enchantments(&registry, &mut random, pick, 30);
            assert!(!chosen.is_empty());
            let names: Vec<&str> = chosen.iter().map(|(name, _)| name.as_str()).collect();
            assert!(
                !(names.contains(&"minecraft:fortune") && names.contains(&"minecraft:silk_touch"))
            );
        }
        let mut random = JavaRandom::new(1);
        assert!(select_enchantments(&registry, &mut random, ItemStack::one(1), 30).is_empty());
    }
}
