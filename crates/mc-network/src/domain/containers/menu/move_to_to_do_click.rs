impl Menu {

    /// `moveItemStackTo`: reparte `stack` por `[start, end)`; devuelve si movió algo.
    fn move_to(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        stack: &mut ItemStack,
        start: usize,
        end: usize,
        backwards: bool,
    ) -> bool {
        let mut changed = false;
        let order: Vec<usize> = if backwards {
            (start..end).rev().collect()
        } else {
            (start..end).collect()
        };
        if stack.max_stack_size() > 1 {
            for &slot in &order {
                if stack.is_empty() {
                    break;
                }
                let target = self.get(inventory, slot);
                if target.is_empty() || !target.same_item_components(*stack) {
                    continue;
                }
                let limit = self.slot_limit(slot, target);
                let total = target.count + stack.count;
                if total <= limit {
                    *stack = ItemStack::empty();
                    self.set(inventory, slot, target.with_count(total));
                    changed = true;
                } else if target.count < limit {
                    *stack = stack.shrink(limit - target.count);
                    self.set(inventory, slot, target.with_count(limit));
                    changed = true;
                }
            }
        }
        if !stack.is_empty() {
            for &slot in &order {
                let target = self.get(inventory, slot);
                if target.is_empty() && self.may_place(env, slot, *stack) {
                    let moved = stack.count.min(self.slot_limit(slot, *stack));
                    self.set(inventory, slot, stack.with_count(moved));
                    *stack = stack.shrink(moved);
                    changed = true;
                    break;
                }
            }
        }
        changed
    }

    /// `quickMoveStack` de cada menú. Devuelve la pila de partida, o vacía si no se movió.
    fn quick_move(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: usize,
        outcome: &mut MenuOutcome,
    ) -> ItemStack {
        let original = self.get(inventory, slot);
        if original.is_empty() {
            return ItemStack::empty();
        }
        let mut stack = original;
        let (player_start, player_end) = self.player_range();
        let hotbar_start = player_end - 9;
        let in_player = slot >= player_start && slot < player_end;
        // En el menú propio, la armadura y la mano secundaria también son "del contenedor".
        let moved = match self.kind {
            MenuKind::Player => self.quick_move_player(env, inventory, slot, &mut stack),
            _ if self.is_result(slot) => {
                self.move_to(env, inventory, &mut stack, player_start, player_end, true)
            }
            _ if !in_player => self.move_to(
                env,
                inventory,
                &mut stack,
                player_start,
                player_end,
                matches!(
                    self.kind,
                    MenuKind::Generic { .. }
                        | MenuKind::Generic3x3
                        | MenuKind::Hopper
                        | MenuKind::ShulkerBox
                ),
            ),
            _ => {
                let targets = self.quick_move_targets(env, stack);
                let mut moved = false;
                for (start, end) in targets {
                    if self.move_to(env, inventory, &mut stack, start, end, false) {
                        moved = true;
                        break;
                    }
                }
                if !moved
                    && !self.kind.is_workstation()
                    && matches!(
                        self.kind,
                        MenuKind::Generic { .. }
                            | MenuKind::Generic3x3
                            | MenuKind::Hopper
                            | MenuKind::ShulkerBox
                    )
                {
                    false
                } else if !moved {
                    // Entre el inventario y la barra rápida.
                    if slot < hotbar_start {
                        self.move_to(env, inventory, &mut stack, hotbar_start, player_end, false)
                    } else {
                        self.move_to(
                            env,
                            inventory,
                            &mut stack,
                            player_start,
                            hotbar_start,
                            false,
                        )
                    }
                } else {
                    true
                }
            }
        };
        if !moved {
            return ItemStack::empty();
        }
        if self.is_result(slot) {
            // El resultado se ha cogido entero: lo que no cupo cae al suelo.
            self.set(inventory, slot, ItemStack::empty());
            let taken = original.shrink(stack.count);
            self.on_take(env, inventory, slot, original, outcome);
            if !stack.is_empty() {
                outcome.dropped.push(stack);
            }
            let _ = taken;
        } else {
            self.set(inventory, slot, stack);
            if stack.count == original.count {
                return ItemStack::empty();
            }
            let taken = original.shrink(stack.count);
            self.on_take(env, inventory, slot, taken, outcome);
        }
        original
    }

    /// Adónde va una pila del inventario con mayús-clic, según el menú.
    fn quick_move_targets(&self, env: &MenuEnv, stack: ItemStack) -> Vec<(usize, usize)> {
        let n = self.container.len();
        match self.kind {
            MenuKind::Generic { .. }
            | MenuKind::Generic3x3
            | MenuKind::Hopper
            | MenuKind::ShulkerBox => {
                vec![(0, n)]
            }
            MenuKind::Crafting => vec![(1, 10)],
            MenuKind::Furnace(kind) => {
                if env
                    .recipes
                    .is_some_and(|recipes| recipes.is_cookable(kind, stack))
                {
                    vec![(0, 1)]
                } else if stack.properties().fuel > 0 {
                    vec![(1, 2)]
                } else {
                    Vec::new()
                }
            }
            MenuKind::Enchantment => {
                if item_name(stack.item_id) == Some("lapis_lazuli") {
                    vec![(1, 2)]
                } else {
                    vec![(0, 1)]
                }
            }
            MenuKind::Brewing => (0..5)
                .filter(|slot| self.may_place(env, *slot, stack))
                .map(|slot| (slot, slot + 1))
                .collect(),
            _ => (0..n)
                .filter(|slot| !self.is_result(*slot) && self.may_place(env, *slot, stack))
                .map(|slot| (slot, slot + 1))
                .collect(),
        }
    }

    /// `InventoryMenu.quickMoveStack`.
    fn quick_move_player(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: usize,
        stack: &mut ItemStack,
    ) -> bool {
        let armor_slot = match stack.properties().slot {
            Some(EquipSlot::Head) => Some(5),
            Some(EquipSlot::Chest) => Some(6),
            Some(EquipSlot::Legs) => Some(7),
            Some(EquipSlot::Feet) => Some(8),
            _ => None,
        };
        let offhand_item = stack.properties().slot == Some(EquipSlot::Offhand);
        match slot {
            0 => self.move_to(env, inventory, stack, 9, 45, true),
            1..=8 => self.move_to(env, inventory, stack, 9, 45, false),
            _ if armor_slot.is_some_and(|pos| self.get(inventory, pos).is_empty()) => {
                let pos = armor_slot.unwrap_or(5);
                self.move_to(env, inventory, stack, pos, pos + 1, false)
            }
            _ if offhand_item && self.get(inventory, OFFHAND_MENU_SLOT).is_empty() => {
                self.move_to(env, inventory, stack, 45, 46, false)
            }
            9..=35 => self.move_to(env, inventory, stack, 36, 45, false),
            36..=44 => self.move_to(env, inventory, stack, 9, 36, false),
            _ => self.move_to(env, inventory, stack, 9, 45, false),
        }
    }

    fn reset_quickcraft(&mut self) {
        self.quickcraft_status = 0;
        self.quickcraft_slots.clear();
    }

    /// Aplica un clic. `slot == -999` es fuera de la ventana.
    pub fn click(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot: i16,
        button: i8,
        input: ContainerInput,
    ) -> MenuOutcome {
        let mut outcome = MenuOutcome::default();
        let len = self.len() as i32;
        let slot_index = i32::from(slot);
        if slot_index != -999 && !(-1..len).contains(&slot_index) {
            return outcome;
        }
        let button = i32::from(button);
        self.do_click(env, inventory, slot_index, button, input, &mut outcome);
        self.refresh(env, inventory);
        outcome
    }

    fn do_click(
        &mut self,
        env: &MenuEnv,
        inventory: &mut Inventory,
        slot_index: i32,
        button: i32,
        input: ContainerInput,
        outcome: &mut MenuOutcome,
    ) {
        if input == ContainerInput::QuickCraft {
            self.quick_craft(env, inventory, slot_index, button, outcome);
            return;
        }
        if self.quickcraft_status != 0 {
            self.reset_quickcraft();
            return;
        }
        let carried = inventory.carried();
        match input {
            ContainerInput::Pickup | ContainerInput::QuickMove if button == 0 || button == 1 => {
                let primary = button == 0;
                if slot_index == -999 {
                    if !carried.is_empty() {
                        if primary {
                            outcome.dropped.push(carried);
                            inventory.set_carried(ItemStack::empty());
                        } else {
                            outcome.dropped.push(carried.with_count(1));
                            inventory.set_carried(carried.shrink(1));
                        }
                    }
                    return;
                }
                if slot_index < 0 {
                    return;
                }
                let slot = slot_index as usize;
                if input == ContainerInput::QuickMove {
                    if !self.may_pickup(env, inventory, slot) {
                        return;
                    }
                    let mut moved = self.quick_move(env, inventory, slot, outcome);
                    // El resultado de fabricar se recalcula entre una vuelta y otra.
                    self.refresh(env, inventory);
                    let mut guard = 0;
                    while !moved.is_empty()
                        && self.get(inventory, slot).item_id == moved.item_id
                        && !self.get(inventory, slot).is_empty()
                        && guard < 128
                    {
                        moved = self.quick_move(env, inventory, slot, outcome);
                        self.refresh(env, inventory);
                        guard += 1;
                    }
                    return;
                }
                let clicked = self.get(inventory, slot);
                if clicked.is_empty() {
                    if !carried.is_empty() {
                        let amount = if primary { carried.count } else { 1 };
                        let left = self.safe_insert(env, inventory, slot, carried, amount);
                        inventory.set_carried(left);
                    }
                } else if self.may_pickup(env, inventory, slot) {
                    if carried.is_empty() {
                        let amount = if primary {
                            clicked.count
                        } else {
                            (clicked.count + 1) / 2
                        };
                        if let Some(taken) = self.try_remove(env, inventory, slot, amount, i32::MAX)
                        {
                            inventory.set_carried(taken);
                            self.on_take(env, inventory, slot, taken, outcome);
                        }
                    } else if self.may_place(env, slot, carried) {
                        if clicked.same_item_components(carried) {
                            let amount = if primary { carried.count } else { 1 };
                            let left = self.safe_insert(env, inventory, slot, carried, amount);
                            inventory.set_carried(left);
                        } else if carried.count <= self.slot_limit(slot, carried) {
                            inventory.set_carried(clicked);
                            self.set(inventory, slot, carried);
                        }
                    } else if clicked.same_item_components(carried) {
                        let room = carried.max_stack_size() - carried.count;
                        if let Some(taken) =
                            self.try_remove(env, inventory, slot, clicked.count, room)
                        {
                            inventory.set_carried(carried.with_count(carried.count + taken.count));
                            self.on_take(env, inventory, slot, taken, outcome);
                        }
                    }
                }
            }
            ContainerInput::Swap if (0..9).contains(&button) || button == 40 => {
                if slot_index < 0 {
                    return;
                }
                let slot = slot_index as usize;
                let source_slot = if button == 40 {
                    OFFHAND_MENU_SLOT
                } else {
                    HOTBAR_MENU_START + button as usize
                };
                let source = inventory.slot(source_slot);
                let target = self.get(inventory, slot);
                if source.is_empty() && target.is_empty() {
                    return;
                }
                if self.player_slot(slot) == Some(source_slot) {
                    return;
                }
                if source.is_empty() {
                    if self.may_pickup(env, inventory, slot) {
                        inventory.set_slot(source_slot, target);
                        self.set(inventory, slot, ItemStack::empty());
                        self.on_take(env, inventory, slot, target, outcome);
                    }
                } else if target.is_empty() {
                    if self.may_place(env, slot, source) {
                        let limit = self.slot_limit(slot, source);
                        if source.count > limit {
                            self.set(inventory, slot, source.with_count(limit));
                            inventory.set_slot(source_slot, source.shrink(limit));
                        } else {
                            inventory.set_slot(source_slot, ItemStack::empty());
                            self.set(inventory, slot, source);
                        }
                    }
                } else if self.may_pickup(env, inventory, slot) && self.may_place(env, slot, source)
                {
                    let limit = self.slot_limit(slot, source);
                    if source.count > limit {
                        self.set(inventory, slot, source.with_count(limit));
                        inventory.set_slot(source_slot, source.shrink(limit));
                        self.on_take(env, inventory, slot, target, outcome);
                        if !inventory.give(target).stored {
                            outcome.dropped.push(target);
                        }
                    } else {
                        inventory.set_slot(source_slot, target);
                        self.set(inventory, slot, source);
                        self.on_take(env, inventory, slot, target, outcome);
                    }
                }
            }
            ContainerInput::Clone => {
                if env.creative && carried.is_empty() && slot_index >= 0 {
                    let stack = self.get(inventory, slot_index as usize);
                    if !stack.is_empty() {
                        inventory.set_carried(stack.with_count(stack.max_stack_size()));
                    }
                }
            }
            ContainerInput::Throw => {
                if !carried.is_empty() || slot_index < 0 {
                    return;
                }
                let slot = slot_index as usize;
                let amount = if button == 0 {
                    1
                } else {
                    self.get(inventory, slot).count
                };
                let mut guard = 0;
                while let Some(taken) = self.try_remove(env, inventory, slot, amount, i32::MAX) {
                    self.on_take(env, inventory, slot, taken, outcome);
                    outcome.dropped.push(taken);
                    guard += 1;
                    if button == 0 || guard > 64 {
                        break;
                    }
                    self.refresh(env, inventory);
                    if self.get(inventory, slot).item_id != taken.item_id {
                        break;
                    }
                }
            }
            ContainerInput::PickupAll => {
                if slot_index < 0 || carried.is_empty() {
                    return;
                }
                let slot = slot_index as usize;
                let clicked = self.get(inventory, slot);
                if !clicked.is_empty() && self.may_pickup(env, inventory, slot) {
                    return;
                }
                let len = self.len();
                let order: Vec<usize> = if button == 0 {
                    (0..len).collect()
                } else {
                    (0..len).rev().collect()
                };
                let mut carried = carried;
                for pass in 0..2 {
                    for &index in &order {
                        if carried.count >= carried.max_stack_size() {
                            break;
                        }
                        let target = self.get(inventory, index);
                        if target.is_empty()
                            || !target.same_item_components(carried)
                            || self.is_result(index)
                            || !self.may_pickup(env, inventory, index)
                        {
                            continue;
                        }
                        if pass == 0 && target.count == target.max_stack_size() {
                            continue;
                        }
                        let room = carried.max_stack_size() - carried.count;
                        if let Some(taken) =
                            self.try_remove(env, inventory, index, target.count, room)
                        {
                            self.on_take(env, inventory, index, taken, outcome);
                            carried = carried.with_count(carried.count + taken.count);
                        }
                    }
                }
                inventory.set_carried(carried);
            }
            _ => {}
        }
    }
}
