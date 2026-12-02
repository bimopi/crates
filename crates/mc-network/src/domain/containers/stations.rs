//! Mesas de trabajo: yunque, piedra de afilar, herrería, cortapiedras, mesa de
//! encantamientos y cartografía. Cada una calcula su resultado a partir de sus
//! casillas (`createResult`/`slotsChanged`) y gasta lo suyo al cogerlo.

use mc_registry::domain::item_registry::{item_id, item_name};

use super::menu::{Menu, MenuEnv, MenuEvent, MenuOutcome};
use super::MenuKind;
use crate::domain::components::{ids, Component, Enchantments, Text};
use crate::domain::enchanting::{self, JavaRandom};
use crate::domain::inventory::Inventory;
use crate::domain::item_stack::ItemStack;

/// Estado propio de cada mesa (lo que vanilla guarda en el menú y en sus `DataSlot`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StationState {
    /// Receta de fabricación que da el resultado actual.
    pub recipe: Option<usize>,
    /// Yunque: coste en niveles, nombre pedido y unidades de material de reparación.
    pub anvil_cost: i32,
    pub anvil_name: Option<String>,
    pub anvil_repair_items: i32,
    /// Cortapiedras: receta elegida (índice en la lista de la entrada) y la lista.
    pub stonecutter_selected: i32,
    pub stonecutter_input: i32,
    pub stonecutter_recipes: Vec<(usize, ItemStack)>,
    /// Mesa de encantamientos: semilla del jugador, estanterías y las tres filas.
    pub enchant_seed: i32,
    pub bookcases: i32,
    pub enchant_costs: [i32; 3],
    pub enchant_clues: [i32; 3],
    pub enchant_levels: [i32; 3],
    /// Piedra de afilar: experiencia que dará el resultado.
    pub grindstone_xp: i32,
}

/// Valores de `ContainerSetData` de la mesa (en el orden de sus `DataSlot`).
pub fn data_slots(menu: &Menu) -> Vec<i32> {
    let state = &menu.station;
    match menu.kind {
        MenuKind::Anvil => vec![state.anvil_cost],
        MenuKind::Stonecutter => vec![state.stonecutter_selected],
        MenuKind::Enchantment => {
            let mut data = state.enchant_costs.to_vec();
            data.push(state.enchant_seed & -16);
            data.extend_from_slice(&state.enchant_clues);
            data.extend_from_slice(&state.enchant_levels);
            data
        }
        _ => Vec::new(),
    }
}

/// `GrindstoneMenu`: admite lo que se gasta, lo encantado y los libros encantados.
pub fn grindstone_accepts(stack: ItemStack) -> bool {
    stack.is_damageable() || has_any_enchantments(stack)
}

fn has_any_enchantments(stack: ItemStack) -> bool {
    !stack.enchantments().is_empty() || !stack.stored_enchantments().is_empty()
}

/// Ingredientes del soporte de pociones (`PotionBrewing.isIngredient`), los básicos.
pub fn is_brewing_ingredient(stack: ItemStack) -> bool {
    matches!(
        item_name(stack.item_id).unwrap_or(""),
        "nether_wart"
            | "redstone"
            | "glowstone_dust"
            | "fermented_spider_eye"
            | "gunpowder"
            | "dragon_breath"
            | "sugar"
            | "rabbit_foot"
            | "glistering_melon_slice"
            | "spider_eye"
            | "pufferfish"
            | "magma_cream"
            | "golden_carrot"
            | "blaze_powder"
            | "ghast_tear"
            | "turtle_helmet"
            | "phantom_membrane"
            | "breeze_rod"
            | "slime_block"
            | "stone"
            | "cobweb"
    )
}

/// ¿Se puede coger el resultado del yunque? Hace falta nivel y un coste positivo.
pub fn anvil_can_take(state: &StationState, env: &MenuEnv) -> bool {
    (env.creative || env.xp_level >= state.anvil_cost) && state.anvil_cost > 0
}

/// Encantamientos que cuentan al fabricar (`getEnchantmentsForCrafting`): los guardados
/// de un libro o los del objeto.
fn crafting_enchantments(stack: ItemStack) -> Enchantments {
    if stack.component(ids::STORED_ENCHANTMENTS).is_some() {
        stack.stored_enchantments()
    } else {
        stack.enchantments()
    }
}

fn set_crafting_enchantments(stack: ItemStack, enchantments: Enchantments) -> ItemStack {
    if is_item(stack, "enchanted_book") || stack.component(ids::STORED_ENCHANTMENTS).is_some() {
        stack.with_stored_enchantments(enchantments)
    } else {
        stack.with_enchantments(enchantments)
    }
}

fn is_item(stack: ItemStack, name: &str) -> bool {
    item_name(stack.item_id) == Some(name)
}

/// `isValidRepairItem`: el material del componente `repairable` del objeto.
fn is_valid_repair_item(env: &MenuEnv, stack: ItemStack, repair: ItemStack) -> bool {
    let Some(rule) = stack.properties().repair else {
        return false;
    };
    match rule.strip_prefix('#') {
        Some(tag) => env
            .recipes
            .is_some_and(|recipes| recipes.item_in_tag(tag, repair.item_id)),
        None => item_id(rule) == Some(repair.item_id),
    }
}

