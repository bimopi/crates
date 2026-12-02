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

fn recipe(
    json: &Value,
    tags: &HashMap<String, Vec<i32>>,
    errors: &mut Vec<String>,
    id: &str,
) -> Option<Recipe> {
    let kind = json["type"]
        .as_str()?
        .strip_prefix("minecraft:")
        .unwrap_or("");
    let ing = |key: &str| ingredient(&json[key], tags);
    let cooking = |kind: CookingKind, errors: &mut Vec<String>| -> Option<Recipe> {
        Some(Recipe::Cooking {
            kind,
            ingredient: ingredient(&json["ingredient"], tags)?,
            result: template(&json["result"], errors, id)?,
            experience: json["experience"].as_f64().unwrap_or(0.0) as f32,
            time: json["cookingtime"]
                .as_i64()
                .map_or(kind.default_time(), |time| time as i32),
        })
    };
    Some(match kind {
        "crafting_shaped" => {
            let pattern: Vec<&str> = json["pattern"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let height = pattern.len();
            let width = pattern.iter().map(|row| row.chars().count()).max()?;
            let mut keys = HashMap::new();
            for (key, value) in json["key"].as_object()? {
                keys.insert(key.chars().next()?, ingredient(value, tags)?);
            }
            let mut cells = Vec::with_capacity(width * height);
            for row in &pattern {
                let chars: Vec<char> = row.chars().collect();
                for x in 0..width {
                    let symbol = chars.get(x).copied().unwrap_or(' ');
                    cells.push(if symbol == ' ' {
                        None
                    } else {
                        Some(keys.get(&symbol)?.clone())
                    });
                }
            }
            Recipe::Shaped {
                width,
                height,
                cells,
                result: template(&json["result"], errors, id)?,
            }
        }
        "crafting_shapeless" => Recipe::Shapeless {
            ingredients: json["ingredients"]
                .as_array()?
                .iter()
                .map(|value| ingredient(value, tags))
                .collect::<Option<Vec<_>>>()?,
            result: template(&json["result"], errors, id)?,
        },
        "crafting_transmute" => {
            let (min, max) = match &json["material_count"] {
                Value::Number(count) => {
                    let count = count.as_i64().unwrap_or(1) as i32;
                    (count, count)
                }
                Value::Object(bounds) => (
                    bounds.get("min").and_then(Value::as_i64).unwrap_or(1) as i32,
                    bounds.get("max").and_then(Value::as_i64).unwrap_or(8) as i32,
                ),
                _ => (1, 1),
            };
            // Sin `id`, el resultado es el mismo objeto de entrada (clonar mapas).
            let result = if json["result"]["id"].is_null() {
                Template {
                    item_id: crate::domain::crafting::SAME_AS_INPUT,
                    count: json["result"]["count"].as_i64().unwrap_or(1) as i32,
                    components: ComponentsRef::EMPTY,
                }
            } else {
                template(&json["result"], errors, id)?
            };
            Recipe::Transmute {
                input: ing("input")?,
                material: ing("material")?,
                min_materials: min,
                max_materials: max,
                add_material_count: json["add_material_count_to_result"]
                    .as_bool()
                    .unwrap_or(false),
                result,
            }
        }
        "crafting_dye" => Recipe::Dye {
            target: ing("target")?,
            dye: ing("dye")?,
            result: template(&json["result"], errors, id)?,
        },
        "crafting_imbue" => Recipe::Imbue {
            source: ing("source")?,
            material: ing("material")?,
            result: template(&json["result"], errors, id)?,
        },
        "crafting_special_repairitem" => Recipe::RepairItem,
        "crafting_decorated_pot" => Recipe::DecoratedPot {
            sides: [ing("back")?, ing("left")?, ing("right")?, ing("front")?],
            result: template(&json["result"], errors, id)?,
        },
        "crafting_special_firework_rocket" => Recipe::FireworkRocket {
            shell: ing("shell")?,
            fuel: ing("fuel")?,
            star: ing("star")?,
            result: template(&json["result"], errors, id)?,
        },
        kind if kind.starts_with("crafting_special_") => Recipe::UnsupportedSpecial,
        "smelting" => cooking(CookingKind::Smelting, errors)?,
        "blasting" => cooking(CookingKind::Blasting, errors)?,
        "smoking" => cooking(CookingKind::Smoking, errors)?,
        "campfire_cooking" => cooking(CookingKind::Campfire, errors)?,
        "stonecutting" => Recipe::Stonecutting {
            ingredient: ing("ingredient")?,
            result: template(&json["result"], errors, id)?,
        },
        "smithing_transform" => Recipe::SmithingTransform {
            template: ing("template")?,
            base: ing("base")?,
            addition: ing("addition")?,
            result: template(&json["result"], errors, id)?,
        },
        "smithing_trim" => Recipe::SmithingTrim {
            template: ing("template")?,
            base: ing("base")?,
            addition: ing("addition")?,
            pattern: json["pattern"].as_str()?.to_owned(),
        },
        "brewing" => {
            let potions = match &json["input"]["potion_contents"]["potions"] {
                Value::String(potion) => Some(vec![full_name(potion)]),
                Value::Array(potions) => Some(
                    potions
                        .iter()
                        .filter_map(Value::as_str)
                        .map(full_name)
                        .collect(),
                ),
                _ => None,
            };
            Recipe::Brewing {
                input: ingredient(&json["input"]["item"], tags)?,
                potions,
                reagent: ingredient(&json["reagent"]["item"], tags)?,
                output: template(&json["output"], errors, id)?,
            }
        }
        _ => return None,
    })
}

fn load_recipes(dir: &Path, tags: &HashMap<String, Vec<i32>>, errors: &mut Vec<String>) -> Recipes {
    let mut files = Vec::new();
    json_files(dir, "", &mut files);
    let mut entries = Vec::with_capacity(files.len());
    for (name, path) in files {
        let id = format!("minecraft:{name}");
        let json = match fs::read_to_string(&path).map(|text| serde_json::from_str::<Value>(&text))
        {
            Ok(Ok(json)) => json,
            _ => {
                errors.push(format!("{id}: no se pudo leer"));
                continue;
            }
        };
        match recipe(&json, tags, errors, &id) {
            Some(recipe) => entries.push(RecipeEntry {
                id,
                group: json["group"].as_str().unwrap_or("").to_owned(),
                category: json["category"].as_str().unwrap_or("misc").to_owned(),
                show_notification: json["show_notification"].as_bool().unwrap_or(true),
                recipe,
            }),
            None => errors.push(format!("{id}: receta no válida o sin portar")),
        }
    }
    Recipes::new(entries)
}

fn cost(value: &Value) -> Cost {
    Cost {
        base: value["base"].as_i64().unwrap_or(0) as i32,
        per_level: value["per_level_above_first"].as_i64().unwrap_or(0) as i32,
    }
}

fn load_enchantments(
    dir: &Path,
    item_tags: &HashMap<String, Vec<i32>>,
    enchantment_tags: &HashMap<String, Vec<String>>,
    errors: &mut Vec<String>,
) -> EnchantmentRegistry {
    let mut files = Vec::new();
    json_files(dir, "", &mut files);
    let mut registry = EnchantmentRegistry::default();
    for (name, path) in files {
        let json = match fs::read_to_string(&path).map(|text| serde_json::from_str::<Value>(&text))
        {
            Ok(Ok(json)) => json,
            _ => {
                errors.push(format!("encantamiento {name}: no se pudo leer"));
                continue;
            }
        };
        let names = |value: &Value| -> Vec<String> {
            match value {
                Value::String(entry) => match entry.strip_prefix('#') {
                    Some(tag) => enchantment_tags
                        .get(&full_name(tag))
                        .cloned()
                        .unwrap_or_default(),
                    None => vec![full_name(entry)],
                },
                Value::Array(entries) => entries
                    .iter()
                    .filter_map(Value::as_str)
                    .map(full_name)
                    .collect(),
                _ => Vec::new(),
            }
        };
        let Some(supported) = ingredient(&json["supported_items"], item_tags) else {
            errors.push(format!(
                "encantamiento {name}: objetos admitidos desconocidos"
            ));
            continue;
        };
        registry.defs.push(EnchantmentDef {
            name: format!("minecraft:{name}"),
            max_level: json["max_level"].as_i64().unwrap_or(1) as i32,
            weight: json["weight"].as_i64().unwrap_or(1) as i32,
            anvil_cost: json["anvil_cost"].as_i64().unwrap_or(1) as i32,
            min_cost: cost(&json["min_cost"]),
            max_cost: cost(&json["max_cost"]),
            supported,
            primary: ingredient(&json["primary_items"], item_tags),
            exclusive: names(&json["exclusive_set"]),
        });
    }
    registry.defs.sort_by(|a, b| a.name.cmp(&b.name));
    registry.in_table = enchantment_tags
        .get("minecraft:in_enchanting_table")
        .cloned()
        .unwrap_or_default();
    registry.curses = enchantment_tags
        .get("minecraft:curse")
        .cloned()
        .unwrap_or_default();
    registry
}

fn block_states(json: &Value) -> BlockStateRegistry {
    let mut registry = BlockStateRegistry::default();
    let Some(blocks) = json.as_object() else {
        return registry;
    };
    for (block, definition) in blocks {
        let order: Vec<String> = definition["properties"]
            .as_object()
            .map(|properties| properties.keys().cloned().collect())
            .unwrap_or_default();
        for state in definition["states"].as_array().into_iter().flatten() {
            let Some(id) = state["id"].as_i64() else {
                continue;
            };
            let properties = order
                .iter()
                .filter_map(|key| {
                    state["properties"][key]
                        .as_str()
                        .map(|value| (key.clone(), value.to_owned()))
                })
                .collect();
            registry.insert(
                id as i32,
                StateInfo {
                    block: block.clone(),
                    properties,
                },
                state["default"].as_bool().unwrap_or(false),
            );
        }
    }
    registry
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::item_stack::ItemStack;

    fn data_root() -> Option<PathBuf> {
        crate::adapters::data_pack::game_data_dir()
    }

    #[test]
    fn every_vanilla_recipe_loads() {
        let Some(root) = data_root() else {
            return;
        };
        let loaded = load(&root);
        let recipe_errors: Vec<&String> = loaded
            .errors
            .iter()
            .filter(|error| error.starts_with("minecraft:"))
            .collect();
        assert!(recipe_errors.is_empty(), "{recipe_errors:#?}");
        assert_eq!(loaded.recipes.len(), 1763 + 279);
        let unsupported = loaded
            .recipes
            .entries
            .iter()
            .filter(|entry| entry.recipe == Recipe::UnsupportedSpecial)
            .count();
        assert!(unsupported <= 25, "{unsupported} especiales sin portar");
    }

    fn id(name: &str) -> i32 {
        item_id(name).unwrap()
    }

    #[test]
    fn real_recipes_craft_like_vanilla() {
        let Some(root) = data_root() else {
            return;
        };
        let recipes = load(&root).recipes;
        let e = ItemStack::empty();
        // Tablones de cualquier tronco de roble.
        let grid = [ItemStack::one(id("oak_log")), e, e, e];
        assert_eq!(
            recipes.find_crafting(2, &grid).unwrap().result,
            ItemStack::new(id("oak_planks"), 4)
        );
        // Mesa de crafteo 2×2.
        let planks = ItemStack::one(id("birch_planks"));
        let grid = [planks, planks, planks, planks];
        assert_eq!(
            recipes.find_crafting(2, &grid).unwrap().result,
            ItemStack::one(id("crafting_table"))
        );
        // Pico de diamante en la mesa 3×3.
        let diamond = ItemStack::one(id("diamond"));
        let stick = ItemStack::one(id("stick"));
        let grid = [diamond, diamond, diamond, e, stick, e, e, stick, e];
        assert_eq!(
            recipes.find_crafting(3, &grid).unwrap().result,
            ItemStack::one(id("diamond_pickaxe"))
        );
        // Un arco espejado también vale.
        let string = ItemStack::one(id("string"));
        let left = [e, stick, string, stick, e, string, e, stick, string];
        let right = [string, stick, e, string, e, stick, string, stick, e];
        assert_eq!(
            recipes.find_crafting(3, &left).unwrap().result,
            ItemStack::one(id("bow"))
        );
        assert_eq!(
            recipes.find_crafting(3, &right).unwrap().result,
            ItemStack::one(id("bow"))
        );
        // Cocinar: hierro en bruto a lingote con 0,7 de experiencia.
        let (_, result, xp, time) = recipes
            .find_cooking(CookingKind::Smelting, ItemStack::one(id("raw_iron")))
            .unwrap();
        assert_eq!(result, ItemStack::one(id("iron_ingot")));
        assert!((xp - 0.7).abs() < 1e-6);
        assert_eq!(time, 200);
        // El alto horno tiene la misma receta (200) y la cuece al doble de velocidad.
        let (_, _, _, time) = recipes
            .find_cooking(CookingKind::Blasting, ItemStack::one(id("raw_iron")))
            .unwrap();
        assert_eq!(time, 200);
        // Clonar un mapa: el mismo objeto con sus componentes, uno más por cada mapa vacío.
        let map = ItemStack::one(id("filled_map")).with_damage(0);
        let grid = [map, ItemStack::one(id("map")), ItemStack::one(id("map")), e];
        let cloned = recipes.find_crafting(2, &grid).unwrap().result;
        assert_eq!(cloned, ItemStack::new(id("filled_map"), 3));
        // Cortapiedras: la piedra da varios resultados.
        assert!(recipes.stonecutting(ItemStack::one(id("stone"))).len() >= 5);
        // Herrería: espada de diamante a netherita conservando el daño.
        let sword = ItemStack::one(id("diamond_sword")).with_damage(10);
        let (_, upgraded) = recipes
            .smithing(
                ItemStack::one(id("netherite_upgrade_smithing_template")),
                sword,
                ItemStack::one(id("netherite_ingot")),
            )
            .unwrap();
        assert_eq!(upgraded.item_id, id("netherite_sword"));
        assert_eq!(upgraded.damage(), 10);
        // Teñir una caja de shulker conserva su contenido (transmutación).
        let full_box = ItemStack::one(id("shulker_box")).with_container(vec![ItemStack::new(1, 5)]);
        let grid = [full_box, ItemStack::one(id("red_dye")), e, e];
        let dyed = recipes.find_crafting(2, &grid).unwrap().result;
        assert_eq!(dyed.item_id, id("red_shulker_box"));
        assert_eq!(dyed.container(), vec![ItemStack::new(1, 5)]);
    }

    #[test]
    fn vanilla_enchantments_load_with_their_tags() {
        let Some(root) = data_root() else {
            return;
        };
        let loaded = load(&root);
        let registry = &loaded.enchantments;
        assert_eq!(registry.defs.len(), 43);
        let names: Vec<&str> = registry.defs.iter().map(|def| def.name.as_str()).collect();
        assert_eq!(
            names,
            crate::domain::components::enchantment_ids::VANILLA_ENCHANTMENTS
        );
        let sharpness = registry.get("sharpness").unwrap();
        assert_eq!(
            (sharpness.max_level, sharpness.weight, sharpness.anvil_cost),
            (5, 10, 1)
        );
        assert!(sharpness.can_enchant(ItemStack::one(id("diamond_sword"))));
        assert!(sharpness.can_enchant(ItemStack::one(id("iron_axe"))));
        assert!(!sharpness.is_primary(ItemStack::one(id("iron_axe"))));
        assert!(!registry.compatible("minecraft:fortune", "minecraft:silk_touch"));
        assert!(!registry.compatible("minecraft:sharpness", "minecraft:smite"));
        assert!(registry
            .in_table
            .contains(&"minecraft:sharpness".to_owned()));
        assert!(!registry.in_table.contains(&"minecraft:mending".to_owned()));
        assert!(registry.is_curse("minecraft:vanishing_curse"));
        assert!(loaded.block_states.len() > 20000);
        let chest = loaded.block_states.default_state("chest").unwrap();
        assert_eq!(loaded.block_states.property(chest, "type"), Some("single"));
        assert_eq!(loaded.block_states.block_id("air"), Some(0));
        assert_eq!(loaded.block_states.block_id("stone"), Some(1));
        let repair = &loaded.item_tags["minecraft:diamond_tool_materials"];
        assert_eq!(repair, &vec![id("diamond")]);
    }
}
