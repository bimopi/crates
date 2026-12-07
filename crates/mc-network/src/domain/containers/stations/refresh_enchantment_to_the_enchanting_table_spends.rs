
/// `EnchantmentMenu.slotsChanged`: los tres costes y las pistas de cada fila.
fn refresh_enchantment(menu: &mut Menu, env: &MenuEnv) {
    let item = menu.container[0];
    let state = &mut menu.station;
    state.enchant_costs = [0; 3];
    state.enchant_clues = [-1; 3];
    state.enchant_levels = [-1; 3];
    let enchantable =
        !item.is_empty() && item.properties().enchantable > 0 && item.enchantments().is_empty();
    let Some(registry) = env.enchantments.filter(|_| enchantable) else {
        return;
    };
    let mut random = JavaRandom::new(i64::from(state.enchant_seed));
    for slot in 0..3 {
        state.enchant_costs[slot] =
            enchanting::enchantment_cost(&mut random, slot as i32, state.bookcases, item);
        if state.enchant_costs[slot] < slot as i32 + 1 {
            state.enchant_costs[slot] = 0;
        }
    }
    for slot in 0..3 {
        if state.enchant_costs[slot] > 0 {
            let list = enchantment_list(
                registry,
                state.enchant_seed,
                item,
                slot as i32,
                state.enchant_costs[slot],
            );
            if !list.is_empty() {
                let pick = &list[random.next_int_bounded(list.len() as i32) as usize];
                state.enchant_clues[slot] =
                    crate::domain::components::enchantment_ids::enchantment_id(&pick.0)
                        .unwrap_or(-1);
                state.enchant_levels[slot] = pick.1;
            }
        }
    }
}

/// `EnchantmentMenu.getEnchantmentList`.
fn enchantment_list(
    registry: &crate::domain::enchanting::EnchantmentRegistry,
    seed: i32,
    item: ItemStack,
    slot: i32,
    cost: i32,
) -> Vec<(String, i32)> {
    let mut random = JavaRandom::new(i64::from(seed) + i64::from(slot));
    let mut list = enchanting::select_enchantments(registry, &mut random, item, cost);
    if is_item(item, "book") && list.len() > 1 {
        let index = random.next_int_bounded(list.len() as i32) as usize;
        list.remove(index);
    }
    list
}

/// Botón de la mesa de encantamientos (`clickMenuButton`). Devuelve si encantó.
pub fn enchant(menu: &mut Menu, env: &MenuEnv, button: i32, outcome: &mut MenuOutcome) -> bool {
    let Some(registry) = env.enchantments else {
        return false;
    };
    let Ok(row) = usize::try_from(button) else {
        return false;
    };
    if row > 2 {
        return false;
    }
    let item = menu.container[0];
    let lapis = menu.container[1];
    let required = button + 1;
    let cost = menu.station.enchant_costs[row];
    if cost <= 0 || item.is_empty() {
        return false;
    }
    if !env.creative && (lapis.count < required || env.xp_level < required || env.xp_level < cost) {
        return false;
    }
    let list = enchantment_list(registry, menu.station.enchant_seed, item, button, cost);
    if list.is_empty() {
        return false;
    }
    let mut enchantments = Enchantments::default();
    for (name, level) in &list {
        enchantments.set(name, *level);
    }
    let result = if is_item(item, "book") {
        ItemStack {
            item_id: item_id("enchanted_book").unwrap_or(item.item_id),
            ..item
        }
        .with_stored_enchantments(enchantments)
    } else {
        item.with_enchantments(enchantments)
    };
    menu.container[0] = result;
    if !env.creative {
        menu.container[1] = lapis.shrink(required);
    }
    outcome.events.push(MenuEvent::SpendLevels(required));
    outcome.events.push(MenuEvent::Enchanted {
        item_id: item.item_id,
        levels: required,
    });
    true
}

/// Botón del cortapiedras: elige la receta `button` de la lista.
pub fn select_stonecutter(menu: &mut Menu, button: i32) -> bool {
    if button < 0 || button as usize >= menu.station.stonecutter_recipes.len() {
        return false;
    }
    menu.station.stonecutter_selected = button;
    true
}

