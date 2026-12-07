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

    /// Al colocar: cofres que se juntan en dobles (`ChestBlock.getStateForPlacement`).
    fn adjust_placement(&mut self, target: BlockCoord, state: i32) -> Result<i32, SessionError> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return Ok(state);
        };
        let Some(name) = gameplay.blocks.block_name(state) else {
            return Ok(state);
        };
        if name != "chest" && name != "trapped_chest" {
            return Ok(state);
        }
        let facing = gameplay.blocks.property(state, "facing").unwrap_or("north").to_owned();
        for (side, own_type, partner_type) in [
            (clockwise(&facing), "left", "right"),
            (counter_clockwise(&facing), "right", "left"),
        ] {
            let Some(offset) = horizontal_offset(side) else {
                continue;
            };
            let partner = target.offset(offset);
            let partner_state = self.block_state(partner);
            if gameplay.blocks.block_name(partner_state) == Some(name)
                && gameplay.blocks.property(partner_state, "type") == Some("single")
                && gameplay.blocks.property(partner_state, "facing") == Some(facing.as_str())
            {
                if let (Some(own), Some(other)) = (
                    gameplay.blocks.with_property(state, "type", own_type),
                    gameplay.blocks.with_property(partner_state, "type", partner_type),
                ) {
                    self.change_block(partner, other)?;
                    return Ok(own);
                }
            }
        }
        Ok(state)
    }

    /// Tras colocar: la entidad de bloque, con el contenido de la caja de shulker.
    fn on_block_placed(&mut self, target: BlockCoord, state: i32, held: ItemStack) -> Result<(), SessionError> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return Ok(());
        };
        let name = gameplay.blocks.block_name(state).unwrap_or("");
        if let Some(container) = crate::domain::containers::block_entities::ContainerBlock::for_block(name) {
            let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
            let entity = entities.get_or_create(self.dimension, target, container);
            entity.items.iter_mut().for_each(|slot| *slot = ItemStack::empty());
            for (slot, stack) in held.container().into_iter().enumerate() {
                if slot < entity.items.len() {
                    entity.items[slot] = stack;
                }
            }
        }
        self.note_used(held.item_id);
        self.progress_event(&mc_progress::domain::ProgressEvent::PlacedBlock {
            block: &format!("minecraft:{name}"),
        })
    }

    /// Al romper: el contenido del contenedor cae y la caja de shulker se lleva el suyo.
    /// Devuelve el botín ya ajustado.
    fn on_block_broken(&mut self, position: BlockCoord, state: i32, mut drops: Vec<ItemStack>) -> Vec<ItemStack> {
        let Some(gameplay) = self.block_entity_gameplay() else {
            return drops;
        };
        let name = gameplay.blocks.block_name(state).unwrap_or("");
        if let Some(block) = gameplay.blocks.block_id(name) {
            self.phase6
                .extras
                .progress
                .stats
                .add((mc_progress::domain::StatType::Mined, block), 1);
            self.phase6.dirty = true;
        }
        let removed = gameplay
            .block_entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(self.dimension, position);
        let Some(entity) = removed else {
            return drops;
        };
        if name.ends_with("shulker_box") {
            // `copy_components` de su tabla: el objeto se lleva el contenido. En creativo
            // vanilla también lo suelta si no está vacía.
            let item = mc_registry::domain::item_registry::item_id(name);
            let mut found = false;
            for stack in drops.iter_mut() {
                if Some(stack.item_id) == item {
                    *stack = stack.with_container(entity.items.clone());
                    found = true;
                }
            }
            if !found && !entity.is_empty() {
                if let Some(item) = item {
                    drops.push(ItemStack::one(item).with_container(entity.items.clone()));
                }
            }
            return drops;
        }
        // `AbstractFurnaceBlockEntity.preRemoveSideEffects`: al romper un horno cae su XP acumulada.
        if entity.furnace.stored_xp > 0.0 {
            let roll = self.phase6.next_float();
            let points = crate::domain::containers::experience::furnace_experience(
                1,
                entity.furnace.stored_xp,
                roll,
            );
            if points > 0 {
                let entities = self.entities;
                let at = (
                    f64::from(position.x) + 0.5,
                    f64::from(position.y) + 0.5,
                    f64::from(position.z) + 0.5,
                );
                let orbs = self
                    .world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .award_experience(at, points, || entities.allocate_entity_id());
                for orb in orbs {
                    let _ = self.broadcast_packet(&orb_packet(&orb));
                }
            }
        }
        drops.extend(entity.items.into_iter().filter(|stack| !stack.is_empty()));
        drops
    }

    /// Mantiene el menú al día (cambios de otros jugadores, tolvas, hornos) y lo
    /// cierra si el bloque desaparece o el jugador se aleja.
    fn tick_menu(&mut self) -> Result<(), SessionError> {
        let Some(mut open) = self.phase6.menu.take() else {
            return Ok(());
        };
        let anchor = match &open.source {
            MenuSource::Blocks(positions) => positions[0],
            MenuSource::EnderChest(position) | MenuSource::Station(position) => *position,
        };
        let still_there = match &open.source {
            MenuSource::Blocks(positions) => self.gameplay.is_some_and(|gameplay| {
                let entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
                positions.iter().all(|position| entities.get(self.dimension, *position).is_some())
            }),
            _ => !crate::domain::heightmap::is_air(self.block_state(anchor)),
        };
        let near = self.feet().is_some_and(|(x, y, z)| {
            let dx = x - (f64::from(anchor.x) + 0.5);
            let dy = y + 1.0 - (f64::from(anchor.y) + 0.5);
            let dz = z - (f64::from(anchor.z) + 0.5);
            dx * dx + dy * dy + dz * dz <= MENU_REACH_SQUARED
        });
        self.load_menu_container(&mut open);
        self.phase6.menu = Some(open);
        if !still_there || !near {
            self.close_open_menu(true)?;
            return self.send_inventory();
        }
        self.sync_menu()
    }

    /// Lo que pasó en el menú: estadísticas, experiencia, logros, el yunque que se gasta.
    fn apply_menu_events(
        &mut self,
        events: &[crate::domain::containers::menu::MenuEvent],
    ) -> Result<(), SessionError> {
        use crate::domain::containers::menu::MenuEvent;
        for event in events {
            match event {
                MenuEvent::Crafted { item_id, count, recipe } => {
                    self.phase6
                        .extras
                        .progress
                        .stats
                        .add((mc_progress::domain::StatType::Crafted, *item_id), *count);
                    self.phase6.dirty = true;
                    if let Some(id) = recipe.and_then(|index| {
                        self.gameplay
                            .and_then(|gameplay| gameplay.recipes.entries.get(index))
                            .map(|entry| entry.id.clone())
                    }) {
                        self.progress_event(&mc_progress::domain::ProgressEvent::RecipeCrafted {
                            recipe: &id,
                            ingredients: &[],
                        })?;
                        // `awardUsedRecipes`: lo fabricado entra en el libro.
                        self.unlock_recipes(&[id])?;
                    }
                }
                MenuEvent::Smelted { item_id, count } => {
                    self.phase6
                        .extras
                        .progress
                        .stats
                        .add((mc_progress::domain::StatType::Crafted, *item_id), *count);
                    self.phase6.dirty = true;
                    let stored = self.take_furnace_xp();
                    let roll = self.phase6.next_float();
                    let points = crate::domain::containers::experience::furnace_experience(1, stored, roll);
                    self.award_experience(points)?;
                }
                MenuEvent::SpendLevels(levels) => {
                    self.phase6.extras.experience.spend_levels(*levels);
                    self.phase6.dirty = true;
                    self.send_experience()?;
                }
                MenuEvent::Experience(points) => self.award_experience(*points)?,
                MenuEvent::Enchanted { item_id, levels } => {
                    // `onEnchantmentPerformed`: semilla nueva para la próxima vez.
                    self.phase6.extras.enchant_seed = self.phase6.next_random() as i32;
                    self.phase6.extras.progress.stats.add_custom("enchant_item", 1);
                    self.phase6.dirty = true;
                    self.progress_event(&mc_progress::domain::ProgressEvent::EnchantedItem {
                        item: *item_id,
                        levels: *levels,
                    })?;
                }
                MenuEvent::AnvilUsed => self.wear_anvil()?,
            }
        }
        Ok(())
    }

    /// La experiencia guardada del horno abierto (se vacía al sacar el resultado).
    fn take_furnace_xp(&mut self) -> f32 {
        let (Some(gameplay), Some(open)) = (self.gameplay, self.phase6.menu.as_ref()) else {
            return 0.0;
        };
        let MenuSource::Blocks(positions) = &open.source else {
            return 0.0;
        };
        let mut entities = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
        positions
            .first()
            .and_then(|position| entities.get_mut(self.dimension, *position))
            .map(|entity| std::mem::take(&mut entity.furnace.stored_xp))
            .unwrap_or(0.0)
    }

    /// `AnvilMenu.onTake`: un 12 % de las veces el yunque se estropea un grado.
    fn wear_anvil(&mut self) -> Result<(), SessionError> {
        if self.creative {
            self.sound_here("minecraft:block.anvil.use", SoundSource::Blocks, 1.0)?;
            return Ok(());
        }
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let Some(MenuSource::Station(position)) = self.phase6.menu.as_ref().map(|open| open.source.clone()) else {
            return Ok(());
        };
        if self.phase6.next_float() >= 0.12 {
            self.sound_here("minecraft:block.anvil.use", SoundSource::Blocks, 1.0)?;
            return Ok(());
        }
        let state = self.block_state(position);
        let next_name = match gameplay.blocks.block_name(state) {
            Some("anvil") => "chipped_anvil",
            Some("chipped_anvil") => "damaged_anvil",
            _ => {
                self.change_block(position, BLOCK_STATE_AIR)?;
                self.sound_here("minecraft:block.anvil.destroy", SoundSource::Blocks, 1.0)?;
                return self.close_open_menu(true);
            }
        };
        let facing = gameplay.blocks.property(state, "facing").unwrap_or("north").to_owned();
        if let Some(next) = gameplay
            .blocks
            .default_state(next_name)
            .and_then(|default| gameplay.blocks.with_property(default, "facing", &facing))
        {
            self.change_block(position, next)?;
        }
        self.sound_here("minecraft:block.anvil.use", SoundSource::Blocks, 1.0)?;
        Ok(())
    }

    /// Experiencia ganada (horno, piedra de afilar, recompensas).
    fn award_experience(&mut self, points: i32) -> Result<(), SessionError> {
        if points <= 0 {
            return Ok(());
        }
        self.phase6.extras.experience.add_points(points);
        self.phase6.dirty = true;
        self.send_experience()
    }

    fn send_experience(&mut self) -> Result<(), SessionError> {
        let xp = self.phase6.extras.experience;
        // Para `/xp query`, que no puede preguntarle a la sesión.
        let points = experience_points(&xp);
        if let Some(hub) = self.hub {
            hub.update_player(self.entity_id, |info| {
                info.xp_level = xp.level;
                info.xp_points = points;
            });
        }
        self.send_progression(crate::domain::progression_packets::ProgressionPacket::SetExperience {
            progress: xp.progress.clamp(0.0, 1.0),
            level: xp.level,
            total: xp.total,
        })
    }

    /// Nivel de experiencia del jugador (para quien lo necesite: comandos, combate).
    #[allow(dead_code)]
    fn experience_level(&self) -> i32 {
        self.phase6.extras.experience.level
    }
}
