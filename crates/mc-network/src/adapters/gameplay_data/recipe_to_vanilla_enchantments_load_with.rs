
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