/// Coger el resultado de una mesa: gasta las entradas (`onTake` de cada menú).
pub fn on_take_result(
    menu: &mut Menu,
    env: &MenuEnv,
    inventory: &mut Inventory,
    taken: ItemStack,
    outcome: &mut MenuOutcome,
) {
    let _ = inventory;
    match menu.kind {
        MenuKind::Anvil => {
            if !env.creative {
                outcome
                    .events
                    .push(MenuEvent::SpendLevels(menu.station.anvil_cost));
            }
            menu.container[0] = ItemStack::empty();
            let repair = menu.station.anvil_repair_items;
            menu.container[1] = if repair > 0 {
                menu.container[1].shrink(repair)
            } else {
                ItemStack::empty()
            };
            menu.station.anvil_cost = 0;
            outcome.events.push(MenuEvent::AnvilUsed);
        }
        MenuKind::Grindstone => {
            let xp = menu.station.grindstone_xp;
            if xp > 0 {
                let half = (xp + 1) / 2;
                let mut random =
                    JavaRandom::new(i64::from(xp) * 31 + i64::from(menu.container[0].item_id));
                outcome
                    .events
                    .push(MenuEvent::Experience(half + random.next_int_bounded(half)));
            }
            menu.container[0] = ItemStack::empty();
            menu.container[1] = ItemStack::empty();
        }
        MenuKind::Smithing => {
            for input in menu.container.iter_mut().take(3) {
                *input = input.shrink(1);
            }
            outcome.events.push(MenuEvent::Crafted {
                item_id: taken.item_id,
                count: taken.count,
                recipe: menu.station.recipe,
            });
        }
        MenuKind::Stonecutter => {
            menu.container[0] = menu.container[0].shrink(1);
            if menu.container[0].is_empty() {
                menu.station.stonecutter_selected = -1;
            }
        }
        MenuKind::Cartography => {
            menu.container[0] = menu.container[0].shrink(1);
            menu.container[1] = menu.container[1].shrink(1);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::crafting::Ingredient;
    use crate::domain::enchanting::{Cost, EnchantmentDef, EnchantmentRegistry};
    use crate::domain::inventory::ContainerInput;

    fn id(name: &str) -> i32 {
        item_id(name).unwrap()
    }

    fn registry() -> EnchantmentRegistry {
        let sword = id("diamond_sword");
        let pick = id("diamond_pickaxe");
        let make = |name: &str, max_level, anvil_cost, items: Vec<i32>| EnchantmentDef {
            name: name.into(),
            max_level,
            weight: 10,
            anvil_cost,
            min_cost: Cost {
                base: 1,
                per_level: 11,
            },
            max_cost: Cost {
                base: 21,
                per_level: 11,
            },
            supported: Ingredient::new(items),
            primary: None,
            exclusive: Vec::new(),
        };
        EnchantmentRegistry {
            defs: vec![
                make("minecraft:sharpness", 5, 1, vec![sword]),
                make("minecraft:efficiency", 5, 1, vec![pick]),
            ],
            in_table: vec!["minecraft:sharpness".into(), "minecraft:efficiency".into()],
            curses: Vec::new(),
        }
    }

    fn empty_inventory() -> Inventory {
        let mut inventory = Inventory::starting();
        for slot in 0..46 {
            inventory.set_slot(slot, ItemStack::empty());
        }
        inventory
    }

    #[test]
    fn the_anvil_merges_books_and_renames() {
        let registry = registry();
        let env = MenuEnv {
            enchantments: Some(&registry),
            xp_level: 30,
            ..MenuEnv::EMPTY
        };
        let mut book_enchantments = Enchantments::default();
        book_enchantments.set("sharpness", 3);
        let book = ItemStack::one(id("enchanted_book")).with_stored_enchantments(book_enchantments);
        let mut menu = Menu::new(MenuKind::Anvil, 1);
        menu.container[0] = ItemStack::one(id("diamond_sword"));
        menu.container[1] = book;
        let mut inventory = empty_inventory();
        menu.refresh(&env, &mut inventory);
        let result = menu.container[2];
        assert_eq!(result.enchantment_level("sharpness"), 3);
        // Libro: tarifa max(1, 1/2) = 1 por nivel, 3 niveles.
        assert_eq!(menu.station.anvil_cost, 3);
        assert_eq!(result.repair_cost(), 1);
        let outcome = menu.click(&env, &mut inventory, 2, 0, ContainerInput::Pickup);
        assert_eq!(inventory.carried(), result);
        assert!(menu.container[0].is_empty() && menu.container[1].is_empty());
        assert!(outcome.events.contains(&MenuEvent::SpendLevels(3)));
        // Renombrar cuesta un nivel.
        inventory.set_carried(ItemStack::empty());
        menu.container[0] = ItemStack::one(id("stone"));
        menu.station.anvil_name = Some("Roca".into());
        menu.refresh(&env, &mut inventory);
        assert_eq!(menu.station.anvil_cost, 1);
        assert_eq!(
            menu.container[2]
                .custom_name()
                .and_then(|text| text.plain_text())
                .as_deref(),
            Some("Roca")
        );
        // Sin `RenameItem` (`anvil_name = None`), un objeto ya nombrado conserva su nombre.
        let named_sword = ItemStack::one(id("diamond_sword")).with_custom_name(Some(Text::plain("Excalibur")));
        let mut menu2 = Menu::new(MenuKind::Anvil, 2);
        menu2.container[0] = named_sword;
        menu2.container[1] = book;
        menu2.refresh(&env, &mut inventory);
        assert_eq!(
            menu2.container[2]
                .custom_name()
                .and_then(|text| text.plain_text())
                .as_deref(),
            Some("Excalibur")
        );
        assert_eq!(menu2.station.anvil_cost, 3);
        // Borrar explícitamente el nombre (`Some("")`) sí quita el nombre y cobra +1.
        menu2.station.anvil_name = Some(String::new());
        menu2.refresh(&env, &mut inventory);
        assert!(menu2.container[2].custom_name().is_none());
        assert_eq!(menu2.station.anvil_cost, 4);
    }

    #[test]
    fn without_levels_the_anvil_result_stays() {
        let registry = registry();
        let env = MenuEnv {
            enchantments: Some(&registry),
            xp_level: 0,
            ..MenuEnv::EMPTY
        };
        let mut menu = Menu::new(MenuKind::Anvil, 1);
        menu.container[0] = ItemStack::one(id("stone"));
        menu.station.anvil_name = Some("X".into());
        let mut inventory = empty_inventory();
        menu.refresh(&env, &mut inventory);
        menu.click(&env, &mut inventory, 2, 0, ContainerInput::Pickup);
        assert!(inventory.carried().is_empty());
        assert!(!menu.container[2].is_empty());
    }

    #[test]
    fn the_grindstone_strips_enchantments() {
        let registry = registry();
        let env = MenuEnv {
            enchantments: Some(&registry),
            ..MenuEnv::EMPTY
        };
        let mut enchantments = Enchantments::default();
        enchantments.set("sharpness", 2);
        let sword = ItemStack::one(id("diamond_sword")).with_enchantments(enchantments);
        let mut menu = Menu::new(MenuKind::Grindstone, 1);
        menu.container[0] = sword.with_repair_cost(3);
        let mut inventory = empty_inventory();
        menu.refresh(&env, &mut inventory);
        assert_eq!(menu.container[2], ItemStack::one(id("diamond_sword")));
        assert_eq!(menu.station.grindstone_xp, 12);
        let outcome = menu.click(&env, &mut inventory, 2, 0, ContainerInput::Pickup);
        assert!(outcome
            .events
            .iter()
            .any(|event| matches!(event, MenuEvent::Experience(xp) if (6..12).contains(xp))));
    }

    #[test]
    fn the_enchanting_table_spends_lapis_and_levels() {
        let registry = registry();
        let env = MenuEnv {
            enchantments: Some(&registry),
            xp_level: 30,
            ..MenuEnv::EMPTY
        };
        let mut menu = Menu::new(MenuKind::Enchantment, 1);
        menu.station.bookcases = 15;
        menu.station.enchant_seed = 12345;
        menu.container[0] = ItemStack::one(id("diamond_sword"));
        menu.container[1] = ItemStack::new(id("lapis_lazuli"), 5);
        let mut inventory = empty_inventory();
        menu.refresh(&env, &mut inventory);
        assert!(menu.station.enchant_costs.iter().all(|cost| *cost > 0));
        assert_eq!(menu.station.enchant_costs[2], 30);
        let clue = menu.station.enchant_clues[2];
        let mut outcome = MenuOutcome::default();
        assert!(enchant(&mut menu, &env, 2, &mut outcome));
        let sword = menu.container[0];
        assert!(sword.enchantment_level("sharpness") > 0);
        assert_eq!(
            clue,
            crate::domain::components::enchantment_ids::enchantment_id("sharpness").unwrap()
        );
        assert_eq!(menu.container[1].count, 2);
        assert!(outcome.events.contains(&MenuEvent::SpendLevels(3)));
    }
}
