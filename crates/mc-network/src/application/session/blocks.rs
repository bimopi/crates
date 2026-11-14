/// Objetos de los cubos: vacío, con agua y con lava.
const EMPTY_BUCKET: i32 = 1128;
const WATER_BUCKET: i32 = 1129;
const LAVA_BUCKET: i32 = 1130;

/// ¿Es uno de los tres cubos?
fn is_bucket(item_id: i32) -> bool {
    (EMPTY_BUCKET..=LAVA_BUCKET).contains(&item_id)
}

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
    fn change_block(&mut self, position: BlockCoord, state: i32) -> Result<bool, SessionError> {
        let changed = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_block_state(position, state);
        if changed {
            println!(
                "[mundo] {} cambió el bloque {},{},{} a estado {}",
                self.player_name, position.x, position.y, position.z, state
            );
            let payload = packet::encode_clientbound(
                &ClientboundPacket::BlockUpdate { position, state },
                self.encoder,
            )?;
            self.broadcaster.broadcast(frame::encode(&payload));
            self.refresh_redstone(position)?;
            self.ignite_nearby_tnt(&[position])?;
            self.update_light(position)?;
            self.settle_gravity(position)?;
            // Un bloque que cambia puede dar paso (o cortar) al flujo de agua o lava.
            self.wake_fluid_at(position);
        }
        Ok(changed)
    }

    /// Marca `position` (y sus vecinas) como celdas a revisar por el flujo.
    fn wake_fluid_at(&mut self, position: BlockCoord) {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .wake_fluid(position);
    }

    /// Tras cambiar `position`, suelta los bloques que caen que se quedaron sin
    /// apoyo ahí y en las casillas de encima (en cadena), y los anuncia como
    /// entidades: la casilla se vacía y aparece el bloque que cae.
    fn settle_gravity(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let mut cell = position;
        let mut allow_first_miss = true;
        loop {
            let entity_id = self.entities.allocate_entity_id();
            let started = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .check_falling(entity_id, cell);
            let Some((id, state, x, y, z)) = started else {
                // La casilla misma puede no caer (p. ej. acaba de romperse), pero la
                // de encima sí; una vez que no cae ninguna, paramos.
                if !allow_first_miss {
                    break;
                }
                allow_first_miss = false;
                cell = cell.offset((0, 1, 0));
                continue;
            };
            self.broadcast_packet(&ClientboundPacket::BlockUpdate {
                position: cell,
                state: BLOCK_STATE_AIR,
            })?;
            self.broadcast_packet(&ClientboundPacket::AddEntity {
                entity_id: id,
                uuid: falling_entity_uuid(id),
                entity_type: FALLING_ENTITY_TYPE,
                x,
                y,
                z,
                data: state,
            })?;
            allow_first_miss = false;
            cell = cell.offset((0, 1, 0));
        }
        Ok(())
    }

    /// Recalcula la energía de la redstone alrededor de `position` y avisa de los cambios.
    fn refresh_redstone(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let changes = redstone::refresh(position, |near| self.block_state(near));
        let mut written = Vec::new();
        for change in changes {
            let changed = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .set_block_state(change.position, change.state);
            if changed {
                written.push(change.position);
                self.broadcast_packet(&ClientboundPacket::BlockUpdate {
                    position: change.position,
                    state: change.state,
                })?;
            }
        }
        self.ignite_nearby_tnt(&written)?;
        // Un aviso de luz por cada chunk que la redstone tocó, sin repetir.
        let mut chunks = Vec::new();
        for position in &written {
            let chunk = (
                chunk_coord(f64::from(position.x)),
                chunk_coord(f64::from(position.z)),
            );
            if !chunks.contains(&chunk) {
                chunks.push(chunk);
            }
        }
        for (chunk_x, chunk_z) in chunks {
            self.broadcast_light(chunk_x, chunk_z)?;
        }
        Ok(())
    }

    /// Enciende los TNT alimentados junto a `origins` (y los que están en ellos).
    fn ignite_nearby_tnt(&mut self, origins: &[BlockCoord]) -> Result<(), SessionError> {
        let mut candidates = Vec::new();
        for origin in origins {
            for cell in std::iter::once(*origin).chain(tnt::neighbours(*origin)) {
                if !candidates.contains(&cell) {
                    candidates.push(cell);
                }
            }
        }
        for cell in candidates {
            let state = self.block_state(cell);
            if tnt::is_tnt(state) && tnt::powered(|near| self.block_state(near), cell) {
                self.ignite(cell, tnt::PRIMED_FUSE_TICKS)?;
            }
        }
        Ok(())
    }

    /// Quita el TNT del mundo y lo enciende como entidad que cae y explota al acabar su mecha.
    fn ignite(&mut self, position: BlockCoord, fuse: i32) -> Result<(), SessionError> {
        let entity_id = self.entities.allocate_entity_id();
        let changed = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = world.set_block_state(position, BLOCK_STATE_AIR);
            world.prime(entity_id, position, fuse);
            changed
        };
        if changed {
            self.broadcast_packet(&ClientboundPacket::BlockUpdate {
                position,
                state: BLOCK_STATE_AIR,
            })?;
            self.update_light(position)?;
        }
        self.broadcast_packet(&tnt::add_entity_packet(entity_id, position))?;
        self.settle_gravity(position)
    }

    fn block_state(&self, position: BlockCoord) -> i32 {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .block_state(position)
    }

    fn handle_dig(&mut self, action: i32, position: BlockCoord) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        match action {
            PLAYER_ACTION_DROP_ALL_ITEMS => return self.drop_held(true),
            PLAYER_ACTION_DROP_ITEM => return self.drop_held(false),
            PLAYER_ACTION_RELEASE_USE_ITEM => {
                self.using_item = None;
                return Ok(());
            }
            PLAYER_ACTION_SWAP_ITEM_WITH_OFFHAND => return self.swap_offhand(),
            _ => {}
        }
        if self.creative {
            if action == 0 || action == BLOCK_ACTION_STOP_DESTROY {
                self.break_block(position)?;
            }
            return Ok(());
        }
        match action {
            0 => {
                if survival::break_time(self.block_state(position), self.held_item()).is_some() {
                    self.breaking = Some((position, Instant::now()));
                } else {
                    self.breaking = None;
                    self.resend_block(position)?;
                }
            }
            2 => {
                if self
                    .breaking
                    .is_some_and(|(started, _)| started == position)
                {
                    self.breaking = None;
                }
                self.resend_block(position)?;
            }
            BLOCK_ACTION_STOP_DESTROY => {
                let state = self.block_state(position);
                let held_item = self.held_item();
                let ready = self.breaking.is_some_and(|(started, at)| {
                    started == position
                        && survival::break_time(state, held_item)
                            .is_some_and(|time| at.elapsed() >= time)
                });
                self.breaking = None;
                if ready {
                    self.break_block(position)?;
                } else {
                    self.resend_block(position)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Cubo vacío: recoge una fuente de fluido de la casilla pulsada. Cubo lleno:
    /// vierte una fuente en la casilla que hay tras la cara pulsada, si está en
    /// aire. Solo se recogen fuentes (no el agua o la lava que fluyen).
    fn use_bucket(
        &mut self,
        position: BlockCoord,
        offset: (i32, i32, i32),
        item_id: i32,
    ) -> Result<(), SessionError> {
        if item_id == EMPTY_BUCKET {
            let state = self.block_state(position);
            let full = if fluid::is_water(state) {
                WATER_BUCKET
            } else if fluid::is_lava(state) {
                LAVA_BUCKET
            } else {
                return self.resend_block(position);
            };
            if !fluid::is_source(state) {
                return self.resend_block(position);
            }
            if self.change_block(position, BLOCK_STATE_AIR)? {
                self.replace_held(full)?;
            }
            self.wake_fluid_at(position);
            return Ok(());
        }
        let source = if item_id == WATER_BUCKET {
            fluid::WATER
        } else {
            fluid::LAVA
        };
        // No se vierte un cubo sobre una casilla que ya es fluido.
        if fluid::is_fluid(self.block_state(position)) {
            return Ok(());
        }
        let target = position.offset(offset);
        if self.block_state(target) != BLOCK_STATE_AIR {
            return self.resend_block(target);
        }
        if self.change_block(target, source)? {
            self.replace_held(EMPTY_BUCKET)?;
        }
        self.wake_fluid_at(target);
        Ok(())
    }

    fn handle_place(
        &mut self,
        position: BlockCoord,
        direction: i32,
        hit_y: f32,
    ) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let Some(offset) = offset_for(direction) else {
            return Ok(());
        };
        // Los cubos no colocan bloques: tienen su propio camino.
        let held = self.inventory.held();
        if !held.is_empty() && is_bucket(held.item_id) {
            return self.use_bucket(position, offset, held.item_id);
        }
        // Como vanilla: un bloque interactivo se usa en vez de colocar el de la mano.
        match block_interaction::interaction(self.block_state(position)) {
            Interaction::Toggle(state) => {
                self.change_block(position, state)?;
                return Ok(());
            }
            Interaction::Blocked => return self.resend_block(position),
            Interaction::Place => {}
        }
        let held = self.inventory.held();
        let placement = if held.is_empty() {
            None
        } else {
            crate::domain::block_placement::placeable(held.item_id)
                .map(|placeable| placeable.state_for(direction, hit_y, self.sent_yaw))
                .or_else(|| block_items::state_for_item(held.item_id))
        };
        let Some(state) = placement else {
            // El objeto de la mano no coloca bloques: si es comida, empezamos a comer.
            return self.start_eating(inventory::HOTBAR_MENU_START + self.inventory.selected());
        };
        if !self.creative && self.inventory.held().is_empty() {
            return Ok(());
        }
        let target = position.offset(offset);
        if self.placement_blocked(target) {
            return self.resend_block(target);
        }
        if self.change_block(target, state)? && !self.creative {
            self.consume_held()?;
        }
        Ok(())
    }

    fn break_block(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let state = self.block_state(position);
        let held_item = self.held_item();
        if !self.creative && survival::break_time(state, held_item).is_none() {
            return self.resend_block(position);
        }
        if self.change_block(position, BLOCK_STATE_AIR)? && !self.creative {
            if let Some(item_id) = survival::dropped_item(state, held_item) {
                self.spawn_drop(position, ItemStack::one(item_id))?;
                self.note_exhaustion(0.005)?;
            }
        }
        Ok(())
    }

    fn resend_block(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let state = self.block_state(position);
        self.send(&ClientboundPacket::BlockUpdate { position, state })
    }
}
