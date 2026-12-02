//! Carga de `advancement/**/*.json`. Los nombres de objeto y los tags los resuelve
//! quien llama (no se depende del registro de objetos aquí).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::domain::advancement::{
    AdvancementDef, Bounds, Display, Frame, ItemPredicate, Rewards, Trigger,
};

/// Cómo pasar nombres de objeto a ids y qué hay en cada tag de objeto.
pub struct ItemLookup<'a> {
    pub item_id: &'a dyn Fn(&str) -> Option<i32>,
    pub item_tags: &'a HashMap<String, Vec<i32>>,
}

fn full(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

fn bounds(value: &Value) -> Bounds {
    match value {
        Value::Number(number) => {
            let exact = number.as_i64().map(|value| value as i32);
            Bounds { min: exact, max: exact }
        }
        Value::Object(object) => Bounds {
            min: object.get("min").and_then(Value::as_i64).map(|value| value as i32),
            max: object.get("max").and_then(Value::as_i64).map(|value| value as i32),
        },
        _ => Bounds::default(),
    }
}

fn item_list(value: &Value, lookup: &ItemLookup) -> Option<Vec<i32>> {
    let mut items = Vec::new();
    let mut add = |entry: &str| {
        if let Some(tag) = entry.strip_prefix('#') {
            if let Some(ids) = lookup.item_tags.get(&full(tag)) {
                items.extend(ids.iter().copied());
            }
        } else if let Some(id) = (lookup.item_id)(entry) {
            items.push(id);
        }
    };
    match value {
        Value::String(entry) => add(entry),
        Value::Array(entries) => entries.iter().filter_map(Value::as_str).for_each(add),
        _ => return None,
    }
    items.sort_unstable();
    items.dedup();
    Some(items)
}

fn item_predicate(value: &Value, lookup: &ItemLookup) -> ItemPredicate {
    let Some(object) = value.as_object() else {
        return ItemPredicate::default();
    };
    let unsupported = object
        .keys()
        .any(|key| !matches!(key.as_str(), "items" | "count"));
    ItemPredicate {
        items: object.get("items").and_then(|items| item_list(items, lookup)),
        count: object.get("count").map(bounds).unwrap_or_default(),
        unsupported,
    }
}

/// Bloques nombrados en un predicado de ubicación (`location_check` → `block.blocks`).
fn blocks_in(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                if key == "blocks" {
                    match child {
                        Value::String(block) => out.push(full(block)),
                        Value::Array(blocks) => out.extend(blocks.iter().filter_map(Value::as_str).map(full)),
                        _ => {}
                    }
                } else {
                    blocks_in(child, out);
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|child| blocks_in(child, out)),
        _ => {}
    }
}

fn trigger(criterion: &Value, lookup: &ItemLookup) -> Trigger {
    let kind = criterion["trigger"].as_str().unwrap_or("");
    let conditions = &criterion["conditions"];
    let optional_item = |key: &str| {
        let value = &conditions[key];
        (!value.is_null()).then(|| item_predicate(value, lookup))
    };
    match kind.strip_prefix("minecraft:").unwrap_or(kind) {
        "inventory_changed" => {
            let items = conditions["items"]
                .as_array()
                .map(|items| items.iter().map(|item| item_predicate(item, lookup)).collect())
                .unwrap_or_default();
            // Condiciones de casillas o de jugador: no se entienden, no se cumple.
            if conditions.get("slots").is_some() || conditions.get("player").is_some() {
                return Trigger::Unsupported(kind.to_owned());
            }
            Trigger::InventoryChanged { items }
        }
        "recipe_unlocked" => Trigger::RecipeUnlocked {
            recipe: full(conditions["recipe"].as_str().unwrap_or("")),
        },
        "recipe_crafted" => Trigger::RecipeCrafted {
            recipe: full(conditions["recipe_id"].as_str().unwrap_or("")),
            ingredients: conditions["ingredients"]
                .as_array()
                .map(|items| items.iter().map(|item| item_predicate(item, lookup)).collect())
                .unwrap_or_default(),
        },
        "placed_block" => {
            let mut blocks = Vec::new();
            blocks_in(&conditions["location"], &mut blocks);
            Trigger::PlacedBlock {
                blocks: (!blocks.is_empty()).then_some(blocks),
            }
        }
        "consume_item" => Trigger::ConsumeItem {
            item: optional_item("item"),
        },
        "enchanted_item" => Trigger::EnchantedItem {
            item: optional_item("item"),
            levels: bounds(&conditions["levels"]),
        },
        "filled_bucket" => Trigger::FilledBucket {
            item: optional_item("item"),
        },
        "brewed_potion" => Trigger::BrewedPotion {
            potion: conditions["potion"].as_str().map(full),
        },
        "tick" => Trigger::Tick,
        "impossible" => Trigger::Impossible,
        other => Trigger::Unsupported(other.to_owned()),
    }
}

