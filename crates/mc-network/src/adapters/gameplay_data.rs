//! Carga del data pack de lo que usan los contenedores y la progresión: tags de
//! objeto, recetas, encantamientos y estados de bloque (`blocks.json`).
//!
//! Un archivo que no se entiende se apunta en `errors` y se salta: el servidor
//! arranca igual con el resto.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use mc_registry::domain::item_registry::item_id;
use serde_json::Value;

use crate::domain::block_states::{BlockStateRegistry, StateInfo};
use crate::domain::components::{
    full_name, Component, ComponentsRef, DataComponentPatch, PotionContents,
};
use crate::domain::crafting::{CookingKind, Ingredient, Recipe, RecipeEntry, Recipes, Template};
use crate::domain::enchanting::{Cost, EnchantmentDef, EnchantmentRegistry};

/// Efectos de estado de 26.3 en orden de registro (`MobEffects.java`).
const MOB_EFFECTS: &[&str] = &[
    "speed",
    "slowness",
    "haste",
    "mining_fatigue",
    "strength",
    "instant_health",
    "instant_damage",
    "jump_boost",
    "nausea",
    "regeneration",
    "resistance",
    "fire_resistance",
    "water_breathing",
    "invisibility",
    "blindness",
    "night_vision",
    "hunger",
    "weakness",
    "poison",
    "wither",
    "health_boost",
    "absorption",
    "saturation",
    "glowing",
    "levitation",
    "luck",
    "unluck",
    "slow_falling",
    "conduit_power",
    "dolphins_grace",
    "bad_omen",
    "hero_of_the_village",
    "darkness",
    "trial_omen",
    "raid_omen",
    "wind_charged",
    "weaving",
    "oozing",
    "infested",
    "breath_of_the_nautilus",
];

/// Lo que se carga, junto con lo que no se pudo leer.
#[derive(Debug, Default)]
pub struct LoadedGameplay {
    pub item_tags: HashMap<String, Vec<i32>>,
    pub recipes: Recipes,
    pub enchantments: EnchantmentRegistry,
    pub block_states: BlockStateRegistry,
    pub errors: Vec<String>,
}

pub fn load(data_root: &Path) -> LoadedGameplay {
    let mut loaded = LoadedGameplay::default();
    let raw_item_tags = read_tags(&data_root.join("tags").join("item"), &mut loaded.errors);
    loaded.item_tags = resolve_tags(&raw_item_tags, item_id);
    let raw_enchantment_tags = read_tags(
        &data_root.join("tags").join("enchantment"),
        &mut loaded.errors,
    );
    let enchantment_tags = resolve_names(&raw_enchantment_tags);
    loaded.recipes = load_recipes(
        &data_root.join("recipe"),
        &loaded.item_tags,
        &mut loaded.errors,
    );
    loaded.recipes.item_tags = loaded.item_tags.clone();
    loaded.enchantments = load_enchantments(
        &data_root.join("enchantment"),
        &loaded.item_tags,
        &enchantment_tags,
        &mut loaded.errors,
    );
    match fs::read_to_string(data_root.join("blocks.json")) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(json) => {
                loaded.block_states = block_states(&json);
                loaded.block_states.finish();
            }
            Err(error) => loaded.errors.push(format!("blocks.json: {error}")),
        },
        Err(error) => loaded.errors.push(format!("blocks.json: {error}")),
    }
    loaded
}

fn json_files(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    for path in entries {
        let Some(stem) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_owned();
            json_files(&path, &format!("{prefix}{name}/"), out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            out.push((format!("{prefix}{stem}"), path));
        }
    }
}

