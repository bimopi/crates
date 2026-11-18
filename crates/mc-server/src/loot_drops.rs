//! Adaptador entre las tablas de botín (`mc-loot`) y el puerto `BlockDrops` de la red.
//!
//! Traduce el estado de bloque (id de red) a nombre y propiedades con `blocks.json`,
//! el objeto de la mano a su nombre con el registro de objetos (`mc-registry`) y las
//! pilas resultantes de nuevo a ids de red.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;

use mc_loot::adapters::{load, JavaRandom};
use mc_loot::application::LootTables;
use mc_loot::domain::{BlockSnapshot, LootContext, ToolSnapshot};
use mc_loot::ports::WorldView;
use mc_network::domain::ItemStack;
use mc_network::ports::{BlockBreak, BlockDrops};
use mc_registry::domain::item_registry;
use serde_json::Value;

const BLOCK_TABLE_PREFIX: &str = "minecraft:blocks/";

/// Bloque de un estado y la tabla que le toca.
struct StateInfo {
    block: BlockSnapshot,
    /// `None`: el bloque no suelta nada (aire, fluidos, portales...).
    table: Option<String>,
}

pub struct LootBlockDrops {
    pub(crate) tables: LootTables,
    states: HashMap<i32, StateInfo>,
    pub(crate) random: Mutex<JavaRandom>,
}

/// Resumen de la carga, para el registro de arranque.
pub struct LootSummary {
    pub tables: usize,
    pub block_states: usize,
    pub errors: Vec<String>,
}

impl LootBlockDrops {
    /// Carga `loot_table`, `predicate`, tags y `blocks.json` de `data_root`.
    pub fn load(data_root: &Path) -> io::Result<(Self, LootSummary)> {
        let report = load(data_root)?;
        let states = load_states(&data_root.join("blocks.json"), &report.tables)?;
        let summary = LootSummary {
            tables: report.tables.len(),
            block_states: states.len(),
            errors: report.errors,
        };
        Ok((
            Self {
                tables: report.tables,
                states,
                random: Mutex::new(JavaRandom::from_time()),
            },
            summary,
        ))
    }
}

/// Lee `blocks.json` (nombre, propiedades e id de cada estado) y decide la tabla:
/// la del propio bloque o, para las variantes de pared, la del bloque de pie
/// (`overrideLootTable(standingBlock.getLootTable())` en vanilla).
fn load_states(path: &Path, tables: &LootTables) -> io::Result<HashMap<i32, StateInfo>> {
    let text = fs::read_to_string(path)?;
    let root: Value = serde_json::from_str(&text)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let blocks = root
        .as_object()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "blocks.json no es un objeto"))?;
    let mut states = HashMap::new();
    for (name, block) in blocks {
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        let own = format!("{BLOCK_TABLE_PREFIX}{bare}");
        let standing = format!("{BLOCK_TABLE_PREFIX}{}", bare.replacen("wall_", "", 1));
        let table = if tables.contains(&own) {
            Some(own)
        } else if tables.contains(&standing) {
            Some(standing)
        } else {
            None
        };
        for state in block
            .get("states")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = state.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let properties = state
                .get("properties")
                .and_then(Value::as_object)
                .map(|properties| {
                    properties
                        .iter()
                        .map(|(key, value)| {
                            (key.clone(), value.as_str().unwrap_or_default().to_owned())
                        })
                        .collect()
                })
                .unwrap_or_default();
            states.insert(
                id as i32,
                StateInfo {
                    block: BlockSnapshot {
                        name: name.clone(),
                        properties,
                    },
                    table: table.clone(),
                },
            );
        }
    }
    Ok(states)
}

/// Vecinos del bloque roto, traducidos de id de estado a bloque.
struct Neighbours<'a> {
    states: &'a HashMap<i32, StateInfo>,
    lookup: &'a dyn Fn(i32, i32, i32) -> i32,
}

impl WorldView for Neighbours<'_> {
    fn block_at_offset(&self, dx: i32, dy: i32, dz: i32) -> Option<BlockSnapshot> {
        self.states
            .get(&(self.lookup)(dx, dy, dz))
            .map(|info| info.block.clone())
    }
}

impl BlockDrops for LootBlockDrops {
    fn experience(&self, state: i32, _held_item: Option<i32>) -> i32 {
        let Some(info) = self.states.get(&state) else {
            return 0;
        };
        let Some((min, max)) = crate::entity_loot::ore_experience(&info.block.name) else {
            return 0;
        };
        let mut random = self.random.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        min + mc_loot::ports::LootRandom::next_int(&mut *random, max - min + 1)
    }

    fn drops(&self, event: &BlockBreak) -> Option<Vec<ItemStack>> {
        let tool = event
            .held_item
            .and_then(item_registry::item_name)
            .map(|name| ToolSnapshot::plain(format!("minecraft:{name}")));
        self.drops_for(event, tool)
    }