fn display(value: &Value, lookup: &ItemLookup) -> Option<Display> {
    let object = value.as_object()?;
    let icon_id = value["icon"]["id"]
        .as_str()
        .and_then(|id| (lookup.item_id)(id))
        .unwrap_or(0);
    Some(Display {
        title: object.get("title").cloned().unwrap_or(Value::String(String::new())),
        description: object
            .get("description")
            .cloned()
            .unwrap_or(Value::String(String::new())),
        icon: (icon_id, value["icon"]["count"].as_i64().unwrap_or(1) as i32),
        frame: match value["frame"].as_str() {
            Some("challenge") => Frame::Challenge,
            Some("goal") => Frame::Goal,
            _ => Frame::Task,
        },
        background: value["background"].as_str().map(full),
        show_toast: value["show_toast"].as_bool().unwrap_or(true),
        announce_to_chat: value["announce_to_chat"].as_bool().unwrap_or(true),
        hidden: value["hidden"].as_bool().unwrap_or(false),
        x: 0.0,
        y: 0.0,
    })
}

pub fn parse(id: &str, json: &Value, lookup: &ItemLookup) -> AdvancementDef {
    let mut criteria: Vec<(String, Trigger)> = json["criteria"]
        .as_object()
        .map(|criteria| {
            criteria
                .iter()
                .map(|(name, criterion)| (name.clone(), trigger(criterion, lookup)))
                .collect()
        })
        .unwrap_or_default();
    criteria.sort_by(|a, b| a.0.cmp(&b.0));
    // Sin `requirements`, vale cualquier criterio de uno en uno (todos en grupos de uno: AND).
    let requirements = json["requirements"]
        .as_array()
        .map(|groups| {
            groups
                .iter()
                .map(|group| {
                    group
                        .as_array()
                        .map(|names| names.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_else(|| criteria.iter().map(|(name, _)| vec![name.clone()]).collect());
    AdvancementDef {
        id: id.to_owned(),
        parent: json["parent"].as_str().map(full),
        display: display(&json["display"], lookup),
        criteria,
        requirements,
        rewards: Rewards {
            recipes: json["rewards"]["recipes"]
                .as_array()
                .map(|recipes| recipes.iter().filter_map(Value::as_str).map(full).collect())
                .unwrap_or_default(),
            experience: json["rewards"]["experience"].as_i64().unwrap_or(0) as i32,
        },
        sends_telemetry: json["sends_telemetry_event"].as_bool().unwrap_or(false),
    }
}

fn json_files(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("").to_owned();
        if path.is_dir() {
            json_files(&path, &format!("{prefix}{name}/"), out);
        } else if let Some(stem) = name.strip_suffix(".json") {
            out.push((format!("{prefix}{stem}"), path));
        }
    }
}

/// Carga todos los logros de `data_root/advancement`. Devuelve también los errores.
pub fn load(data_root: &Path, lookup: &ItemLookup) -> (Vec<AdvancementDef>, Vec<String>) {
    let mut files = Vec::new();
    json_files(&data_root.join("advancement"), "", &mut files);
    let mut defs = Vec::with_capacity(files.len());
    let mut errors = Vec::new();
    for (name, path) in files {
        match fs::read_to_string(&path).map(|text| serde_json::from_str::<Value>(&text)) {
            Ok(Ok(json)) => defs.push(parse(&format!("minecraft:{name}"), &json, lookup)),
            _ => errors.push(format!("logro {name}: no se pudo leer")),
        }
    }
    (defs, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use crate::application::ProgressService;
    use crate::domain::advancement::ProgressEvent;
    use crate::domain::progress::PlayerProgress;

    /// `data/minecraft` del proyecto. No mira el árbol de referencia.
    fn project_data_root() -> Option<PathBuf> {
        let start = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        start.ancestors().take(6).find_map(|base| {
            let data = base.join("data").join("minecraft");
            data.is_dir().then(|| data)
        })
    }

    #[test]
    fn every_vanilla_advancement_loads_and_the_story_starts_with_a_crafting_table() {
        let Some(root) = project_data_root() else {
            return;
        };
        // Ids de juguete: el nombre del objeto se convierte en un número estable.
        let names: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
        let id = |name: &str| -> Option<i32> {
            let name = full(name);
            let mut names = names.borrow_mut();
            Some(match names.iter().position(|known| *known == name) {
                Some(at) => at as i32,
                None => {
                    names.push(name);
                    names.len() as i32 - 1
                }
            })
        };
        let tags = HashMap::new();
        let lookup = ItemLookup {
            item_id: &id,
            item_tags: &tags,
        };
        let (defs, errors) = load(&root, &lookup);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(defs.len(), 1866);
        let service = ProgressService::new(defs);
        let table = id("minecraft:crafting_table").unwrap();
        let mut progress = PlayerProgress::default();
        let awarded = service.apply(
            &mut progress,
            &ProgressEvent::InventoryChanged { items: &[(table, 1)] },
            1,
        );
        let root = service.find("minecraft:story/root").unwrap();
        assert!(awarded.completed.contains(&root));
        // Las recetas del libro salen de las recompensas: tener troncos da los tablones.
        let oak_logs = service.find("minecraft:recipes/building_blocks/oak_planks").unwrap();
        assert_eq!(service.defs[oak_logs].rewards.recipes, vec!["minecraft:oak_planks".to_owned()]);
        let visible = service.visible(&progress);
        assert!(visible.contains(&root));
        assert!(visible.contains(&service.find("minecraft:story/mine_stone").unwrap()));
    }
}
