/// Objetos de los cubos: vacío, con agua y con lava.
const EMPTY_BUCKET: i32 = 1128;
const WATER_BUCKET: i32 = 1129;
const LAVA_BUCKET: i32 = 1130;
/// Altura de los ojos y alcance de interacción, como en vanilla.
const EYE_HEIGHT: f64 = 1.62;
const SURVIVAL_REACH: f64 = 4.5;
const CREATIVE_REACH: f64 = 5.0;

/// ¿Es uno de los tres cubos?
fn is_bucket(item_id: i32) -> bool {
    (EMPTY_BUCKET..=LAVA_BUCKET).contains(&item_id)
}

/// ¿Es un bloque sólido? (ni aire ni fluido)
fn is_solid(state: i32) -> bool {
    state != BLOCK_STATE_AIR && !fluid::is_fluid(state)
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
    /// Herramienta, Eficiencia y el castigo de picar con los ojos bajo el agua.
    fn dig(&self) -> survival::Dig {
        let held = self.inventory.held();
        let underwater = self.feet().is_some_and(|(x, y, z)| {
            !self.sent_on_ground
                && self
                    .world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .eyes_in_water(x, y, z)
        });
        survival::Dig {
            item: (!held.is_empty()).then_some(held.item_id),
            efficiency: held.enchantment_level("efficiency"),
            underwater,
            aqua_affinity: self.inventory.armor(3).enchantment_level("aqua_affinity"),
        }
    }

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
            self.check_portals_near(position)?;
        }
        Ok(changed)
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
        let changes = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .wire_changes(position);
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
            self.broadcast_light_around(chunk_x, chunk_z)?;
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

    /// `ServerLevel.mayInteract`: dentro del borde y fuera del spawn protegido. El
    /// creativo hace de operador mientras no haya lista de operadores.
    fn may_interact(&self, position: BlockCoord) -> bool {
        // La protección del spawn solo cubre la dimensión de reaparición (el overworld),
        // como `MinecraftServer.isUnderSpawnProtection`; el borde vale en todas.
        // Como vanilla, la protección no vale mientras no haya operadores, y un operador
        // no la tiene.
        let exempt = self.dimension != Dimension::Overworld
            || self.permission() > 0
            || self.server_hub().access().ops.is_empty();
        self.rules.may_interact(position, exempt)
    }

    fn block_state(&self, position: BlockCoord) -> i32 {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .block_state(position)
    }

    /// Despierta el fluido de una casilla y sus vecinos para que el tick lo recalcule.
    fn wake_fluid_at(&mut self, position: BlockCoord) {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .wake_fluid(position);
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
                self.release_combat_item()?;
                return Ok(());
            }
            PLAYER_ACTION_SWAP_ITEM_WITH_OFFHAND => return self.swap_offhand(),
            _ => {}
        }
        // Como `ServerPlayerGameMode.handleBlockBreakAction`: fuera del borde o en el
        // spawn protegido no se pica, y el cliente recibe el bloque de vuelta. Tampoco en
        // aventura o espectador, ni fuera del alcance.
        if !self.may_interact(position) || !self.may_edit(position) || !self.within_reach(position) {
            self.breaking = None;
            return self.resend_block(position);
        }
        if self.creative {
            if action == 0 || action == BLOCK_ACTION_STOP_DESTROY {
                self.break_block(position)?;
            }
            return Ok(());
        }
        match action {
            0 => {
                if survival::break_time_of(self.block_state(position), self.dig()).is_some() {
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
                let ready = self.breaking.is_some_and(|(started, at)| {
                    started == position
                        && survival::break_time_of(state, self.dig())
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

    /// Lanza un rayo desde los ojos del jugador con la mirada que envió el cliente.
    fn trace_look(&self, yaw: f32, pitch: f32, stops: impl Fn(i32) -> bool) -> Option<RayHit> {
        let (x, y, z) = self.feet()?;
        let reach = if self.creative {
            CREATIVE_REACH
        } else {
            SURVIVAL_REACH
        };
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        block_ray::trace(
            (x, y + EYE_HEIGHT, z),
            yaw,
            pitch,
            reach,
            stops,
            |cell| world.block_state(cell),
        )
    }

    /// Usa el cubo de la mano como vanilla, con la mirada del cliente. El vacío
    /// recoge la fuente que el rayo encuentra (el agua o lava que fluye no se recoge).
    /// El lleno vierte en la casilla libre que hay justo antes del bloque sólido.
    fn use_bucket(&mut self, item_id: i32, yaw: f32, pitch: f32) -> Result<(), SessionError> {
        if item_id == EMPTY_BUCKET {
            let Some(hit) =
                self.trace_look(yaw, pitch, |state| fluid::is_source(state) || is_solid(state))
            else {
                return self.resync_held();
            };
            let state = self.block_state(hit.hit);
            if !fluid::is_source(state) || !self.may_interact(hit.hit) {
                self.resend_block(hit.hit)?;
                return self.resync_held();
            }
            let full = if fluid::is_water(state) {
                WATER_BUCKET
            } else {
                LAVA_BUCKET
            };
            if self.change_block(hit.hit, BLOCK_STATE_AIR)? {
                self.replace_held(full)?;
            }
            self.wake_fluid_at(hit.hit);
            return Ok(());
        }
        let source = if item_id == WATER_BUCKET {
            fluid::WATER
        } else {
            fluid::LAVA
        };
        let Some(target) = self
            .trace_look(yaw, pitch, is_solid)
            .and_then(|hit| hit.before)
        else {
            return self.resync_held();
        };
        // Como `BucketItem.emptyContents`: el fluido va al aire o sustituye a otro
        // fluido (la lava vertida en el agua ocupa esa casilla y se vuelve obsidiana).
        // Antes solo se aceptaba aire: el cliente ya había dibujado la lava en el agua
        // y se quedaba con un bloque fantasma.
        let current = self.block_state(target);
        if (current != BLOCK_STATE_AIR && !fluid::is_fluid(current)) || !self.may_interact(target) {
            self.resend_block(target)?;
            return self.resync_held();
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
        // Espectador no interactúa; nadie toca bloques fuera de su alcance.
        if self.server.game_mode == 3 || !self.within_reach(position) {
            self.resend_block(position)?;
            return self.resend_block(position.offset(offset));
        }
        // `ServerLevel.mayInteract` en la casilla pulsada y en la de al lado (la que
        // ocuparía el bloque): si no, se devuelven las dos como hace vanilla.
        let beside = position.offset(offset);
        if !self.may_interact(position) || !self.may_interact(beside) {
            self.resend_block(position)?;
            self.resend_block(beside)?;
            return self.resync_held();
        }
        // Cama, ancla, mechero y ojo de ender: lo propio de las dimensiones va primero.
        if self.use_dimension_block(position, offset)? {
            return Ok(());
        }
        let clicked_state = self.block_state(position);
        if neighbor_updates::is_door_state(clicked_state) {
            let Some(toggle) = neighbor_updates::toggle_door(clicked_state) else {
                return self.resend_block(position);
            };
            let partner_position = if toggle.clicked_upper {
                position.offset((0, -1, 0))
            } else {
                position.offset((0, 1, 0))
            };
            if Some(self.block_state(partner_position))
                != neighbor_updates::door_partner_state(clicked_state)
            {
                self.resend_block(position)?;
                return self.resend_block(partner_position);
            }
            self.change_block(position, toggle.clicked_state)?;
            self.change_block(partner_position, toggle.partner_state)?;
            return Ok(());
        }
        // Cofres, hornos, mesas de trabajo y compostadores (fase 6).
        if self.use_container_block(position, clicked_state)? {
            return Ok(());
        }
        // Palancas, botones, repetidores... (fase 2).
        if self.use_component(position, clicked_state)? {
            return Ok(());
        }
        // Como vanilla: un bloque interactivo se usa en vez de colocar el de la mano.
        match block_interaction::interaction(clicked_state) {
            Interaction::Toggle(state) => {
                self.change_block(position, state)?;
                return Ok(());
            }
            Interaction::Blocked => return self.resend_block(position),
            Interaction::Place => {}
        }
        // Aventura y la zona protegida: se puede usar lo interactivo, no colocar.
        if !self.may_edit(position.offset(offset)) {
            return self.resend_block(position.offset(offset));
        }
        // Los cubos no colocan bloques: se usan con `use_item`, con la mirada del cliente.
        let held = self.inventory.held();
        if !held.is_empty() && is_bucket(held.item_id) {
            return Ok(());
        }
        if self.use_igniter(position, offset)? {
            return Ok(());
        }
        if !held.is_empty() {
            if let Some(kind) = MobKind::from_spawn_egg(held.item_id) {
                return self.use_spawn_egg(kind, position, offset);
            }
        }
        if let Some((lower, upper)) = neighbor_updates::door_placement(held.item_id, self.sent_yaw) {
            let lower_position = position.offset(offset);
            let upper_position = lower_position.offset((0, 1, 0));
            let supported = neighbor_updates::supports_door(
                self.block_state(lower_position.offset((0, -1, 0))),
            );
            if self.block_state(lower_position) != BLOCK_STATE_AIR
                || self.block_state(upper_position) != BLOCK_STATE_AIR
                || !supported
                || self.placement_blocked(lower_position)
                || self.placement_blocked(upper_position)
                || self.place_cancelled(lower_position, lower)
                || self.place_cancelled(upper_position, upper)
            {
                self.resend_block(lower_position)?;
                return self.resend_block(upper_position);
            }
            if self.change_block(lower_position, lower)?
                && self.change_block(upper_position, upper)?
                && !self.creative
            {
                self.consume_held()?;
            }
            return Ok(());
        }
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
        let state = placement_rules::adjust(state, direction, hit_y, self.sent_yaw, self.sent_pitch);
        let adjacent = position.offset(offset);
        let adjacent_state = self.block_state(adjacent);
        let (target, state) = if let Some(double) =
            placement_rules::face_direction(direction)
                .and_then(|face| placement_rules::merge_slab(clicked_state, state, Some(face), hit_y))
        {
            (position, double)
        } else if let Some(double) = placement_rules::merge_slab(adjacent_state, state, None, hit_y) {
            (adjacent, double)
        } else {
            if crate::domain::block_state::name(adjacent_state).ends_with("_slab") {
                return self.resend_block(adjacent);
            }
            (adjacent, state)
        };
        if !self.may_edit(target) {
            return self.resend_block(target);
        }
        let has_support = !matches!(
            neighbor_updates::drop_item_if_unsupported(target, state, |near| self.block_state(near)),
            Some(Some(_))
        );
        if self.placement_blocked(target) || !has_support {
            return self.resend_block(target);
        }
        let state = self.adjust_placement(target, state)?;
        if self.place_cancelled(target, state) {
            return self.resend_block(target);
        }
        if self.change_block(target, state)? {
            self.on_block_placed(target, state, held)?;
            if !self.creative {
                self.consume_held()?;
            }
            self.after_block_placed(target, held.item_id)?;
        }
        Ok(())
    }

    fn break_block(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let state = self.block_state(position);
        let held_item = self.held_item();
        if !self.creative && survival::break_time(state, held_item).is_none() {
            return self.resend_block(position);
        }
        // `ServerPlayerGameMode.destroyBlock`: el evento puede cancelar antes de
        // quitar el bloque y de soltar el botín.
        if self.break_cancelled(position, state) {
            return self.resend_block(position);
        }
        if self.change_block(position, BLOCK_STATE_AIR)? {
            // Como `ServerPlayerGameMode.destroyBlock`: sin la herramienta correcta no
            // hay botín ni cansancio; con ella decide la tabla de botín del bloque.
            let can_harvest = !self.creative && survival::can_harvest(state, held_item);
            let harvested = if can_harvest {
                self.note_exhaustion(0.005)?;
                self.harvest_drops(position, state, held_item)
            } else {
                Vec::new()
            };
            // El contenido de los contenedores cae siempre (también en creativo).
            for stack in self.on_block_broken(position, state, harvested) {
                self.spawn_drop(position, stack)?;
            }
            self.after_block_broken(position, state, held_item, can_harvest)?;
        }
        Ok(())
    }

    /// Lo que suelta el bloque roto a mano: la tabla de botín si hay, si no el propio objeto.
    fn harvest_drops(
        &self,
        position: BlockCoord,
        state: i32,
        held_item: Option<i32>,
    ) -> Vec<ItemStack> {
        let from_table = self.block_drops.and_then(|tables| {
            let neighbour = |dx: i32, dy: i32, dz: i32| self.block_state(position.offset((dx, dy, dz)));
            tables.drops_with_tool(
                &BlockBreak {
                    state,
                    held_item,
                    explosion_radius: None,
                    by_entity: true,
                    neighbour: &neighbour,
                },
                self.inventory.held(),
            )
        });
        from_table.unwrap_or_else(|| {
            survival::dropped_item(state, held_item)
                .map(ItemStack::one)
                .into_iter()
                .collect()
        })
    }

    fn resend_block(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let state = self.block_state(position);
        self.send(&ClientboundPacket::BlockUpdate { position, state })
    }
}
