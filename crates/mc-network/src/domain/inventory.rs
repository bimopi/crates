use super::block_palette;
use super::item_stack::ItemStack;

/// Número de casillas del menú del jugador (`InventoryMenu`, id de contenedor 0).
pub const MENU_SLOTS: usize = 46;
/// Tamaño de la barra rápida.
pub const HOTBAR_SIZE: usize = 9;
/// Primera casilla del menú ocupada por la barra rápida.
pub const HOTBAR_MENU_START: usize = 36;
/// Primera casilla del menú ocupada por el inventario principal.
pub const MAIN_MENU_START: usize = 9;
/// Primera casilla del menú ocupada por la armadura (cabeza).
pub const ARMOR_MENU_START: usize = 5;
/// Casilla del menú de la mano secundaria.
pub const OFFHAND_MENU_SLOT: usize = 45;
/// Casilla del menú del resultado de fabricación.
pub const CRAFT_RESULT_SLOT: usize = 0;
/// Primera casilla del menú de la rejilla de fabricación 2x2.
pub const CRAFT_GRID_START: usize = 1;
/// Tamaño del `Inventory` de vanilla, usado por `SetPlayerInventory`.
pub const INVENTORY_SIZE: usize = 41;
/// Tamaño máximo de una pila.
pub const MAX_STACK: i32 = 64;

/// Tipo de clic de contenedor tal como llega en el paquete `ContainerClick`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerInput {
    Pickup,
    QuickMove,
    Swap,
    Clone,
    Throw,
    QuickCraft,
    PickupAll,
}

impl ContainerInput {
    /// Traduce el id del protocolo (0..=6) al tipo de clic; los desconocidos son `Pickup`.
    pub fn from_id(id: i32) -> Self {
        match id {
            0 => Self::Pickup,
            1 => Self::QuickMove,
            2 => Self::Swap,
            3 => Self::Clone,
            4 => Self::Throw,
            5 => Self::QuickCraft,
            6 => Self::PickupAll,
            _ => Self::Pickup,
        }
    }
}

/// Resultado de un clic de contenedor: lo que hay que reenviar al cliente.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClickOutcome {
    /// Casillas del menú cuyo contenido cambió y hay que reenviar.
    pub changed: Vec<usize>,
    pub carried_changed: bool,
    /// Cambió la casilla seleccionada de la barra rápida (el cliente necesita `SetHeldSlot`).
    pub held_changed: bool,
    /// Pilas que deben aparecer como objetos en el suelo (`Throw`).
    pub dropped: Vec<ItemStack>,
}

/// Resultado de `give`: lo que se guardó y lo que hay que reenviar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GiveOutcome {
    /// Verdadero si la pila entera cupo en las 36 casillas del inventario.
    pub stored: bool,
    pub changed: Vec<usize>,
    pub held_changed: bool,
}

/// Inventario del jugador y pila arrastrada por el cursor.
/// `slots` está en orden de menú; la pila arrastrada vive aparte.
#[derive(Debug, Clone)]
pub struct Inventory {
    slots: [ItemStack; MENU_SLOTS],
    selected: usize,
    carried: ItemStack,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::starting()
    }
}

