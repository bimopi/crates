//! Lo que comparten todas las sesiones para la fase 6: recetas, encantamientos,
//! estados de bloque, logros, las entidades de bloque del mundo y el guardado del
//! progreso de cada jugador (`player-progress/<nombre>.txt`, un archivo nuevo: no
//! cambia `players.txt`).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use mc_progress::adapters::data_pack::{self as advancement_pack, ItemLookup};
use mc_progress::application::ProgressService;
use mc_progress::domain::PlayerProgress;

use crate::adapters::{atomic_file, gameplay_data};
use crate::domain::block_states::BlockStateRegistry;
use crate::domain::components::enchantment_ids::set_enchantment_registry;
use crate::domain::components::text_format;
use crate::domain::containers::block_entities::BlockEntities;
use crate::domain::containers::experience::Experience;
use crate::domain::crafting::Recipes;
use crate::domain::dimensions::Dimension;
use crate::domain::enchanting::EnchantmentRegistry;
use crate::domain::{BlockCoord, ItemStack, RegistryCatalog};
use crate::ports::ContainerLoot;

/// Tamaño del cofre de ender.
pub const ENDER_CHEST_SIZE: usize = 27;

/// Lo que se guarda de cada jugador además de `players.txt`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlayerExtras {
    pub progress: PlayerProgress,
    pub ender_chest: Vec<ItemStack>,
    pub experience: Experience,
    /// Semilla de la mesa de encantamientos (`Player.enchantmentSeed`).
    pub enchant_seed: i32,
}

impl PlayerExtras {
    pub fn new(seed: i32) -> Self {
        Self {
            ender_chest: vec![ItemStack::empty(); ENDER_CHEST_SIZE],
            enchant_seed: seed,
            ..Self::default()
        }
    }

    pub fn to_text(&self) -> String {
        let mut text = String::from("#progress1\n");
        text.push_str(&format!(
            "xp {} {} {} {}\n",
            self.experience.level,
            self.experience.progress,
            self.experience.total,
            self.enchant_seed
        ));
        text.push_str(&format!(
            "ender {}\n",
            text_format::encode_items(&self.ender_chest)
        ));
        text.push_str(&self.progress.to_text());
        text
    }

    pub fn from_text(text: &str) -> Self {
        let mut extras = Self::new(0);
        extras.progress = PlayerProgress::from_text(text);
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("xp") => {
                    let fields: Vec<&str> = parts.collect();
                    if fields.len() == 4 {
                        extras.experience = Experience {
                            level: fields[0].parse().unwrap_or(0),
                            progress: fields[1].parse().unwrap_or(0.0),
                            total: fields[2].parse().unwrap_or(0),
                        };
                        extras.enchant_seed = fields[3].parse().unwrap_or(0);
                    }
                }
                Some("ender") => {
                    for (slot, stack) in text_format::decode_items(parts.next().unwrap_or(""))
                        .into_iter()
                        .enumerate()
                    {
                        if slot < ENDER_CHEST_SIZE {
                            extras.ender_chest[slot] = stack;
                        }
                    }
                }
                _ => {}
            }
        }
        extras
    }
}

pub struct Gameplay {
    pub recipes: Recipes,
    pub enchantments: EnchantmentRegistry,
    pub blocks: BlockStateRegistry,
    pub advancements: ProgressService,
    pub block_entities: Mutex<BlockEntities>,
    /// Composteros que llegaron al nivel 7 y pasan a 8 al cabo de 20 tics.
    /// La dimensión evita que uno del Nether cambie el bloque del overworld.
    pub composting: Mutex<Vec<(Dimension, BlockCoord, i32)>>,
    /// Botín de cofres (tablas `chests/*`), si el servidor lo da.
    pub chest_loot: Option<Box<dyn ContainerLoot>>,
    /// Lo que no se pudo cargar del data pack.
    pub errors: Vec<String>,
    block_entities_path: Option<PathBuf>,
    progress_dir: Option<PathBuf>,
    extras: Mutex<HashMap<String, PlayerExtras>>,
}

