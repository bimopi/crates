//! Tirar tablas de botín: el recorrido de `LootTable`, `LootPool` y las entradas
//! compuestas de vanilla, con el mismo orden de consumo de aleatoriedad.

use std::collections::HashMap;

use crate::domain::modifier::apply_all;
use crate::domain::{Entry, EntryKind, LootContext, LootPool, LootStack, LootTable, Modifier};
use crate::ports::LootRandom;

/// Profundidad máxima de tablas que se llaman entre sí. Vanilla rechaza los ciclos al
/// validar el data pack; aquí se cortan también en ejecución para que un data pack de
/// usuario mal hecho no tumbe el servidor con un desbordamiento de pila.
const MAX_REFERENCE_DEPTH: usize = 32;

/// Tamaño máximo de pila que se entrega. El servidor aún no conoce el máximo por
/// objeto (componente `max_stack_size`), así que se usa el de casi todos.
pub const MAX_STACK_SIZE: i32 = 64;

/// Todas las tablas cargadas, por id (`minecraft:blocks/stone`).
#[derive(Debug, Default, Clone)]
pub struct LootTables {
    tables: HashMap<String, LootTable>,
}

/// Entrada ya expandida que puede salir en una tirada.
enum Candidate<'t> {
    Item(&'t str, &'t [Modifier]),
    AllOf(&'t [String], &'t [Modifier]),
    Reference(&'t str, &'t [Modifier]),
    Nothing,
}

impl LootTables {
    pub fn new(tables: HashMap<String, LootTable>) -> Self {
        Self { tables }
    }

