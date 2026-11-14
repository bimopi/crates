impl<'a, T, P, E, R, B, D, S> Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    /// Objeto de la mano, o `None` si la casilla está vacía.
    fn held_item(&self) -> Option<i32> {
        let held = self.inventory.held();
        if held.is_empty() {
            None
        } else {
            Some(held.item_id)
        }
    }

    fn next_inventory_state(&mut self) -> i32 {
        self.inventory_state = self.inventory_state.wrapping_add(1);
        self.inventory_state
    }

    fn send_inventory(&mut self) -> Result<(), SessionError> {
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerContent {
            state_id,
            slots: self.inventory.menu_slots(),
        })?;
        self.send(&ClientboundPacket::SetHeldSlot {
            slot: self.inventory.selected() as i32,
        })?;
        self.send(&ClientboundPacket::SetCursorItem {
            item: self.inventory.carried(),
        })
    }

    /// Casilla de menú `SetCreativeSlot` de vanilla: `1..=45`, pila vacía o `count <= 64`.
    /// `slot < 0` tira la pila a los pies del jugador.
    fn handle_creative_slot(&mut self, slot: i16, item: ItemStack) -> Result<(), SessionError> {
        if !item.is_empty() && item.count > inventory::MAX_STACK {
            return Ok(());
        }
        if slot < 0 {
            if !item.is_empty() {
                if let Some(position) = self.feet_block() {
                    self.spawn_drop(position, item)?;
                }
            }
            return Ok(());
        }
        let menu_slot = slot as usize;
        if !(1..=45).contains(&menu_slot) {
            return Ok(());
        }
        self.inventory.set_slot(menu_slot, item);
        self.using_item = None;
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot,
            item,
        })?;
        self.sync_equipment()
    }

    /// Clic del menú del jugador (contenedor 0). Reenvía lo que cambió o resincroniza
    /// entero si el cliente manda un `state_id` viejo, y suelta las pilas tiradas.
    fn handle_container_click(
        &mut self,
        container_id: i32,
        state_id: i32,
        slot: i16,
        button: i8,
        click_type: i32,
    ) -> Result<(), SessionError> {
        if container_id != 0 || self.dead {
            return Ok(());
        }
        let input = ContainerInput::from_id(click_type);
        let outcome = self.inventory.click(slot, button, input, self.creative);
        if outcome.changed.is_empty()
            && outcome.dropped.is_empty()
            && !outcome.carried_changed
            && !outcome.held_changed
        {
            return Ok(());
        }
        self.using_item = None;
        if state_id != self.inventory_state {
            self.send_inventory()?;
        } else {
            let state_id = self.next_inventory_state();
            for menu_slot in &outcome.changed {
                let item = self.inventory.slot(*menu_slot);
                self.send(&ClientboundPacket::SetContainerSlot {
                    state_id,
                    slot: *menu_slot as i16,
                    item,
                })?;
            }
            if outcome.carried_changed {
                self.send(&ClientboundPacket::SetCursorItem {
                    item: self.inventory.carried(),
                })?;
            }
            if outcome.held_changed {
                self.send(&ClientboundPacket::SetHeldSlot {
                    slot: self.inventory.selected() as i32,
                })?;
            }
        }
        if let Some(position) = self.feet_block() {
            for stack in outcome.dropped {
                self.spawn_drop(position, stack)?;
            }
        }
        let touches_equipment = outcome
            .changed
            .iter()
            .any(|menu_slot| (5..=8).contains(menu_slot) || *menu_slot == 45);
        if outcome.held_changed || touches_equipment {
            self.sync_equipment()?;
        }
        Ok(())
    }

    fn feet_block(&self) -> Option<BlockCoord> {
        self.feet()
            .map(|(x, y, z)| BlockCoord::new(x as i32, y as i32, z as i32))
    }

    /// Guarda la equipación en el registro y la anuncia a los demás con los seis
    /// ordinales de `EquipmentSlot`: 0 mano, 1 mano secundaria, 2 pies, 3 piernas,
    /// 4 pecho y 5 cabeza.
    fn sync_equipment(&mut self) -> Result<(), SessionError> {
        let held = self.inventory.held();
        let offhand = self.inventory.offhand();
        let armor = [
            self.inventory.armor(0),
            self.inventory.armor(1),
            self.inventory.armor(2),
            self.inventory.armor(3),
        ];
        self.entities.update_held(self.entity_id, held);
        self.entities.update_equipment(self.entity_id, offhand, armor);
        if self.sent_ready {
            self.broadcast_except(&ClientboundPacket::SetEquipment {
                entity_id: self.entity_id,
                slots: vec![
                    (0, held),
                    (1, offhand),
                    (2, armor[0]),
                    (3, armor[1]),
                    (4, armor[2]),
                    (5, armor[3]),
                ],
            })?;
        }
        Ok(())
    }

    /// Usar el objeto de la mano: comer si es comida; verter el cubo si está lleno.
    fn use_item(&mut self, hand: i32) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let menu_slot = if hand == 1 {
            inventory::OFFHAND_MENU_SLOT
        } else {
            inventory::HOTBAR_MENU_START + self.inventory.selected()
        };
        let stack = self.inventory.slot(menu_slot);
        if hand == 0 && (stack.item_id == WATER_BUCKET || stack.item_id == LAVA_BUCKET) {
            return self.pour_bucket_at_feet(stack.item_id);
        }
        self.start_eating(menu_slot)
    }

    /// Vierte un cubo lleno en la casilla de los pies, si está en aire.
    fn pour_bucket_at_feet(&mut self, item_id: i32) -> Result<(), SessionError> {
        let Some(position) = self.feet_block() else {
            return Ok(());
        };
        if self.block_state(position) != BLOCK_STATE_AIR {
            return Ok(());
        }
        let source = if item_id == WATER_BUCKET {
            fluid::WATER
        } else {
            fluid::LAVA
        };
        if self.change_block(position, source)? {
            self.replace_held(EMPTY_BUCKET)?;
        }
        self.wake_fluid_at(position);
        Ok(())
    }

    /// Sustituye el objeto de la mano por `item_id`, con las mismas unidades, y
    /// reenvía la casilla. Se usa con los cubos, que pasan de lleno a vacío.
    fn replace_held(&mut self, item_id: i32) -> Result<(), SessionError> {
        let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        let count = self.inventory.slot(menu_slot).count.max(1);
        let item = ItemStack { count, item_id };
        self.inventory.set_slot(menu_slot, item);
        self.using_item = None;
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: menu_slot as i16,
            item,
        })?;
        self.sync_equipment()
    }

    /// Empieza a comer la comida de `menu_slot`, si la hay y si se puede comer.
    fn start_eating(&mut self, menu_slot: usize) -> Result<(), SessionError> {
        let stack = self.inventory.slot(menu_slot);
        let Some(food) = food_items::food(stack.item_id) else {
            return Ok(());
        };
        if !survival::can_eat(&self.vitals, food.always_edible) {
            return Ok(());
        }
        self.using_item = Some((Instant::now(), menu_slot as i16));
        Ok(())
    }

    /// Termina de comer cuando pasa `EAT_DURATION`: aplica la comida, gasta un
    /// objeto de la casilla y avisa de la salud y la hambre.
    fn tick_eating(&mut self) -> Result<(), SessionError> {
        if self.dead {
            self.using_item = None;
            return Ok(());
        }
        let Some((started, menu_slot)) = self.using_item else {
            return Ok(());
        };
        if started.elapsed() < survival::EAT_DURATION {
            return Ok(());
        }
        self.using_item = None;
        let menu_slot = menu_slot as usize;
        let stack = self.inventory.slot(menu_slot);
        let Some(food) = food_items::food(stack.item_id) else {
            return Ok(());
        };
        survival::eat(&mut self.vitals, food.nutrition, food.saturation_modifier);
        self.consume_slot(menu_slot)?;
        self.send_health()
    }

    fn consume_held(&mut self) -> Result<(), SessionError> {
        let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        self.consume_slot(menu_slot)
    }

    /// Gasta un objeto de `menu_slot` y reenvía la casilla.
    fn consume_slot(&mut self, menu_slot: usize) -> Result<(), SessionError> {
        let stack = self.inventory.slot(menu_slot);
        if stack.is_empty() {
            return Ok(());
        }
        let item = if stack.count <= 1 {
            ItemStack::empty()
        } else {
            ItemStack {
                count: stack.count - 1,
                item_id: stack.item_id,
            }
        };
        self.inventory.set_slot(menu_slot, item);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: menu_slot as i16,
            item,
        })?;
        self.sync_equipment()
    }

    /// Tira la pila de la mano entera (`whole`) o solo un objeto, desde la
    /// casilla de la barra rápida seleccionada.
    fn drop_held(&mut self, whole: bool) -> Result<(), SessionError> {
        let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        let stack = self.inventory.slot(menu_slot);
        if stack.is_empty() {
            return Ok(());
        }
        let Some(position) = self.feet_block() else {
            return Ok(());
        };
        let amount = if whole { stack.count } else { 1 };
        self.spawn_drop(
            position,
            ItemStack {
                count: amount,
                item_id: stack.item_id,
            },
        )?;
        let remaining = stack.count - amount;
        let item = if remaining <= 0 {
            ItemStack::empty()
        } else {
            ItemStack {
                count: remaining,
                item_id: stack.item_id,
            }
        };
        if item.is_empty() {
            // Como vanilla: si la pila usada se vacía, se deja de comer.
            self.using_item = None;
        }
        self.inventory.set_slot(menu_slot, item);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: menu_slot as i16,
            item,
        })?;
        self.sync_equipment()
    }

    /// Intercambia la casilla seleccionada de la barra rápida con la mano secundaria.
    fn swap_offhand(&mut self) -> Result<(), SessionError> {
        let hotbar_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        let main = self.inventory.slot(hotbar_slot);
        let offhand = self.inventory.slot(inventory::OFFHAND_MENU_SLOT);
        self.inventory.set_slot(hotbar_slot, offhand);
        self.inventory.set_slot(inventory::OFFHAND_MENU_SLOT, main);
        self.using_item = None;
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: hotbar_slot as i16,
            item: offhand,
        })?;
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: inventory::OFFHAND_MENU_SLOT as i16,
            item: main,
        })?;
        self.sync_equipment()
    }

    fn give_item(&mut self, stack: ItemStack) -> Result<bool, SessionError> {
        if stack.is_empty() {
            return Ok(true);
        }
        let outcome = self.inventory.give(stack);
        for menu_slot in outcome.changed {
            let item = self.inventory.slot(menu_slot);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item,
            })?;
        }
        if outcome.held_changed {
            self.sync_equipment()?;
        }
        Ok(outcome.stored)
    }
}