impl Gameplay {
    /// Sin datos: el juego sigue como antes (sin recetas ni logros).
    pub fn empty() -> Self {
        Self {
            recipes: Recipes::default(),
            enchantments: EnchantmentRegistry::default(),
            blocks: BlockStateRegistry::default(),
            advancements: ProgressService::default(),
            block_entities: Mutex::new(BlockEntities::default()),
            composting: Mutex::new(Vec::new()),
            chest_loot: None,
            errors: Vec::new(),
            block_entities_path: None,
            progress_dir: None,
            extras: Mutex::new(HashMap::new()),
        }
    }

    /// Carga el data pack y, si se dan rutas, las entidades de bloque guardadas.
    pub fn load(
        data_root: &Path,
        catalog: &RegistryCatalog,
        block_entities_path: Option<PathBuf>,
        progress_dir: Option<PathBuf>,
    ) -> Self {
        if let Some(registry) = catalog
            .registries
            .iter()
            .find(|registry| registry.key == "minecraft:enchantment")
        {
            set_enchantment_registry(registry.entry_ids.clone());
        }
        let loaded = gameplay_data::load(data_root);
        let lookup_id = |name: &str| mc_registry::domain::item_registry::item_id(name);
        let lookup = ItemLookup {
            item_id: &lookup_id,
            item_tags: &loaded.item_tags,
        };
        let (defs, advancement_errors) = advancement_pack::load(data_root, &lookup);
        let mut errors = loaded.errors;
        errors.extend(advancement_errors);
        let block_entities = block_entities_path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| BlockEntities::parse(&text))
            .unwrap_or_default();
        Self {
            recipes: loaded.recipes,
            enchantments: loaded.enchantments,
            blocks: loaded.block_states,
            advancements: ProgressService::new(defs),
            block_entities: Mutex::new(block_entities),
            composting: Mutex::new(Vec::new()),
            chest_loot: None,
            errors,
            block_entities_path,
            progress_dir,
            extras: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_chest_loot(mut self, loot: Box<dyn ContainerLoot>) -> Self {
        self.chest_loot = Some(loot);
        self
    }

    /// Guarda las entidades de bloque si cambiaron.
    pub fn save_block_entities(&self) {
        let Some(path) = &self.block_entities_path else {
            return;
        };
        let text = {
            let mut entities = self
                .block_entities
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !entities.take_dirty() {
                return;
            }
            entities.render()
        };
        if let Err(error) = atomic_file::write(path, &text) {
            eprintln!("no se pudieron guardar las entidades de bloque: {error}");
        }
    }

    fn progress_path(&self, name: &str) -> Option<PathBuf> {
        // Los nombres de jugador ya están validados (letras, números y `_`).
        self.progress_dir
            .as_ref()
            .map(|dir| dir.join(format!("{name}.txt")))
    }

    pub fn load_player(&self, name: &str, seed: i32) -> PlayerExtras {
        if let Some(extras) = self
            .extras
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
        {
            return extras.clone();
        }
        self.progress_path(name)
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| PlayerExtras::from_text(&text))
            .unwrap_or_else(|| PlayerExtras::new(seed))
    }

    pub fn save_player(&self, name: &str, extras: &PlayerExtras) {
        self.extras
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_owned(), extras.clone());
        let Some(path) = self.progress_path(name) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Err(error) = atomic_file::write(&path, &extras.to_text()) {
            eprintln!("no se pudo guardar el progreso de {name}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extras_round_trip_through_text() {
        let mut extras = PlayerExtras::new(77);
        extras.ender_chest[3] = ItemStack::new(1, 12).with_damage(0);
        extras.experience.add_points(30);
        extras.progress.recipes.add(&["minecraft:torch".to_owned()]);
        extras.progress.stats.add_custom("jump", 4);
        extras.progress.stats.take_dirty();
        assert_eq!(PlayerExtras::from_text(&extras.to_text()), extras);
    }
}
