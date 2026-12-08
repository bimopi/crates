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
        // Cama, ancla y ojo de ender: lo propio de las dimensiones va primero.
        if self.use_dimension_block(position)? {
            return Ok(());
        }
        if self.combat.fall_flying
            && self.boost_firework(inventory::HOTBAR_MENU_START + self.inventory.selected())?
        {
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
            if held.item_id == item_ids::END_CRYSTAL {
                return self.place_end_crystal(position);
            }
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
            let replaceable = |s: i32| {
                s == BLOCK_STATE_AIR
                    || fluid::is_fluid(s)
                    || crate::domain::block_state::in_tag(
                        s,
                        crate::domain::block_state::tag::REPLACEABLE,
                    )
            };
            if !replaceable(self.block_state(lower_position))
                || !replaceable(self.block_state(upper_position))
                || !supported
                || self.placement_blocked(lower_position, lower)
                || self.placement_blocked(upper_position, upper)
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
        } else if let Some(more) = placement_rules::stack_more(clicked_state, state) {
            // Hojarasca, pétalos, velas...: otro igual suma un segmento (de 3 a 4, no a 1).
            (position, more)
        } else if crate::domain::block_state::in_tag(
            clicked_state,
            crate::domain::block_state::tag::REPLACEABLE,
        ) {
            // Bloques como el pasto, las flores y la nieve se sustituyen al
            // colocar algo justo en su casilla, aunque se haya pulsado su cara.
            (position, state)
        } else if let Some(more) = placement_rules::stack_more(adjacent_state, state) {
            (adjacent, more)
        } else if let Some(double) = placement_rules::merge_slab(adjacent_state, state, None, hit_y) {
            (adjacent, double)
        } else {
            // `BlockPlaceContext.canPlace`: la casilla destino debe ser reemplazable (aire,
            // fluido o `#minecraft:replaceable`); antes se sobrescribía cualquier bloque sólido.
            let adjacent_replaceable = adjacent_state == BLOCK_STATE_AIR
                || fluid::is_fluid(adjacent_state)
                || crate::domain::block_state::in_tag(
                    adjacent_state,
                    crate::domain::block_state::tag::REPLACEABLE,
                );
            if !adjacent_replaceable {
                return self.resend_block(adjacent);
            }
            (adjacent, state)
        };
        if !self.may_edit(target) {
            return self.resend_block(target);
        }
        let has_support = neighbor_updates::drop_item_if_unsupported(target, state, |near| {
            self.block_state(near)
        })
        .is_none();
        if self.placement_blocked(target, state) || !has_support {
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
            let block_drops_rule = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .game_rules()
                .bool("block_drops");
            let can_harvest = !self.creative && survival::can_harvest(state, held_item);
            let harvested = if can_harvest && block_drops_rule {
                self.note_exhaustion(0.005)?;
                self.harvest_drops(position, state, held_item)
            } else {
                if can_harvest {
                    self.note_exhaustion(0.005)?;
                }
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