/// Tags sin resolver: nombre completo → valores tal cual (con `#` las referencias).
fn read_tags(dir: &Path, errors: &mut Vec<String>) -> HashMap<String, Vec<String>> {
    let mut files = Vec::new();
    json_files(dir, "", &mut files);
    let mut tags = HashMap::new();
    for (name, path) in files {
        let value = match fs::read_to_string(&path).map(|text| serde_json::from_str::<Value>(&text))
        {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                errors.push(format!("{}: {error}", path.display()));
                continue;
            }
            Err(error) => {
                errors.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        let values = value["values"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(|entry| entry.as_str().or_else(|| entry["id"].as_str()))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        tags.insert(format!("minecraft:{name}"), values);
    }
    tags
}

fn resolve_tags(
    raw: &HashMap<String, Vec<String>>,
    id: impl Fn(&str) -> Option<i32>,
) -> HashMap<String, Vec<i32>> {
    fn walk(
        raw: &HashMap<String, Vec<String>>,
        name: &str,
        id: &dyn Fn(&str) -> Option<i32>,
        depth: usize,
        out: &mut Vec<i32>,
    ) {
        if depth > 32 {
            return;
        }
        for value in raw.get(name).into_iter().flatten() {
            if let Some(reference) = value.strip_prefix('#') {
                walk(raw, reference, id, depth + 1, out);
            } else if let Some(found) = id(value) {
                out.push(found);
            }
        }
    }
    raw.keys()
        .map(|name| {
            let mut ids = Vec::new();
            walk(raw, name, &id, 0, &mut ids);
            ids.sort_unstable();
            ids.dedup();
            (name.clone(), ids)
        })
        .collect()
}

/// Tags de nombres (encantamientos), resueltos en su orden y sin repetir.
fn resolve_names(raw: &HashMap<String, Vec<String>>) -> HashMap<String, Vec<String>> {
    fn walk(raw: &HashMap<String, Vec<String>>, name: &str, depth: usize, out: &mut Vec<String>) {
        if depth > 32 {
            return;
        }
        for value in raw.get(name).into_iter().flatten() {
            if let Some(reference) = value.strip_prefix('#') {
                walk(raw, reference, depth + 1, out);
            } else if !out.contains(value) {
                out.push(value.clone());
            }
        }
    }
    raw.keys()
        .map(|name| {
            let mut names = Vec::new();
            walk(raw, name, 0, &mut names);
            (name.clone(), names)
        })
        .collect()
}

/// Un ingrediente: `"minecraft:x"`, `"#minecraft:tag"` o una lista de ellos.
fn ingredient(value: &Value, tags: &HashMap<String, Vec<i32>>) -> Option<Ingredient> {
    let mut items = Vec::new();
    let mut add = |entry: &str| -> Option<()> {
        if let Some(tag) = entry.strip_prefix('#') {
            items.extend(tags.get(&full_name(tag))?.iter().copied());
        } else {
            items.push(item_id(entry)?);
        }
        Some(())
    };
    match value {
        Value::String(entry) => add(entry)?,
        Value::Array(entries) => {
            for entry in entries {
                add(entry.as_str()?)?;
            }
        }
        Value::Object(object) => {
            add(object.get("item").or_else(|| object.get("tag"))?.as_str()?)?
        }
        _ => return None,
    }
    let ingredient = Ingredient::new(items);
    (!ingredient.is_empty()).then_some(ingredient)
}

/// El objeto resultado, con los componentes que se entienden.
fn template(value: &Value, errors: &mut Vec<String>, recipe: &str) -> Option<Template> {
    let id = value["id"].as_str()?;
    let item = item_id(id)?;
    let count = value["count"].as_i64().unwrap_or(1) as i32;
    let mut patch = DataComponentPatch::new();
    if let Some(components) = value["components"].as_object() {
        for (key, component) in components {
            match key.as_str() {
                "minecraft:suspicious_stew_effects" => {
                    let mut bytes = Vec::new();
                    let entries = component.as_array().cloned().unwrap_or_default();
                    write_varint(&mut bytes, entries.len() as i32);
                    for entry in entries {
                        let effect = entry["id"].as_str().unwrap_or("");
                        let effect = effect.strip_prefix("minecraft:").unwrap_or(effect);
                        let Some(index) = MOB_EFFECTS.iter().position(|name| *name == effect)
                        else {
                            errors.push(format!("{recipe}: efecto desconocido {effect}"));
                            return None;
                        };
                        write_varint(&mut bytes, index as i32);
                        write_varint(&mut bytes, entry["duration"].as_i64().unwrap_or(160) as i32);
                    }
                    patch.set(Component::Raw { type_id: 55, bytes });
                }
                "minecraft:potion_contents" => {
                    let potion = component
                        .as_str()
                        .or_else(|| component["potion"].as_str())
                        .map(full_name);
                    patch.set(Component::PotionContents(PotionContents {
                        potion,
                        custom_color: component["custom_color"].as_i64().map(|color| color as i32),
                    }));
                }
                other => errors.push(format!(
                    "{recipe}: componente de resultado sin portar {other}"
                )),
            }
        }
    }
    Some(Template {
        item_id: item,
        count,
        components: ComponentsRef::intern(patch),
    })
}

fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut remaining = value as u32;
    loop {
        if remaining & !0x7f == 0 {
            out.push(remaining as u8);
            return;
        }
        out.push((remaining & 0x7f) as u8 | 0x80);
        remaining >>= 7;
    }
}
include!("gameplay_data/recipe_to_vanilla_enchantments_load_with.rs");
