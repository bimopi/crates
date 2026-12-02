impl Menu {

    /// Arrastrar con el botón pulsado (`QUICK_CRAFT`): empieza, añade casillas y reparte.
    fn quick_craft(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot_index: i32,
        button: i32,
        outcome: &mut MenuOutcome,
    ) {
        let expected = self.quickcraft_status;
        self.quickcraft_status = button & 3;
        let carried = inventory.carried();
        if ((expected != 1 || self.quickcraft_status != 2) && expected != self.quickcraft_status)
            || carried.is_empty()
        {
            self.reset_quickcraft();
        } else if self.quickcraft_status == 0 {
            self.quickcraft_type = (button >> 2) & 3;
            let valid = self.quickcraft_type == 0
                || self.quickcraft_type == 1
                || (self.quickcraft_type == 2 && env.creative);
            if valid {
                self.quickcraft_status = 1;
                self.quickcraft_slots.clear();
            } else {
                self.reset_quickcraft();
            }
        } else if self.quickcraft_status == 1 {
            if slot_index < 0 {
                return;
            }
            let slot = slot_index as usize;
            if self.can_quick_replace(inventory, slot, carried)
                && self.may_place(env, slot, carried)
                && (self.quickcraft_type == 2
                    || carried.count as usize > self.quickcraft_slots.len())
                && !self.is_result(slot)
                && !self.quickcraft_slots.contains(&slot)
            {
                self.quickcraft_slots.push(slot);
            }
        } else if self.quickcraft_status == 2 {
            if !self.quickcraft_slots.is_empty() {
                if self.quickcraft_slots.len() == 1 {
                    let slot = self.quickcraft_slots[0] as i32;
                    let kind = self.quickcraft_type;
                    self.reset_quickcraft();
                    self.do_click(env, inventory, slot, kind, ContainerInput::Pickup, outcome);
                    return;
                }
                let source = carried;
                let mut remaining = carried.count;
                let slots = self.quickcraft_slots.clone();
                for slot in slots {
                    if self.can_quick_replace(inventory, slot, source)
                        && self.may_place(env, slot, source)
                        && (self.quickcraft_type == 2
                            || source.count as usize >= self.quickcraft_slots.len())
                    {
                        let current = self.get(inventory, slot);
                        let carry = if current.is_empty() { 0 } else { current.count };
                        let max = source.max_stack_size().min(self.slot_limit(slot, source));
                        let place = match self.quickcraft_type {
                            0 => source.count / self.quickcraft_slots.len() as i32,
                            1 => 1,
                            2 => source.max_stack_size(),
                            _ => source.count,
                        };
                        let new_count = (place + carry).min(max);
                        remaining -= new_count - carry;
                        self.set(inventory, slot, source.with_count(new_count));
                    }
                }
                inventory.set_carried(source.with_count(remaining));
            }
            self.reset_quickcraft();
        } else {
            self.reset_quickcraft();
        }
    }

    /// `canItemQuickReplace` con `ignoreSize`.
    fn can_quick_replace(&self, inventory: &Inventory, slot: usize, stack: ItemStack) -> bool {
        let current = self.get(inventory, slot);
        if current.is_empty() {
            return true;
        }
        current.same_item_components(stack) && current.count <= stack.max_stack_size()
    }

    /// Lo que hay que devolver al jugador al cerrar: la rejilla y las casillas de
    /// las mesas de trabajo (el resultado no, se pierde como en vanilla).
    pub fn take_leftovers(&mut self, inventory: &mut Inventory) -> Vec<ItemStack> {
        let mut leftovers = Vec::new();
        match self.kind {
            MenuKind::Player => {
                for slot in 1..5 {
                    let stack = inventory.slot(slot);
                    if !stack.is_empty() {
                        leftovers.push(stack);
                        inventory.set_slot(slot, ItemStack::empty());
                    }
                }
                inventory.set_slot(0, ItemStack::empty());
            }
            kind if kind.is_workstation() => {
                let result = kind.result_slot();
                for (slot, stack) in self.container.iter_mut().enumerate() {
                    if Some(slot) != result && !stack.is_empty() {
                        leftovers.push(*stack);
                    }
                    *stack = ItemStack::empty();
                }
            }
            _ => {}
        }
        leftovers
    }

    /// Cocina de un horno (para quien necesite saber el tipo).
    pub fn cooking_kind(&self) -> Option<CookingKind> {
        match self.kind {
            MenuKind::Furnace(kind) => Some(kind),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::components::ComponentsRef;
    use crate::domain::crafting::{Ingredient, Recipe, RecipeEntry, Template};
    use mc_registry::domain::item_registry::item_id;

    fn id(name: &str) -> i32 {
        item_id(name).unwrap()
    }

    fn empty_inventory() -> Inventory {
        let mut inventory = Inventory::starting();
        for slot in 0..46 {
            inventory.set_slot(slot, ItemStack::empty());
        }
        inventory
    }

    fn planks_recipes() -> Recipes {
        Recipes::new(vec![RecipeEntry {
            id: "minecraft:oak_planks".into(),
            group: "planks".into(),
            category: "building".into(),
            show_notification: true,
            recipe: Recipe::Shapeless {
                ingredients: vec![Ingredient::new(vec![id("oak_log")])],
                result: Template {
                    item_id: id("oak_planks"),
                    count: 4,
                    components: ComponentsRef::EMPTY,
                },
            },
        }])
    }

    #[test]
    fn the_2x2_grid_crafts_and_consumes() {
        let recipes = planks_recipes();
        let env = MenuEnv {
            recipes: Some(&recipes),
            ..MenuEnv::EMPTY
        };
        let mut inventory = empty_inventory();
        let mut menu = Menu::player();
        inventory.set_carried(ItemStack::new(id("oak_log"), 3));
        menu.click(&env, &mut inventory, 1, 0, ContainerInput::Pickup);
        assert_eq!(inventory.slot(0), ItemStack::new(id("oak_planks"), 4));
        // Coger el resultado gasta un tronco.
        menu.click(&env, &mut inventory, 0, 0, ContainerInput::Pickup);
        assert_eq!(inventory.carried(), ItemStack::new(id("oak_planks"), 4));
        assert_eq!(inventory.slot(1), ItemStack::new(id("oak_log"), 2));
        // Mayús-clic fabrica todo lo que queda.
        inventory.set_carried(ItemStack::empty());
        let outcome = menu.click(&env, &mut inventory, 0, 0, ContainerInput::QuickMove);
        assert!(inventory.slot(1).is_empty());
        assert!(inventory.slot(0).is_empty());
        let crafted: i32 = outcome
            .events
            .iter()
            .map(|event| match event {
                MenuEvent::Crafted { count, .. } => *count,
                _ => 0,
            })
            .sum();
        assert_eq!(crafted, 8);
        assert_eq!(inventory.slot(44), ItemStack::new(id("oak_planks"), 8));
    }

    #[test]
    fn tools_do_not_stack_and_armour_goes_to_its_slot() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::player();
        let pick = ItemStack::one(id("iron_pickaxe"));
        inventory.set_slot(36, pick);
        inventory.set_slot(37, pick);
        inventory.set_carried(pick);
        menu.click(&env, &mut inventory, 36, 0, ContainerInput::Pickup);
        // No se apilan: se intercambian.
        assert_eq!(inventory.slot(36), pick);
        assert_eq!(inventory.carried(), pick);
        inventory.set_carried(ItemStack::empty());
        let helmet = ItemStack::one(id("iron_helmet"));
        inventory.set_slot(20, helmet);
        menu.click(&env, &mut inventory, 20, 0, ContainerInput::QuickMove);
        assert_eq!(inventory.slot(5), helmet);
        // Una piedra no entra en la casilla del casco.
        inventory.set_carried(ItemStack::one(1));
        menu.click(&env, &mut inventory, 6, 0, ContainerInput::Pickup);
        assert!(inventory.slot(6).is_empty());
    }

    #[test]
    fn dragging_spreads_the_cursor_evenly() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::player();
        inventory.set_carried(ItemStack::new(1, 10));
        menu.click(&env, &mut inventory, -999, 0, ContainerInput::QuickCraft); // empieza (izquierdo)
        for slot in [9, 10, 11] {
            menu.click(&env, &mut inventory, slot, 1, ContainerInput::QuickCraft);
        }
        menu.click(&env, &mut inventory, -999, 2, ContainerInput::QuickCraft); // termina
        assert_eq!(inventory.slot(9).count, 3);
        assert_eq!(inventory.slot(10).count, 3);
        assert_eq!(inventory.slot(11).count, 3);
        assert_eq!(inventory.carried().count, 1);
    }

    #[test]
    fn a_chest_menu_moves_between_container_and_player() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::new(MenuKind::Generic { rows: 3 }, 1);
        assert_eq!(menu.len(), 63);
        menu.container[0] = ItemStack::new(1, 40);
        menu.click(&env, &mut inventory, 0, 0, ContainerInput::QuickMove);
        // Al revés: la barra rápida primero, desde el final.
        assert_eq!(inventory.slot(44), ItemStack::new(1, 40));
        assert!(menu.container[0].is_empty());
        // Desde la barra (menú 62 = barra 8) vuelve al cofre.
        menu.click(&env, &mut inventory, 62, 0, ContainerInput::QuickMove);
        assert_eq!(menu.container[0], ItemStack::new(1, 40));
        // Doble clic junta las pilas iguales en el cursor.
        menu.container[5] = ItemStack::new(1, 10);
        inventory.set_carried(ItemStack::new(1, 1));
        menu.click(&env, &mut inventory, 30, 0, ContainerInput::PickupAll);
        assert_eq!(inventory.carried().count, 51);
    }

    #[test]
    fn number_keys_swap_with_the_hotbar_and_offhand() {
        let env = MenuEnv::EMPTY;
        let mut inventory = empty_inventory();
        let mut menu = Menu::new(MenuKind::Generic { rows: 1 }, 2);
        menu.container[3] = ItemStack::new(1, 5);
        menu.click(&env, &mut inventory, 3, 2, ContainerInput::Swap);
        assert_eq!(inventory.slot(38), ItemStack::new(1, 5));
        menu.click(&env, &mut inventory, 3, 2, ContainerInput::Swap);
        menu.click(&env, &mut inventory, 3, 40, ContainerInput::Swap);
        assert_eq!(inventory.slot(45), ItemStack::new(1, 5));
    }
}