    pub fn get(&self, id: &str) -> Option<&LootTable> {
        self.tables.get(id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.tables.contains_key(id)
    }

    pub fn len(&self) -> usize {
        self.tables.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.tables.keys().map(String::as_str)
    }

    /// Tira la tabla y devuelve las pilas, partidas a `MAX_STACK_SIZE` y sin vacías.
    /// `None` si la tabla no existe.
    pub fn roll(
        &self,
        id: &str,
        context: &LootContext,
        random: &mut dyn LootRandom,
    ) -> Option<Vec<LootStack>> {
        let table = self.tables.get(id)?;
        let mut raw = Vec::new();
        self.roll_table(table, context, random, &[], 0, &mut raw);
        Some(split_stacks(raw))
    }

    fn roll_table(
        &self,
        table: &LootTable,
        context: &LootContext,
        random: &mut dyn LootRandom,
        outer: &[&[Modifier]],
        depth: usize,
        out: &mut Vec<LootStack>,
    ) {
        let mut chain: Vec<&[Modifier]> = Vec::with_capacity(outer.len() + 2);
        for pool in &table.pools {
            chain.clear();
            chain.push(&pool.modifiers);
            chain.push(&table.modifiers);
            chain.extend_from_slice(outer);
            self.roll_pool(pool, context, random, &chain, depth, out);
        }
    }

    fn roll_pool(
        &self,
        pool: &LootPool,
        context: &LootContext,
        random: &mut dyn LootRandom,
        chain: &[&[Modifier]],
        depth: usize,
        out: &mut Vec<LootStack>,
    ) {
        if let Some(condition) = &pool.condition {
            if !condition.test(context, random) {
                return;
            }
        }
        let rolls =
            pool.rolls.int(random) + (pool.bonus_rolls.float(random) * context.luck).floor() as i32;
        for _ in 0..rolls {
            self.roll_once(pool, context, random, chain, depth, out);
        }
    }

    /// `LootPool.addRandomItem`: expande las entradas y elige una por peso.
    fn roll_once(
        &self,
        pool: &LootPool,
        context: &LootContext,
        random: &mut dyn LootRandom,
        chain: &[&[Modifier]],
        depth: usize,
        out: &mut Vec<LootStack>,
    ) {
        let mut candidates: Vec<(Candidate, i32)> = Vec::new();
        for entry in &pool.entries {
            expand(entry, context, random, &mut candidates);
        }
        candidates.retain(|(_, weight)| *weight > 0);
        let total: i32 = candidates.iter().map(|(_, weight)| weight).sum();
        if total == 0 || candidates.is_empty() {
            return;
        }
        let chosen = if candidates.len() == 1 {
            0
        } else {
            let mut index = random.next_int(total);
            let mut chosen = candidates.len() - 1;
            for (position, (_, weight)) in candidates.iter().enumerate() {
                index -= weight;
                if index < 0 {
                    chosen = position;
                    break;
                }
            }
            chosen
        };
        let (candidate, _) = candidates.swap_remove(chosen);
        self.create(candidate, context, random, chain, depth, out);
    }

    fn create(
        &self,
        candidate: Candidate,
        context: &LootContext,
        random: &mut dyn LootRandom,
        chain: &[&[Modifier]],
        depth: usize,
        out: &mut Vec<LootStack>,
    ) {
        match candidate {
            Candidate::Item(name, modifiers) => {
                emit(
                    LootStack::new(name, 1),
                    modifiers,
                    chain,
                    context,
                    random,
                    out,
                );
            }
            Candidate::AllOf(items, modifiers) => {
                for item in items {
                    emit(
                        LootStack::new(item.clone(), 1),
                        modifiers,
                        chain,
                        context,
                        random,
                        out,
                    );
                }
            }
            Candidate::Reference(id, modifiers) => {
                if depth >= MAX_REFERENCE_DEPTH {
                    return;
                }
                let Some(table) = self.tables.get(id) else {
                    return;
                };
                let mut inner: Vec<&[Modifier]> = Vec::with_capacity(chain.len() + 1);
                inner.push(modifiers);
                inner.extend_from_slice(chain);
                self.roll_table(table, context, random, &inner, depth + 1, out);
            }
            Candidate::Nothing => {}
        }
    }
}

/// Peso efectivo con suerte: `max(floor(peso + calidad * suerte), 0)`.
fn weight(weight: i32, quality: i32, luck: f32) -> i32 {
    ((weight as f32 + quality as f32 * luck).floor() as i32).max(0)
}

/// `LootPoolEntryContainer.expand`. Devuelve si la entrada se pudo usar.
fn expand<'t>(
    entry: &'t Entry,
    context: &LootContext,
    random: &mut dyn LootRandom,
    out: &mut Vec<(Candidate<'t>, i32)>,
) -> bool {
    if let Some(condition) = &entry.condition {
        if !condition.test(context, random) {
            return false;
        }
    }
    let luck = context.luck;
    match &entry.kind {
        EntryKind::Item {
            name,
            weight: w,
            quality,
            modifiers,
        } => out.push((Candidate::Item(name, modifiers), weight(*w, *quality, luck))),
        EntryKind::Empty { weight: w, quality } => {
            out.push((Candidate::Nothing, weight(*w, *quality, luck)))
        }
        EntryKind::Tag {
            items,
            expand: true,
            weight: w,
            quality,
            modifiers,
        } => {
            for item in items {
                out.push((Candidate::Item(item, modifiers), weight(*w, *quality, luck)));
            }
        }
        EntryKind::Tag {
            items,
            expand: false,
            weight: w,
            quality,
            modifiers,
        } => out.push((
            Candidate::AllOf(items, modifiers),
            weight(*w, *quality, luck),
        )),
        EntryKind::Reference {
            table,
            weight: w,
            quality,
            modifiers,
        } => out.push((
            Candidate::Reference(table, modifiers),
            weight(*w, *quality, luck),
        )),
        EntryKind::Dynamic { .. } => out.push((Candidate::Nothing, 1)),
        EntryKind::Alternatives(children) => {
            return children
                .iter()
                .any(|child| expand(child, context, random, out));
        }
        EntryKind::Group(children) => {
            for child in children {
                expand(child, context, random, out);
            }
        }
        EntryKind::Sequence(children) => {
            for child in children {
                if !expand(child, context, random, out) {
                    return false;
                }
            }
        }
    }
    true
}

/// Pasa la pila por los modificadores de la entrada y luego por los de fuera
/// (grupo, tabla y, si es una referencia, los de la entrada que la llamó).
fn emit(
    stack: LootStack,
    entry_modifiers: &[Modifier],
    chain: &[&[Modifier]],
    context: &LootContext,
    random: &mut dyn LootRandom,
    out: &mut Vec<LootStack>,
) {
    let mut stack = apply_all(entry_modifiers, stack, context, random);
    for modifiers in chain {
        stack = apply_all(modifiers, stack, context, random);
    }
    out.push(stack);
}

/// `LootTable.createStackSplitter`, y sin las pilas vacías que vanilla descarta al soltar.
fn split_stacks(raw: Vec<LootStack>) -> Vec<LootStack> {
    let mut out = Vec::with_capacity(raw.len());
    for stack in raw {
        let mut remaining = stack.count;
        while remaining > 0 {
            let count = remaining.min(MAX_STACK_SIZE);
            out.push(LootStack::new(stack.item.clone(), count));
            remaining -= count;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::JavaRandom;
    use crate::domain::{Condition, ModifierKind, NumberProvider};

    fn item(name: &str) -> Entry {
        Entry::new(EntryKind::Item {
            name: name.into(),
            weight: 1,
            quality: 0,
            modifiers: Vec::new(),
        })
    }

    fn pool(entries: Vec<Entry>) -> LootPool {
        LootPool {
            condition: None,
            entries,
            modifiers: Vec::new(),
            rolls: NumberProvider::ONE,
            bonus_rolls: NumberProvider::Constant(0.0),
        }
    }

    fn tables(pairs: Vec<(&str, LootTable)>) -> LootTables {
        LootTables::new(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    #[test]
    fn alternatives_take_the_first_child_that_expands() {
        let mut failing = item("minecraft:diamond_ore");
        failing.condition = Some(Condition::Unsupported("never".into()));
        let table = LootTable {
            pools: vec![pool(vec![Entry::new(EntryKind::Alternatives(vec![
                failing,
                item("minecraft:diamond"),
                item("minecraft:dirt"),
            ]))])],
            modifiers: Vec::new(),
        };
        let tables = tables(vec![("t", table)]);
        let mut random = JavaRandom::new(1);
        let drops = tables
            .roll("t", &LootContext::default(), &mut random)
            .unwrap();
        assert_eq!(drops, vec![LootStack::new("minecraft:diamond", 1)]);
    }

    #[test]
    fn big_counts_are_split_into_stacks() {
        let mut entry = item("minecraft:cobblestone");
        if let EntryKind::Item { modifiers, .. } = &mut entry.kind {
            modifiers.push(Modifier::new(ModifierKind::SetCount {
                count: NumberProvider::Constant(130.0),
                add: false,
            }));
        }
        let table = LootTable {
            pools: vec![pool(vec![entry])],
            modifiers: Vec::new(),
        };
        let tables = tables(vec![("t", table)]);
        let mut random = JavaRandom::new(1);
        let drops = tables
            .roll("t", &LootContext::default(), &mut random)
            .unwrap();
        let counts: Vec<i32> = drops.iter().map(|stack| stack.count).collect();
        assert_eq!(counts, vec![64, 64, 2]);
    }

    #[test]
    fn a_reference_cycle_stops_instead_of_overflowing() {
        let reference = Entry::new(EntryKind::Reference {
            table: "a".into(),
            weight: 1,
            quality: 0,
            modifiers: Vec::new(),
        });
        let table = LootTable {
            pools: vec![pool(vec![reference]), pool(vec![item("minecraft:stick")])],
            modifiers: Vec::new(),
        };
        let tables = tables(vec![("a", table)]);
        let mut random = JavaRandom::new(1);
        let drops = tables
            .roll("a", &LootContext::default(), &mut random)
            .unwrap();
        assert_eq!(drops.len(), MAX_REFERENCE_DEPTH + 1);
    }

    #[test]
    fn weights_pick_proportionally() {
        let mut heavy = item("minecraft:a");
        if let EntryKind::Item { weight, .. } = &mut heavy.kind {
            *weight = 3;
        }
        let table = LootTable {
            pools: vec![pool(vec![heavy, item("minecraft:b")])],
            modifiers: Vec::new(),
        };
        let tables = tables(vec![("t", table)]);
        let mut random = JavaRandom::new(11);
        let hits = (0..4000)
            .filter(|_| {
                tables
                    .roll("t", &LootContext::default(), &mut random)
                    .unwrap()[0]
                    .item
                    == "minecraft:a"
            })
            .count();
        assert!((2800..3200).contains(&hits), "aprox. 3/4: {hits}");
    }

    #[test]
    fn unknown_table_is_none() {
        let mut random = JavaRandom::new(1);
        assert!(LootTables::default()
            .roll("x", &LootContext::default(), &mut random)
            .is_none());
    }
}
