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

    /// Suma o resta un espectador y mueve la tapa (`BlockEvent` 1 con el número).
    fn change_viewers(&mut self, position: BlockCoord, delta: i32) -> Result<(), SessionError> {
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let state = self.block_state(position);
        let name = gameplay.blocks.block_name(state).unwrap_or("");
        let viewers = {
            let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
            match entities.get_mut(self.dimension, position) {
                Some(entity) => {
                    entity.viewers = (entity.viewers + delta).max(0);
                    entity.viewers
                }
                // El cofre de ender no tiene entidad propia aquí: cuenta solo este jugador.
                None => (delta > 0) as i32,
            }
        };
        let lidded = name == "chest" || name == "trapped_chest" || name == "ender_chest" || name.ends_with("shulker_box");
        if lidded {
            if let Some(block) = gameplay.blocks.block_id(name) {
                self.broadcast_progression(crate::domain::progression_packets::ProgressionPacket::BlockEvent {
                    position,
                    action: 1,
                    param: viewers.clamp(0, 255) as u8,
                    block,
                })?;
            }
        }
        if name == "barrel" {
            let open = if viewers > 0 { "true" } else { "false" };
            if let Some(next) = gameplay.blocks.with_property(state, "open", open) {
                if next != state {
                    self.change_block(position, next)?;
                }
            }
        }
        Ok(())
    }

    /// Cierra el menú abierto. Las mesas devuelven lo que quede al inventario.
    /// `tell_client`: el servidor cierra y avisa (`ContainerClose`).
    fn close_open_menu(&mut self, tell_client: bool) -> Result<(), SessionError> {
        let Some(mut open) = self.phase6.menu.take() else {
            return Ok(());
        };
        self.load_menu_container(&mut open);
        let mut leftovers = open.menu.take_leftovers(&mut self.inventory);
        self.store_menu_container(&open);
        let carried = self.inventory.carried();
        if !carried.is_empty() {
            leftovers.push(carried);
            self.inventory.set_carried(ItemStack::empty());
        }
        if tell_client {
            self.send_progression(crate::domain::progression_packets::ProgressionPacket::ContainerClose {
                container_id: open.menu.container_id,
            })?;
        }
        self.return_to_player(leftovers)?;
        match &open.source {
            MenuSource::Blocks(positions) => {
                for position in positions.clone() {
                    self.change_viewers(position, -1)?;
                }
            }
            MenuSource::EnderChest(position) => self.change_viewers(*position, -1)?,
            MenuSource::Station(_) => {}
        }
        self.phase6.remote.clear();
        Ok(())
    }

    /// `ContainerClose` del cliente. El 0 es su inventario: la rejilla 2×2 vuelve.
    fn close_container(&mut self, container_id: i32) -> Result<(), SessionError> {
        if container_id == 0 {
            let env = self.menu_env();
            let mut leftovers = self.phase6.player_menu.take_leftovers(&mut self.inventory);
            let carried = self.inventory.carried();
            if !carried.is_empty() {
                leftovers.push(carried);
                self.inventory.set_carried(ItemStack::empty());
            }
            self.phase6.player_menu.refresh(&env, &mut self.inventory);
            let changed = !leftovers.is_empty();
            self.return_to_player(leftovers)?;
            if changed {
                self.send_inventory()?;
            }
            return Ok(());
        }
        if container_id == self.current_menu_id() {
            self.close_open_menu(false)?;
            self.send_inventory()?;
        }
        Ok(())
    }

    /// Mete pilas en el inventario; lo que no cabe cae a los pies.
    fn return_to_player(&mut self, stacks: Vec<ItemStack>) -> Result<(), SessionError> {
        for stack in stacks {
            if !self.give_item(stack)? {
                if let Some(position) = self.feet_block() {
                    self.spawn_drop(position, stack)?;
                }
            }
        }
        Ok(())
    }

    /// `EnchantingTableBlock.BOOKSHELF_OFFSETS`: estanterías a dos bloques con aire entre medias.
    fn count_bookshelves(&self, table: BlockCoord) -> i32 {
        let mut count = 0;
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                if dx.abs() != 2 && dz.abs() != 2 {
                    continue;
                }
                for dy in 0..=1 {
                    let shelf = table.offset((dx, dy, dz));
                    let between = table.offset((dx / 2, dy, dz / 2));
                    if self.block_name(self.block_state(shelf)) == Some("bookshelf")
                        && crate::domain::heightmap::is_air(self.block_state(between))
                    {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Pulsar un bloque con uso de la fase 6. Devuelve si lo gestionó (y no hay que colocar).
    /// Cofres, hornos y el resto de entidades de bloque valen en las tres dimensiones:
    /// la clave del almacén lleva la dimensión, así que no se mezclan posiciones.
    fn block_entity_gameplay(&self) -> Option<&'a crate::application::gameplay::Gameplay> {
        self.gameplay
    }

    fn use_container_block(&mut self, position: BlockCoord, state: i32) -> Result<bool, SessionError> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return Ok(false);
        };
        let Some(name) = gameplay.blocks.block_name(state) else {
            return Ok(false);
        };
        let station = |kind: MenuKind| Some((kind, MenuSource::Station(position)));
        let opened = match name {
            "crafting_table" => station(MenuKind::Crafting),
            "anvil" | "chipped_anvil" | "damaged_anvil" => station(MenuKind::Anvil),
            "grindstone" => station(MenuKind::Grindstone),
            "smithing_table" => station(MenuKind::Smithing),
            "stonecutter" => station(MenuKind::Stonecutter),
            "enchanting_table" => station(MenuKind::Enchantment),
            "loom" => station(MenuKind::Loom),
            "cartography_table" => station(MenuKind::Cartography),
            "ender_chest" => Some((MenuKind::Generic { rows: 3 }, MenuSource::EnderChest(position))),
            "composter" => {
                self.use_composter(position, state)?;
                return Ok(true);
            }
            _ => None,
        };
        if let Some((kind, source)) = opened {
            let title = match (name, kind) {
                ("ender_chest", _) => "container.enderchest",
                (_, kind) => kind.default_title(),
            };
            self.open_menu(kind, source, title)?;
            self.note_interaction(name)?;
            return Ok(true);
        }
        let Some(container) = crate::domain::containers::block_entities::ContainerBlock::for_block(name) else {
            return Ok(false);
        };
        use crate::domain::containers::block_entities::ContainerBlock;
        let mut positions = vec![position];
        let mut kind = match container {
            ContainerBlock::Chest | ContainerBlock::TrappedChest | ContainerBlock::Barrel => MenuKind::Generic { rows: 3 },
            ContainerBlock::ShulkerBox => MenuKind::ShulkerBox,
            ContainerBlock::Furnace(cooking) => MenuKind::Furnace(cooking),
            ContainerBlock::Hopper => MenuKind::Hopper,
            ContainerBlock::Dispenser | ContainerBlock::Dropper => MenuKind::Generic3x3,
            ContainerBlock::Brewing => MenuKind::Brewing,
        };
        // Cofre doble: la otra mitad, si encaja (`ChestBlock.getConnectedDirection`).
        if matches!(container, ContainerBlock::Chest | ContainerBlock::TrappedChest) {
            let chest_type = gameplay.blocks.property(state, "type").unwrap_or("single");
            let facing = gameplay.blocks.property(state, "facing").unwrap_or("north");
            let side = match chest_type {
                "left" => Some(clockwise(facing)),
                "right" => Some(counter_clockwise(facing)),
                _ => None,
            };
            if let Some(offset) = side.and_then(horizontal_offset) {
                let partner = position.offset(offset);
                let partner_state = self.block_state(partner);
                if gameplay.blocks.block_name(partner_state) == Some(name) {
                    // `DoubleBlockCombiner`: la mitad derecha es la de arriba del menú.
                    positions = if chest_type == "right" {
                        vec![position, partner]
                    } else {
                        vec![partner, position]
                    };
                    kind = MenuKind::Generic { rows: 6 };
                }
            }
        }
        {
            let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
            for at in &positions {
                let entity = entities.get_or_create(self.dimension, *at, container);
                // Botín de estructura sin abrir: se tira ahora (`unpackLootTable`).
                if let Some((table, seed)) = entity.loot_table.take() {
                    if let Some(items) = gameplay
                        .chest_loot
                        .as_ref()
                        .and_then(|loot| loot.fill(&table, seed, entity.items.len()))
                    {
                        for (slot, stack) in items.into_iter().enumerate() {
                            if slot < entity.items.len() {
                                entity.items[slot] = stack;
                            }
                        }
                    }
                }
            }
        }
        let title = match name {
            "barrel" => "container.barrel",
            "dropper" => "container.dropper",
            _ => kind.default_title(),
        };
        self.open_menu(kind, MenuSource::Blocks(positions), title)?;
        self.note_interaction(name)?;
        Ok(true)
    }

    /// `ComposterBlock.useItemOn` / `useWithoutItem`.
    fn use_composter(&mut self, position: BlockCoord, state: i32) -> Result<(), SessionError> {
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let level: i32 = gameplay
            .blocks
            .property(state, "level")
            .and_then(|level| level.parse().ok())
            .unwrap_or(0);
        if level == 8 {
            // Lleno: suelta polvo de hueso y vuelve a 0.
            if let Some(empty) = gameplay.blocks.with_property(state, "level", "0") {
                self.change_block(position, empty)?;
            }
            if let Some(bone_meal) = mc_registry::domain::item_registry::item_id("bone_meal") {
                self.spawn_drop(position.offset((0, 1, 0)), ItemStack::one(bone_meal))?;
            }
            return Ok(());
        }
        let held = self.inventory.held();
        let chance = held.properties().compost;
        if level >= 7 || held.is_empty() || chance <= 0 {
            return self.resend_block(position);
        }
        // Un compostador vacío siempre sube con el primer objeto.
        let roll = self.phase6.next_float() * 100.0;
        if level == 0 || roll < chance as f32 {
            let next = (level + 1).to_string();
            if let Some(grown) = gameplay.blocks.with_property(state, "level", &next) {
                self.change_block(position, grown)?;
            }
            if level + 1 == 7 {
                gameplay
                    .composting
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((self.dimension, position, 20));
            }
        }
        if !self.creative {
            self.consume_held()?;
        }
        Ok(())
    }
}