/// `AnvilMenu.createResult`.
fn anvil_result(menu: &mut Menu, env: &MenuEnv) -> ItemStack {
    let input = menu.container[0];
    let addition = menu.container[1];
    let state = &mut menu.station;
    state.anvil_cost = 1;
    state.anvil_repair_items = 0;
    if input.is_empty() {
        state.anvil_cost = 0;
        return ItemStack::empty();
    }
    let Some(registry) = env.enchantments else {
        state.anvil_cost = 0;
        return ItemStack::empty();
    };
    let mut result = input;
    let mut enchantments = crafting_enchantments(result);
    let tax = i64::from(input.repair_cost()) + i64::from(addition.repair_cost());
    let mut price: i64 = 0;
    let mut naming_cost = 0;
    if !addition.is_empty() {
        let using_book = addition.component(ids::STORED_ENCHANTMENTS).is_some();
        if result.is_damageable() && is_valid_repair_item(env, input, addition) {
            let mut repair = result.damage().min(result.max_damage() / 4);
            if repair <= 0 {
                state.anvil_cost = 0;
                return ItemStack::empty();
            }
            let mut count = 0;
            while repair > 0 && count < addition.count {
                result = result.with_damage(result.damage() - repair);
                price += 1;
                repair = result.damage().min(result.max_damage() / 4);
                count += 1;
            }
            state.anvil_repair_items = count;
        } else {
            if !using_book && (result.item_id != addition.item_id || !result.is_damageable()) {
                state.anvil_cost = 0;
                return ItemStack::empty();
            }
            if result.is_damageable() && !using_book {
                let remaining1 = input.max_damage() - input.damage();
                let remaining2 = addition.max_damage() - addition.damage();
                let remaining = remaining1 + remaining2 + result.max_damage() * 12 / 100;
                let damage = (result.max_damage() - remaining).max(0);
                if damage < result.damage() {
                    result = result.with_damage(damage);
                    price += 2;
                }
            }
            let mut any_compatible = false;
            let mut any_incompatible = false;
            for (name, addition_level) in crafting_enchantments(addition).0 {
                let current = enchantments.level(&name);
                let mut level = if current == addition_level {
                    addition_level + 1
                } else {
                    addition_level.max(current)
                };
                let Some(def) = registry.get(&name) else {
                    continue;
                };
                let mut compatible =
                    def.can_enchant(input) || env.creative || is_item(input, "enchanted_book");
                for (other, _) in &enchantments.0 {
                    if *other != name && !registry.compatible(&name, other) {
                        compatible = false;
                        price += 1;
                    }
                }
                if !compatible {
                    any_incompatible = true;
                } else {
                    any_compatible = true;
                    level = level.min(def.max_level);
                    enchantments.set(&name, level);
                    let mut fee = def.anvil_cost;
                    if using_book {
                        fee = (fee / 2).max(1);
                    }
                    price += i64::from(fee * level);
                    if input.count > 1 {
                        price = 40;
                    }
                }
            }
            if any_incompatible && !any_compatible {
                state.anvil_cost = 0;
                return ItemStack::empty();
            }
        }
    }
    let current_name = input.custom_name().and_then(|text| text.plain_text());
    match state.anvil_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => {
            let shown = current_name.clone().unwrap_or_default();
            if state.anvil_name.as_deref() != Some(shown.as_str()) || current_name.is_none() {
                naming_cost = 1;
                price += 1;
                let name = state.anvil_name.clone().unwrap_or_default();
                result = result.with_custom_name(Some(Text::plain(&name)));
            }
        }
        _ => {
            if input.custom_name().is_some() {
                naming_cost = 1;
                price += 1;
                result = result.with_custom_name(None);
            }
        }
    }
    let final_price = if price <= 0 {
        0
    } else {
        (tax + price).clamp(0, i64::from(i32::MAX)) as i32
    };
    state.anvil_cost = final_price;
    if price <= 0 {
        return ItemStack::empty();
    }
    if i64::from(naming_cost) == price && naming_cost > 0 && state.anvil_cost >= 40 {
        state.anvil_cost = 39;
    }
    if state.anvil_cost >= 40 && !env.creative {
        return ItemStack::empty();
    }
    let mut base_cost = result.repair_cost().max(addition.repair_cost());
    if i64::from(naming_cost) != price || naming_cost == 0 {
        base_cost = increased_repair_cost(base_cost);
    }
    set_crafting_enchantments(result.with_repair_cost(base_cost), enchantments)
}

/// `AnvilMenu.calculateIncreasedRepairCost`.
pub fn increased_repair_cost(cost: i32) -> i32 {
    (i64::from(cost) * 2 + 1).min(i64::from(i32::MAX)) as i32
}

