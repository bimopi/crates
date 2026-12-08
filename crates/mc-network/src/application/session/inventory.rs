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
        if !item.is_empty() && item.count > item.max_stack_size() {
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

    fn feet_block(&self) -> Option<BlockCoord> {
        self.feet().map(|(x, y, z)| {
            BlockCoord::new(x.floor() as i32, y.floor() as i32, z.floor() as i32)
        })
    }

    /// Guarda la equipación para los observadores de este jugador.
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
        Ok(())
    }

    /// Usar el objeto de la mano: usar el cubo con la mirada del cliente, o comer si es comida.
    fn use_item(&mut self, hand: i32, yaw: f32, pitch: f32) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let menu_slot = if hand == 1 {
            inventory::OFFHAND_MENU_SLOT
        } else {
            inventory::HOTBAR_MENU_START + self.inventory.selected()
        };
        if self.boost_firework(menu_slot)? {
            return Ok(());
        }
        if self.use_combat_item(hand, menu_slot, yaw, pitch)? {
            return Ok(());
        }
        let stack = self.inventory.slot(menu_slot);
        if stack.item_id == item_ids::GLASS_BOTTLE {
            if let Some((x, y, z)) = self.feet() {
                let collected = self
                    .world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .collect_dragon_breath(x, y, z);
                if collected.is_some() {
                    self.sound_here("minecraft:item.bottle.fill_dragonbreath", SoundSource::Players, 1.0)?;
                    return self.transform_used_item(menu_slot, item_ids::DRAGON_BREATH, true);
                }
            }
        }
        if is_bucket(stack.item_id) {
            return self.use_bucket(menu_slot, stack.item_id, yaw, pitch);
        }
        self.start_eating(menu_slot)
    }

    /// Reenvía al cliente el objeto de la mano tal como está en el servidor, para
    /// deshacer la predicción de un uso que el servidor no ha aceptado.
    fn resync_held(&mut self) -> Result<(), SessionError> {
        self.resync_slot(inventory::HOTBAR_MENU_START + self.inventory.selected())
    }

    fn resync_slot(&mut self, menu_slot: usize) -> Result<(), SessionError> {
        let item = self.inventory.slot(menu_slot);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: menu_slot as i16,
            item,
        })
    }

    /// `ItemUtils.createFilledResult`: transforma una unidad de `menu_slot` en `result_id`.
    /// Si había una pila (p. ej. 16 cubos vacíos), resta uno y entrega el nuevo objeto al
    /// inventario (o al suelo si está lleno), en vez de multiplicar el cubo lleno por 16.
    fn transform_used_item(
        &mut self,
        menu_slot: usize,
        result_id: i32,
        creative_adds_if_missing: bool,
    ) -> Result<(), SessionError> {
        let current = self.inventory.slot(menu_slot);
        self.using_item = None;
        if self.creative {
            if creative_adds_if_missing {
                let hotbar_end = inventory::HOTBAR_MENU_START + inventory::HOTBAR_SIZE - 1;
                let already_has = (inventory::MAIN_MENU_START..=hotbar_end)
                    .any(|slot| self.inventory.slot(slot).item_id == result_id)
                    || self.inventory.slot(inventory::OFFHAND_MENU_SLOT).item_id == result_id;
                if !already_has {
                    let result = ItemStack::one(result_id);
                    if self.inventory.give(result).stored {
                        self.send_inventory()?;
                        self.sync_equipment()?;
                    }
                }
            }
            return Ok(());
        }
        let result = ItemStack::one(result_id);
        if current.count <= 1 {
            self.inventory.set_slot(menu_slot, result);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item: result,
            })?;
            return self.sync_equipment();
        }
        let remainder = current.shrink(1);
        self.inventory.set_slot(menu_slot, remainder);
        if !self.inventory.give(result).stored {
            if let Some(position) = self.feet_block() {
                self.spawn_drop(position, result)?;
            }
        }
        self.send_inventory()?;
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
        self.apply_food_effects(stack.item_id)?;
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
        let item = stack.shrink(1);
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
        // Al arrojar desde la mano, deja tiempo para alejarse antes de recogerlo.
        self.spawn_drop_with_delay(position, stack.with_count(amount), Some(40))?;
        let item = stack.shrink(amount);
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