impl Inventory {
    /// 46 casillas del menú rellenas con `block_palette::starting_slots()`,
    /// selección en 0 y cursor vacío.
    pub fn starting() -> Self {
        let mut slots = [ItemStack::empty(); MENU_SLOTS];
        for (index, stack) in block_palette::starting_slots().into_iter().enumerate() {
            if let Some(entry) = slots.get_mut(index) {
                *entry = stack;
            }
        }
        Self {
            slots,
            selected: 0,
            carried: ItemStack::empty(),
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Solo acepta 0..HOTBAR_SIZE. Devuelve verdadero si cambió.
    pub fn set_selected(&mut self, slot: usize) -> bool {
        if slot >= HOTBAR_SIZE || slot == self.selected {
            return false;
        }
        self.selected = slot;
        true
    }

    /// Casilla del menú `HOTBAR_MENU_START + selected`.
    pub fn held(&self) -> ItemStack {
        self.slots[HOTBAR_MENU_START + self.selected]
    }

    pub fn carried(&self) -> ItemStack {
        self.carried
    }

    pub fn set_carried(&mut self, stack: ItemStack) {
        self.carried = stack;
    }

    /// Pila vacía si la casilla está fuera de rango.
    pub fn slot(&self, menu_slot: usize) -> ItemStack {
        self.slots
            .get(menu_slot)
            .copied()
            .unwrap_or_else(ItemStack::empty)
    }

    /// Falso si la casilla está fuera de rango.
    pub fn set_slot(&mut self, menu_slot: usize, stack: ItemStack) -> bool {
        match self.slots.get_mut(menu_slot) {
            Some(entry) => {
                *entry = stack;
                true
            }
            None => false,
        }
    }

    /// Las 46 casillas en orden de menú.
    pub fn menu_slots(&self) -> Vec<ItemStack> {
        self.slots.to_vec()
    }

    pub fn offhand(&self) -> ItemStack {
        self.slots[OFFHAND_MENU_SLOT]
    }

    /// `index`: 0 pies, 1 piernas, 2 pecho, 3 cabeza.
    pub fn armor(&self, index: usize) -> ItemStack {
        match index {
            0..=3 => self.slots[8 - index],
            _ => ItemStack::empty(),
        }
    }

    /// Primera casilla de la barra rápida que contiene el objeto, si existe.
    pub fn hotbar_index_of(&self, item_id: i32) -> Option<usize> {
        (0..HOTBAR_SIZE).find(|&index| {
            let stack = self.slots[HOTBAR_MENU_START + index];
            !stack.is_empty() && stack.item_id == item_id
        })
    }

    /// Aplica un clic de contenedor y devuelve lo que hay que reenviar.
    pub fn click(
        &mut self,
        menu_slot: i16,
        button: i8,
        input: ContainerInput,
        creative: bool,
    ) -> ClickOutcome {
        let held_before = self.held();
        let carried_before = self.carried;
        let mut outcome = ClickOutcome::default();

        let valid = menu_slot >= 0
            && (menu_slot as usize) < MENU_SLOTS
            && (menu_slot as usize) != CRAFT_RESULT_SLOT;

        match input {
            ContainerInput::Pickup => {
                if valid {
                    self.pickup(menu_slot as usize, button, &mut outcome);
                }
            }
            ContainerInput::QuickMove => {
                if valid {
                    self.quick_move(menu_slot as usize, &mut outcome);
                }
            }
            ContainerInput::Swap => {
                if valid {
                    self.swap_with_hotbar(menu_slot as usize, button, &mut outcome);
                }
            }
            ContainerInput::Throw => {
                self.throw(menu_slot, button, &mut outcome);
            }
            ContainerInput::Clone => {
                if creative && valid {
                    self.clone_slot(menu_slot as usize);
                }
            }
            ContainerInput::QuickCraft | ContainerInput::PickupAll => {}
        }

        outcome.carried_changed = self.carried != carried_before;
        outcome.held_changed = self.held() != held_before;
        outcome
    }

    /// Reparte una pila por el inventario: primero las pilas iguales con hueco
    /// (barra rápida y después inventario principal) y luego las casillas vacías.
    pub fn give(&mut self, stack: ItemStack) -> GiveOutcome {
        let mut outcome = GiveOutcome {
            stored: true,
            changed: Vec::new(),
            held_changed: false,
        };
        if stack.is_empty() {
            return outcome;
        }
        let held_before = self.held();
        let order: Vec<usize> = (HOTBAR_MENU_START..HOTBAR_MENU_START + HOTBAR_SIZE)
            .chain(MAIN_MENU_START..HOTBAR_MENU_START)
            .collect();
        let leftover = self.merge_into(stack, &order, &mut outcome.changed);
        outcome.stored = leftover.is_empty();
        outcome.held_changed = self.held() != held_before;
        outcome
    }

    /// Casilla del menú -> índice del `Inventory` de vanilla, o `None`.
    pub fn menu_to_inventory(menu_slot: usize) -> Option<usize> {
        match menu_slot {
            36..=44 => Some(menu_slot - HOTBAR_MENU_START),
            9..=35 => Some(menu_slot),
            8 => Some(36),
            7 => Some(37),
            6 => Some(38),
            5 => Some(39),
            45 => Some(40),
            _ => None,
        }
    }

    /// Casilla del menú -> ordinal de `EquipmentSlot` para `SetEquipment`:
    /// 5 -> 5 (cabeza), 6 -> 4 (pecho), 7 -> 3 (piernas), 8 -> 2 (pies), 45 -> 1 (mano secundaria).
    pub fn equipment_ordinal(menu_slot: usize) -> Option<u8> {
        match menu_slot {
            5 => Some(5),
            6 => Some(4),
            7 => Some(3),
            8 => Some(2),
            45 => Some(1),
            _ => None,
        }
    }

    fn pickup(&mut self, slot: usize, button: i8, outcome: &mut ClickOutcome) {
        if button == 0 {
            self.pickup_left(slot, outcome);
        } else if button == 1 {
            self.pickup_right(slot, outcome);
        }
    }

    /// Botón izquierdo: coger todo, soltar todo, apilar o intercambiar.
    fn pickup_left(&mut self, slot: usize, outcome: &mut ClickOutcome) {
        let target = self.slots[slot];
        if self.carried.is_empty() {
            if !target.is_empty() {
                self.carried = target;
                self.slots[slot] = ItemStack::empty();
                outcome.changed.push(slot);
            }
        } else if target.is_empty() {
            self.slots[slot] = self.carried;
            self.carried = ItemStack::empty();
            outcome.changed.push(slot);
        } else if target.item_id == self.carried.item_id {
            let room = MAX_STACK - target.count;
            let moved = self.carried.count.min(room);
            if moved > 0 {
                self.slots[slot].count = target.count + moved;
                self.carried.count -= moved;
                if self.carried.count <= 0 {
                    self.carried = ItemStack::empty();
                }
                outcome.changed.push(slot);
            }
        } else {
            self.slots[slot] = self.carried;
            self.carried = target;
            outcome.changed.push(slot);
        }
    }

    /// Botón derecho: coger la mitad, o soltar de uno en uno.
    fn pickup_right(&mut self, slot: usize, outcome: &mut ClickOutcome) {
        let target = self.slots[slot];
        if self.carried.is_empty() {
            if !target.is_empty() {
                let take = (target.count + 1) / 2;
                self.carried = ItemStack {
                    count: take,
                    item_id: target.item_id,
                };
                let remaining = target.count - take;
                if remaining <= 0 {
                    self.slots[slot] = ItemStack::empty();
                } else {
                    self.slots[slot].count = remaining;
                }
                outcome.changed.push(slot);
            }
        } else if target.is_empty() {
            self.slots[slot] = ItemStack::one(self.carried.item_id);
            self.carried.count -= 1;
            if self.carried.count <= 0 {
                self.carried = ItemStack::empty();
            }
            outcome.changed.push(slot);
        } else if target.item_id == self.carried.item_id && target.count < MAX_STACK {
            self.slots[slot].count += 1;
            self.carried.count -= 1;
            if self.carried.count <= 0 {
                self.carried = ItemStack::empty();
            }
            outcome.changed.push(slot);
        }
    }

    /// Tecla numérica: intercambia la casilla clicada con la barra rápida.
    fn swap_with_hotbar(&mut self, slot: usize, button: i8, outcome: &mut ClickOutcome) {
        if !(0..HOTBAR_SIZE as i8).contains(&button) {
            return;
        }
        let hotbar_slot = HOTBAR_MENU_START + button as usize;
        if hotbar_slot == slot {
            return;
        }
        self.slots.swap(slot, hotbar_slot);
        outcome.changed.push(slot);
        outcome.changed.push(hotbar_slot);
    }

    /// Mayús-clic: mueve la pila a otra región del menú.
    fn quick_move(&mut self, slot: usize, outcome: &mut ClickOutcome) {
        let stack = self.slots[slot];
        if stack.is_empty() {
            return;
        }
        let order: Vec<usize> = if (HOTBAR_MENU_START..HOTBAR_MENU_START + HOTBAR_SIZE).contains(&slot)
        {
            (MAIN_MENU_START..HOTBAR_MENU_START).collect()
        } else if (MAIN_MENU_START..HOTBAR_MENU_START).contains(&slot) {
            (HOTBAR_MENU_START..HOTBAR_MENU_START + HOTBAR_SIZE).collect()
        } else if (ARMOR_MENU_START..MAIN_MENU_START).contains(&slot) || slot == OFFHAND_MENU_SLOT {
            (MAIN_MENU_START..HOTBAR_MENU_START + HOTBAR_SIZE).collect()
        } else {
            return;
        };
        let leftover = self.merge_into(stack, &order, &mut outcome.changed);
        if leftover != stack {
            self.slots[slot] = leftover;
            outcome.changed.push(slot);
        }
    }

    /// Tira uno o toda la pila. Con `menu_slot < 0` (fuera de la ventana) tira del cursor.
    fn throw(&mut self, menu_slot: i16, button: i8, outcome: &mut ClickOutcome) {
        if menu_slot < 0 {
            if !self.carried.is_empty() {
                let amount = if button == 1 { self.carried.count } else { 1 };
                outcome.dropped.push(ItemStack {
                    count: amount,
                    item_id: self.carried.item_id,
                });
                self.carried.count -= amount;
                if self.carried.count <= 0 {
                    self.carried = ItemStack::empty();
                }
            }
            return;
        }
        let slot = menu_slot as usize;
        if slot >= MENU_SLOTS || slot == CRAFT_RESULT_SLOT {
            return;
        }
        let target = self.slots[slot];
        if target.is_empty() {
            return;
        }
        let amount = if button == 1 { target.count } else { 1 };
        outcome.dropped.push(ItemStack {
            count: amount,
            item_id: target.item_id,
        });
        let remaining = target.count - amount;
        if remaining <= 0 {
            self.slots[slot] = ItemStack::empty();
        } else {
            self.slots[slot].count = remaining;
        }
        outcome.changed.push(slot);
    }

    /// Clon creativo: llena el cursor con una pila completa del objeto clicado.
    fn clone_slot(&mut self, slot: usize) {
        if !self.carried.is_empty() {
            return;
        }
        let target = self.slots[slot];
        if target.is_empty() {
            return;
        }
        self.carried = ItemStack {
            count: MAX_STACK,
            item_id: target.item_id,
        };
    }

    /// Reparte `stack` por las casillas de `order`: primero las pilas iguales con
    /// hueco y luego las vacías. Devuelve lo que no cupo.
    fn merge_into(&mut self, stack: ItemStack, order: &[usize], changed: &mut Vec<usize>) -> ItemStack {
        let item_id = stack.item_id;
        let mut remaining = stack.count;

        for &index in order {
            if remaining <= 0 {
                break;
            }
            let target = self.slots[index];
            if target.is_empty() || target.item_id != item_id {
                continue;
            }
            let room = MAX_STACK - target.count;
            if room <= 0 {
                continue;
            }
            let moved = remaining.min(room);
            self.slots[index].count = target.count + moved;
            remaining -= moved;
            changed.push(index);
        }

        for &index in order {
            if remaining <= 0 {
                break;
            }
            if !self.slots[index].is_empty() {
                continue;
            }
            self.slots[index] = ItemStack {
                count: remaining,
                item_id,
            };
            remaining = 0;
            changed.push(index);
        }

        if remaining <= 0 {
            ItemStack::empty()
        } else {
            ItemStack {
                count: remaining,
                item_id,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(inventory.carried(), ItemStack { count: 32, item_id: 1 });
        assert_eq!(inventory.slot(36), ItemStack { count: 32, item_id: 1 });

        inventory.click(20, 1, ContainerInput::Pickup, false);
        assert_eq!(inventory.slot(20), ItemStack::one(1));
        assert_eq!(inventory.carried(), ItemStack { count: 31, item_id: 1 });
    }

    #[test]
    fn left_click_merges_onto_a_same_item_stack() {
        let mut inventory = Inventory::starting();
        inventory.set_slot(36, ItemStack { count: 10, item_id: 1 });
        inventory.set_slot(37, ItemStack { count: 20, item_id: 1 });
        inventory.set_carried(ItemStack { count: 10, item_id: 1 });
        inventory.click(37, 0, ContainerInput::Pickup, false);
        assert_eq!(inventory.slot(37), ItemStack { count: 30, item_id: 1 });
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

        inventory.set_slot(20, ItemStack { count: 5, item_id: 7 });
        let outcome = inventory.click(20, 0, ContainerInput::Throw, false);
        assert_eq!(outcome.dropped, vec![ItemStack::one(7)]);
        assert_eq!(inventory.slot(20), ItemStack { count: 4, item_id: 7 });

        inventory.set_carried(ItemStack { count: 3, item_id: 5 });
        let outcome = inventory.click(-999, 0, ContainerInput::Throw, false);
        assert_eq!(outcome.dropped, vec![ItemStack::one(5)]);
        assert_eq!(inventory.carried(), ItemStack { count: 2, item_id: 5 });
        assert!(outcome.carried_changed);
    }

    #[test]
    fn give_fills_existing_then_empty_and_reports_full() {
        let mut inventory = Inventory::starting();
        inventory.set_slot(36, ItemStack { count: 60, item_id: 1 });
        let outcome = inventory.give(ItemStack { count: 10, item_id: 1 });
        assert_eq!(inventory.slot(36), ItemStack::of(1));
        assert_eq!(inventory.slot(18), ItemStack { count: 6, item_id: 1 });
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