/// `GrindstoneMenu.computeResult`.
fn grindstone_result(menu: &mut Menu, env: &MenuEnv) -> ItemStack {
    let input = menu.container[0];
    let additional = menu.container[1];
    menu.station.grindstone_xp = 0;
    if input.is_empty() && additional.is_empty() {
        return ItemStack::empty();
    }
    if input.count > 1 || additional.count > 1 {
        return ItemStack::empty();
    }
    let curse = |name: &str| {
        env.enchantments.map_or(
            super::super::crafting::special::is_curse(name),
            |registry| registry.is_curse(name),
        )
    };
    let min_cost = |name: &str, level: i32| {
        env.enchantments
            .and_then(|registry| registry.get(name))
            .map_or(0, |def| def.min_cost.at(level))
    };
    let mut xp = 0;
    for stack in [input, additional] {
        for (name, level) in crafting_enchantments(stack).0 {
            if !curse(&name) {
                xp += min_cost(&name, level);
            }
        }
    }
    menu.station.grindstone_xp = xp;
    let remove_non_curses = |item: ItemStack| -> ItemStack {
        let mut kept = Enchantments::default();
        for (name, level) in crafting_enchantments(item).0 {
            if curse(&name) {
                kept.set(&name, level);
            }
        }
        let mut item = set_crafting_enchantments(item, kept.clone());
        if is_item(item, "enchanted_book") && kept.is_empty() {
            item = ItemStack {
                item_id: item_id("book").unwrap_or(item.item_id),
                ..item.edit(|patch| patch.clear(ids::STORED_ENCHANTMENTS))
            };
        }
        let mut repair_cost = 0;
        for _ in 0..kept.0.len() {
            repair_cost = increased_repair_cost(repair_cost);
        }
        item.with_repair_cost(repair_cost)
    };
    if input.is_empty() || additional.is_empty() {
        let item = if input.is_empty() { additional } else { input };
        if !has_any_enchantments(item) {
            return ItemStack::empty();
        }
        return remove_non_curses(item);
    }
    if input.item_id != additional.item_id {
        return ItemStack::empty();
    }
    let durability = input.max_damage().max(additional.max_damage());
    let remaining = (input.max_damage() - input.damage())
        + (additional.max_damage() - additional.damage())
        + durability * 5 / 100;
    let mut count = 1;
    if !input.is_damageable() {
        if input.max_stack_size() < 2 || input != additional {
            return ItemStack::empty();
        }
        count = 2;
    }
    let mut item = input.with_count(count);
    if item.is_damageable() {
        if durability != item.max_damage() {
            item = item.edit(|patch| patch.set(Component::MaxDamage(durability)));
        }
        item = item.with_damage((durability - remaining).max(0));
    }
    // `mergeEnchantsFrom`: se juntan las maldiciones del segundo.
    let mut merged = crafting_enchantments(item);
    for (name, level) in crafting_enchantments(additional).0 {
        if curse(&name) || merged.level(&name) == 0 {
            let current = merged.level(&name);
            merged.set(&name, current.max(level));
        }
    }
    remove_non_curses(set_crafting_enchantments(item, merged))
}

/// Recalcula el resultado de una mesa (`slotsChanged`).
pub fn refresh(menu: &mut Menu, env: &MenuEnv) {
    match menu.kind {
        MenuKind::Anvil => {
            menu.container[2] = anvil_result(menu, env);
        }
        MenuKind::Grindstone => {
            menu.container[2] = grindstone_result(menu, env);
        }
        MenuKind::Smithing => {
            let [template, base, addition] =
                [menu.container[0], menu.container[1], menu.container[2]];
            let found = env
                .recipes
                .and_then(|recipes| recipes.smithing(template, base, addition));
            menu.station.recipe = found.as_ref().map(|(index, _)| *index);
            menu.container[3] = found.map_or(ItemStack::empty(), |(_, result)| result);
        }
        MenuKind::Stonecutter => {
            let input = menu.container[0];
            let input_key = if input.is_empty() { -1 } else { input.item_id };
            if input_key != menu.station.stonecutter_input {
                menu.station.stonecutter_input = input_key;
                menu.station.stonecutter_selected = -1;
                menu.station.stonecutter_recipes = if input.is_empty() {
                    Vec::new()
                } else {
                    env.recipes
                        .map(|recipes| recipes.stonecutting(input))
                        .unwrap_or_default()
                };
            }
            let selected = menu.station.stonecutter_selected;
            menu.container[1] = usize::try_from(selected)
                .ok()
                .and_then(|index| menu.station.stonecutter_recipes.get(index))
                .filter(|_| !input.is_empty())
                .map_or(ItemStack::empty(), |(_, result)| *result);
            menu.station.recipe = usize::try_from(selected)
                .ok()
                .and_then(|index| menu.station.stonecutter_recipes.get(index))
                .map(|(index, _)| *index);
        }
        MenuKind::Enchantment => refresh_enchantment(menu, env),
        MenuKind::Cartography => {
            let map = menu.container[0];
            let extra = menu.container[1];
            // Clonar un mapa con un mapa vacío; ampliar y bloquear necesitan los datos del mapa.
            menu.container[2] = if !map.is_empty() && is_item(extra, "map") {
                map.with_count(2)
            } else {
                ItemStack::empty()
            };
        }
        _ => {}
    }
}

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
                item_id: menu.container[3].item_id,
                count: 1,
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
