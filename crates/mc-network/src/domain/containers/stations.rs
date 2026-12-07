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
    match state.anvil_name.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            let shown = current_name.clone().unwrap_or_default();
            if raw != shown.as_str() || current_name.is_none() {
                naming_cost = 1;
                price += 1;
                result = result.with_custom_name(Some(Text::plain(raw)));
            }
        }
        Some(_) => {
            if input.custom_name().is_some() {
                naming_cost = 1;
                price += 1;
                result = result.with_custom_name(None);
            }
        }
        // Sin `RenameItem` todavía: conservar el nombre actual sin borrarlo ni cobrarlo.
        None => {}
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
include!("stations/refresh_enchantment_to_the_enchanting_table_spends.rs");