    /// Con los encantamientos de la herramienta: toque de seda, fortuna...
    fn drops_with_tool(&self, event: &BlockBreak, tool: ItemStack) -> Option<Vec<ItemStack>> {
        if tool.is_empty() {
            return self.drops(event);
        }
        let tool = item_registry::item_name(tool.item_id).map(|name| ToolSnapshot {
            item: format!("minecraft:{name}"),
            enchantments: tool.enchantments().0,
        });
        self.drops_for(event, tool)
    }
}

impl LootBlockDrops {
    fn drops_for(&self, event: &BlockBreak, tool: Option<ToolSnapshot>) -> Option<Vec<ItemStack>> {
        let info = self.states.get(&event.state)?;
        let Some(table) = &info.table else {
            return Some(Vec::new());
        };
        let world = Neighbours {
            states: &self.states,
            lookup: event.neighbour,
        };
        let context = LootContext {
            tool: tool.as_ref(),
            block: Some(&info.block),
            explosion_radius: event.explosion_radius,
            has_entity: event.by_entity,
            world: Some(&world),
            luck: 0.0,
            ..LootContext::default()
        };
        let stacks = {
            let mut random = self
                .random
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.tables.roll(table, &context, &mut *random)?
        };
        Some(
            stacks
                .into_iter()
                .filter_map(|stack| {
                    item_registry::item_id(&stack.item).map(|item_id| ItemStack::new(item_id, stack.count))
                })
                .collect(),
        )
    }

    /// Tira una tabla de cofre (`chests/*`) con su semilla y reparte el botín en
    /// casillas al azar, como `LootTable.fill` (sin partir las pilas).
    pub fn fill_container(&self, table: &str, seed: i64, size: usize) -> Option<Vec<ItemStack>> {
        let context = LootContext {
            has_entity: true,
            ..LootContext::default()
        };
        let mut random = JavaRandom::new(seed);
        let stacks = self.tables.roll(table, &context, &mut random)?;
        let mut free: Vec<usize> = (0..size).collect();
        let mut items = vec![ItemStack::empty(); size];
        for stack in stacks {
            let Some(item_id) = item_registry::item_id(&stack.item) else {
                continue;
            };
            if free.is_empty() {
                break;
            }
            let pick = (mc_loot::ports::LootRandom::next_int(&mut random, free.len() as i32).max(0) as usize)
                .min(free.len() - 1);
            let slot = free.swap_remove(pick);
            items[slot] = ItemStack::new(item_id, stack.count);
        }
        Some(items)
    }
}

/// El botín de cofres para la red, sobre las mismas tablas del botín de bloques.
pub struct ChestLoot(pub std::sync::Arc<LootBlockDrops>);

impl mc_network::ports::ContainerLoot for ChestLoot {
    fn fill(&self, table: &str, seed: i64, size: usize) -> Option<Vec<ItemStack>> {
        self.0.fill_container(table, seed, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn drops() -> Option<LootBlockDrops> {
        let root =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../original/src/data/minecraft");
        root.is_dir()
            .then(|| LootBlockDrops::load(&root).expect("carga").0)
    }

    fn break_with(drops: &LootBlockDrops, state: i32, held_item: Option<i32>) -> Vec<ItemStack> {
        let air = |_: i32, _: i32, _: i32| 0;
        drops
            .drops(&BlockBreak {
                state,
                held_item,
                explosion_radius: None,
                by_entity: true,
                neighbour: &air,
            })
            .expect("estado conocido")
    }

    fn state_of(drops: &LootBlockDrops, name: &str) -> i32 {
        *drops
            .states
            .iter()
            .filter(|(_, info)| info.block.name == format!("minecraft:{name}"))
            .map(|(id, _)| id)
            .min()
            .unwrap()
    }

    #[test]
    fn stone_drops_cobblestone_and_ores_drop_their_material() {
        let Some(drops) = drops() else { return };
        let pickaxe = item_registry::item_id("iron_pickaxe");
        let cobblestone = item_registry::item_id("cobblestone").unwrap();
        let diamond = item_registry::item_id("diamond").unwrap();
        assert_eq!(
            break_with(&drops, state_of(&drops, "stone"), pickaxe),
            vec![ItemStack::one(cobblestone)]
        );
        assert_eq!(
            break_with(&drops, state_of(&drops, "diamond_ore"), pickaxe),
            vec![ItemStack::one(diamond)]
        );
    }

    #[test]
    fn wall_variants_use_the_standing_table_and_fluids_drop_nothing() {
        let Some(drops) = drops() else { return };
        let torch = item_registry::item_id("torch").unwrap();
        assert_eq!(
            break_with(&drops, state_of(&drops, "wall_torch"), None),
            vec![ItemStack::one(torch)]
        );
        assert!(break_with(&drops, state_of(&drops, "water"), None).is_empty());
    }
}
