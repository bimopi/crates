
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_or_restored_inventory_does_not_add_a_test_kit() {
        let mut inventory = Inventory::default();
        assert_eq!(inventory.menu_slots(), vec![ItemStack::empty(); MENU_SLOTS]);
        assert!(inventory.held().is_empty() && inventory.carried().is_empty());
        // Cargar una casilla guardada no repone las demás.
        assert!(inventory.set_slot(MAIN_MENU_START, ItemStack::new(1, 3)));
        assert_eq!(
            inventory
                .menu_slots()
                .iter()
                .filter(|stack| !stack.is_empty())
                .count(),
            1
        );
    }

    #[test]
    fn starting_layout_has_46_slots_and_the_palette_hotbar() {
        let inventory = Inventory::starting();
        assert_eq!(inventory.menu_slots().len(), MENU_SLOTS);
        assert_eq!(inventory.menu_slots(), block_palette::starting_slots());
        assert_eq!(inventory.selected(), 0);
        assert!(inventory.carried().is_empty());
        assert_eq!(inventory.held(), ItemStack::of(1));
        assert!(inventory.offhand().is_empty());
    }

    #[test]
    fn left_click_picks_up_and_places_a_stack() {
        let mut inventory = Inventory::starting();
        let outcome = inventory.click(36, 0, ContainerInput::Pickup, false);
        assert!(inventory.slot(36).is_empty());
        assert_eq!(inventory.carried(), ItemStack::of(1));
        assert_eq!(outcome.changed, vec![36]);
        assert!(outcome.carried_changed);
        assert!(outcome.held_changed);

        let outcome = inventory.click(20, 0, ContainerInput::Pickup, false);
        assert_eq!(inventory.slot(20), ItemStack::of(1));
        assert!(inventory.carried().is_empty());
        assert_eq!(outcome.changed, vec![20]);
        assert!(outcome.carried_changed);
        assert!(!outcome.held_changed);
    }

    #[test]
    fn right_click_takes_half_and_places_one() {
        let mut inventory = Inventory::starting();
        inventory.click(36, 1, ContainerInput::Pickup, false);
        assert_eq!(inventory.carried(), ItemStack::new(1, 32));
        assert_eq!(inventory.slot(36), ItemStack::new(1, 32));

        inventory.click(20, 1, ContainerInput::Pickup, false);
        assert_eq!(inventory.slot(20), ItemStack::one(1));
        assert_eq!(inventory.carried(), ItemStack::new(1, 31));
    }

    #[test]
    fn left_click_merges_onto_a_same_item_stack() {
        let mut inventory = Inventory::starting();
        inventory.set_slot(36, ItemStack::new(1, 10));
        inventory.set_slot(37, ItemStack::new(1, 20));
        inventory.set_carried(ItemStack::new(1, 10));
        inventory.click(37, 0, ContainerInput::Pickup, false);
        assert_eq!(inventory.slot(37), ItemStack::new(1, 30));
        assert!(inventory.carried().is_empty());
    }

    #[test]
    fn left_click_swaps_two_different_items() {
        let mut inventory = Inventory::starting();
        inventory.click(36, 0, ContainerInput::Pickup, false);
        inventory.click(37, 0, ContainerInput::Pickup, false);
        assert_eq!(inventory.slot(37), ItemStack::of(1));
        assert_eq!(inventory.carried(), ItemStack::of(54));
    }

    #[test]
    fn number_key_swaps_with_the_hotbar() {
        let mut inventory = Inventory::starting();
        let stone = inventory.slot(36);
        let main = inventory.slot(9);
        inventory.click(9, 0, ContainerInput::Swap, false);
        assert_eq!(inventory.slot(9), stone);
        assert_eq!(inventory.slot(36), main);
    }

    #[test]
    fn quick_move_moves_between_main_and_hotbar() {
        let mut inventory = Inventory::starting();
        inventory.set_slot(44, ItemStack::empty());
        inventory.set_slot(18, ItemStack::one(999));

        let outcome = inventory.click(18, 0, ContainerInput::QuickMove, false);
        assert_eq!(inventory.slot(44), ItemStack::one(999));
        assert!(inventory.slot(18).is_empty());
        assert!(outcome.changed.contains(&44));
        assert!(outcome.changed.contains(&18));

        inventory.click(44, 0, ContainerInput::QuickMove, false);
        assert_eq!(inventory.slot(18), ItemStack::one(999));
        assert!(inventory.slot(44).is_empty());
    }

    #[test]
    fn throw_drops_the_stack_and_clears_the_slot() {
        let mut inventory = Inventory::starting();
        let outcome = inventory.click(36, 1, ContainerInput::Throw, false);
        assert_eq!(outcome.dropped, vec![ItemStack::of(1)]);
        assert!(inventory.slot(36).is_empty());
        assert!(outcome.held_changed);

        inventory.set_slot(20, ItemStack::new(7, 5));
        let outcome = inventory.click(20, 0, ContainerInput::Throw, false);
        assert_eq!(outcome.dropped, vec![ItemStack::one(7)]);
        assert_eq!(inventory.slot(20), ItemStack::new(7, 4));

        inventory.set_carried(ItemStack::new(5, 3));
        // Fuera de la ventana, el botón derecho tira uno del cursor.
        let outcome = inventory.click(-999, 1, ContainerInput::Pickup, false);
        assert_eq!(outcome.dropped, vec![ItemStack::one(5)]);
        assert_eq!(inventory.carried(), ItemStack::new(5, 2));
        assert!(outcome.carried_changed);
    }

    #[test]
    fn give_fills_existing_then_empty_and_reports_full() {
        let mut inventory = Inventory::starting();
        inventory.set_slot(36, ItemStack::new(1, 60));
        let outcome = inventory.give(ItemStack::new(1, 10));
        assert_eq!(inventory.slot(36), ItemStack::of(1));
        assert_eq!(inventory.slot(18), ItemStack::new(1, 6));
        assert!(outcome.stored);
        assert!(outcome.changed.contains(&36));
        assert!(outcome.changed.contains(&18));
        assert!(outcome.held_changed);

        let mut inventory = Inventory::starting();
        for index in (MAIN_MENU_START..HOTBAR_MENU_START)
            .chain(HOTBAR_MENU_START..HOTBAR_MENU_START + HOTBAR_SIZE)
        {
            inventory.set_slot(index, ItemStack::of(999));
        }
        let outcome = inventory.give(ItemStack::one(123));
        assert!(!outcome.stored);
        assert!(outcome.changed.is_empty());
        assert!(!outcome.held_changed);
    }

    #[test]
    fn menu_slot_mappings_match_vanilla() {
        assert_eq!(Inventory::menu_to_inventory(36), Some(0));
        assert_eq!(Inventory::menu_to_inventory(44), Some(8));
        assert_eq!(Inventory::menu_to_inventory(9), Some(9));
        assert_eq!(Inventory::menu_to_inventory(35), Some(35));
        assert_eq!(Inventory::menu_to_inventory(8), Some(36));
        assert_eq!(Inventory::menu_to_inventory(7), Some(37));
        assert_eq!(Inventory::menu_to_inventory(6), Some(38));
        assert_eq!(Inventory::menu_to_inventory(5), Some(39));
        assert_eq!(Inventory::menu_to_inventory(45), Some(40));
        assert_eq!(Inventory::menu_to_inventory(0), None);
        assert_eq!(Inventory::menu_to_inventory(1), None);
        assert_eq!(Inventory::menu_to_inventory(46), None);

        assert_eq!(Inventory::equipment_ordinal(5), Some(5));
        assert_eq!(Inventory::equipment_ordinal(6), Some(4));
        assert_eq!(Inventory::equipment_ordinal(7), Some(3));
        assert_eq!(Inventory::equipment_ordinal(8), Some(2));
        assert_eq!(Inventory::equipment_ordinal(45), Some(1));
        assert_eq!(Inventory::equipment_ordinal(9), None);
        assert_eq!(Inventory::equipment_ordinal(0), None);
    }

    #[test]
    fn container_input_ids_map_to_the_protocol() {
        assert_eq!(ContainerInput::from_id(0), ContainerInput::Pickup);
        assert_eq!(ContainerInput::from_id(1), ContainerInput::QuickMove);
        assert_eq!(ContainerInput::from_id(2), ContainerInput::Swap);
        assert_eq!(ContainerInput::from_id(3), ContainerInput::Clone);
        assert_eq!(ContainerInput::from_id(4), ContainerInput::Throw);
        assert_eq!(ContainerInput::from_id(5), ContainerInput::QuickCraft);
        assert_eq!(ContainerInput::from_id(6), ContainerInput::PickupAll);
        assert_eq!(ContainerInput::from_id(99), ContainerInput::Pickup);
    }

    #[test]
    fn invalid_slots_and_crafting_result_are_ignored() {
        let mut inventory = Inventory::starting();
        inventory.set_carried(ItemStack::one(1));
        assert_eq!(
            inventory.click(-1, 0, ContainerInput::Pickup, false),
            ClickOutcome::default()
        );
        assert_eq!(
            inventory.click(46, 0, ContainerInput::Pickup, false),
            ClickOutcome::default()
        );
        assert_eq!(
            inventory.click(0, 0, ContainerInput::Pickup, false),
            ClickOutcome::default()
        );
        assert_eq!(inventory.carried(), ItemStack::one(1));
    }

    #[test]
    fn creative_clone_fills_carried_from_a_slot() {
        let mut inventory = Inventory::starting();
        let outcome = inventory.click(36, 0, ContainerInput::Clone, true);
        assert_eq!(inventory.carried(), ItemStack::of(1));
        assert!(outcome.carried_changed);
        assert!(outcome.changed.is_empty());

        let mut inventory = Inventory::starting();
        inventory.click(36, 0, ContainerInput::Clone, false);
        assert!(inventory.carried().is_empty());
    }

    #[test]
    fn armor_selection_and_hotbar_lookup_work() {
        let mut inventory = Inventory::starting();
        inventory.set_slot(5, ItemStack::one(300));
        assert_eq!(inventory.armor(3), ItemStack::one(300));
        assert!(inventory.armor(4).is_empty());
        inventory.set_slot(8, ItemStack::one(301));
        assert_eq!(inventory.armor(0), ItemStack::one(301));

        assert!(inventory.set_selected(3));
        assert_eq!(inventory.selected(), 3);
        assert!(!inventory.set_selected(3));
        assert!(!inventory.set_selected(9));
        assert_eq!(inventory.held(), inventory.slot(HOTBAR_MENU_START + 3));

        assert_eq!(inventory.hotbar_index_of(1), Some(0));
        assert_eq!(inventory.hotbar_index_of(54), Some(1));
        assert_eq!(inventory.hotbar_index_of(12345), None);
    }
}
