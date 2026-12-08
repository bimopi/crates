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
    /// Herramienta, Eficiencia, efectos (Prisa / Fatiga), ojos bajo el agua y estar en el aire
    /// (`Player.getDestroySpeed`).
    fn dig(&self) -> survival::Dig {
        let held = self.inventory.held();
        let underwater = self.feet().is_some_and(|(x, y, z)| {
            self.world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .eyes_in_water(x, y, z)
        });
        let haste = match (
            self.combat.effects.amplifier(Effect::HASTE),
            self.combat.effects.amplifier(Effect::CONDUIT_POWER),
        ) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        survival::Dig {
            item: (!held.is_empty()).then_some(held.item_id),
            efficiency: held.enchantment_level("efficiency"),
            underwater,
            aqua_affinity: self.inventory.armor(3).enchantment_level("aqua_affinity"),
            in_air: !self.sent_on_ground,
            haste,
            mining_fatigue: self.combat.effects.amplifier(Effect::MINING_FATIGUE),
        }
    }

    fn change_block(&mut self, position: BlockCoord, state: i32) -> Result<bool, SessionError> {
        let (changed, light_changed) = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            let old = world.block_state(position);
            let changed = world.set_block_state(position, state);
            (changed, crate::domain::light::state_light(old) != crate::domain::light::state_light(state))
        };
        if changed {
            let payload = packet::encode_clientbound(
                &ClientboundPacket::BlockUpdate { position, state },
                self.encoder,
            )?;
            self.broadcaster.broadcast(frame::encode(&payload));
            self.refresh_redstone(position)?;
            self.ignite_nearby_tnt(&[position])?;
            // La luz solo se recalcula y reenvía si cambió emisión u opacidad: romper
            // hojarasca, hierba o flores ya no recalcula chunks enteros.
            if light_changed {
                self.update_light(position)?;
            }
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
                let state = self.block_state(position);
                if crate::domain::block_state::is(state, "dragon_egg") {
                    self.breaking = None;
                    return self.teleport_dragon_egg(position);
                }
                match survival::break_time_of(state, self.dig()) {
                // Dureza cero: el cliente lo quita en el mismo paquete de inicio.
                Some(time) if time.is_zero() => {
                    self.breaking = None;
                    self.break_block(position)?;
                }
                Some(_) => self.breaking = Some((position, Instant::now())),
                    None => {
                        self.breaking = None;
                        self.resend_block(position)?;
                    }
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
                let dig = self.dig();
                let ready = self.breaking.is_some_and(|(started, at)| {
                    started == position
                        && survival::break_time_of(state, dig)
                            .is_some_and(|time| survival::dig_complete(at.elapsed(), time))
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

    /// Usa el cubo de `menu_slot` como `BucketItem.use` / `emptyContents`, con la mirada del
    /// cliente. El vacío recoge la fuente; el lleno vierte en aire, fluido o bloque reemplazable
    /// y evapora el agua en el Nether.
    fn use_bucket(
        &mut self,
        menu_slot: usize,
        item_id: i32,
        yaw: f32,
        pitch: f32,
    ) -> Result<(), SessionError> {
        if item_id == EMPTY_BUCKET {
            let Some(hit) =
                self.trace_look(yaw, pitch, |state| fluid::is_source(state) || is_solid(state))
            else {
                return self.resync_slot(menu_slot);
            };
            let state = self.block_state(hit.hit);
            if !fluid::is_source(state) || !self.may_interact(hit.hit) {
                self.resend_block(hit.hit)?;
                return self.resync_slot(menu_slot);
            }
            let full = if fluid::is_water(state) {
                WATER_BUCKET
            } else {
                LAVA_BUCKET
            };
            if self.change_block(hit.hit, BLOCK_STATE_AIR)? {
                self.transform_used_item(menu_slot, full, true)?;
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
            return self.resync_slot(menu_slot);
        };
        // `BucketItem.emptyContents`: el fluido entra en aire, otro fluido o bloque reemplazable.
        let current = self.block_state(target);
        let may_replace = current == BLOCK_STATE_AIR
            || fluid::is_fluid(current)
            || crate::domain::block_state::in_tag(
                current,
                crate::domain::block_state::tag::REPLACEABLE,
            );
        if !may_replace || !self.may_interact(target) {
            self.resend_block(target)?;
            return self.resync_slot(menu_slot);
        }
        // `EnvironmentAttributes.WATER_EVAPORATES`: el agua se evapora en el Nether.
        if item_id == WATER_BUCKET && self.dimension == Dimension::Nether {
            self.broadcast_packet(&ClientboundPacket::Combat(CombatPacket::Sound {
                name: "minecraft:block.fire.extinguish",
                source: SoundSource::Blocks,
                position: (
                    f64::from(target.x) + 0.5,
                    f64::from(target.y) + 0.5,
                    f64::from(target.z) + 0.5,
                ),
                volume: 0.5,
                pitch: 2.6,
                seed: 0,
            }))?;
            self.transform_used_item(menu_slot, EMPTY_BUCKET, false)?;
            return Ok(());
        }
        if self.change_block(target, source)? {
            self.transform_used_item(menu_slot, EMPTY_BUCKET, false)?;
        }
        self.wake_fluid_at(target);
        Ok(())
    }
}
include!("blocks/handle_place_to_resend_block.rs");
