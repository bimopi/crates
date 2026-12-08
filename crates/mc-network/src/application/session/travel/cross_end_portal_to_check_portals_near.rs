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

    /// Vuelve del End al punto de reaparición en el overworld.
    fn exit_end_to_overworld(&mut self) -> Result<(), SessionError> {
        let point = self
            .respawn_point
            .filter(|point| point.dimension == Dimension::Overworld);
        self.travel(Dimension::Overworld, move |session| {
            let (x, y, z) = session.respawn_location(point)?.0;
            Ok((x, y, z, session.sent_yaw))
        })
    }

    /// El portal del End: del overworld (o el Nether) a la plataforma de obsidiana;
    /// desde el End, muestra los créditos la primera vez (`WIN_GAME`) y luego devuelve
    /// al punto de reaparición del overworld.
    fn cross_end_portal(&mut self) -> Result<(), SessionError> {
        if self.dimension == Dimension::End {
            if !self.seen_credits {
                self.seen_credits = true;
                self.watching_credits = true;
                self.portal_cooldown_until = Some(Instant::now() + PORTAL_COOLDOWN);
                self.left_portal = false;
                return self.send(&ClientboundPacket::GameEvent {
                    event: GAME_EVENT_WIN_GAME,
                    param: 1.0,
                });
            }
            return self.exit_end_to_overworld();
        }
        self.travel(Dimension::End, |session| {
            let spawn = end_portal::END_SPAWN;
            session.generate_around(spawn.x, spawn.z, 1)?;
            session.place_quietly(&end_portal::platform_blocks())?;
            session.generate_around(0, 0, 1)?;
            // La columna central de roca madre identifica una fuente ya creada,
            // incluso después de reiniciar o si se construye encima de ella.
            let has_fountain = (0..=252).any(|y| {
                (0..=3).all(|dy| session.block_state(BlockCoord::new(0, y + dy, 0)) == end_portal::BEDROCK)
            });
            let defeated = session
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .dragon_defeated();
            if !has_fountain {
                let center = BlockCoord::new(0, session.spawn_surface()? as i32, 0);
                session.place_quietly(&end_portal::exit_fountain(center, defeated))?;
                if defeated {
                    let egg = crate::domain::block_state::default_state("dragon_egg");
                    session.place_quietly(&[(center.offset((0, 4, 0)), egg)])?;
                }
            }
            Ok((
                f64::from(spawn.x) + 0.5,
                f64::from(spawn.y),
                f64::from(spawn.z) + 0.5,
                end_portal::END_SPAWN_YAW,
            ))
        })
    }

    /// Dónde reaparecer en el mundo actual: junto a la cama o el ancla si sigue valiendo
    /// (y si es el ancla, gasta una carga), o `None` si no hay o ya no vale.
    fn spawn_block_location(&mut self, point: RespawnPoint) -> Result<Option<(f64, f64, f64)>, SessionError> {
        self.generate_around(point.position.x, point.position.z, 1)?;
        let found = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            respawn::stand_up_position(&|position| world.block_state(position), point)
        };
        if found.is_some() {
            if let Some(charges) = respawn::anchor_charges(self.block_state(point.position)) {
                self.change_block(point.position, respawn::anchor_with(charges - 1))?;
            }
        }
        Ok(found)
    }

    /// Dónde reaparecer: la cama o el ancla (en su dimensión, que ya debe ser la actual)
    /// o el origen del overworld. Devuelve también si la cama o el ancla falló.
    fn respawn_location(&mut self, point: Option<RespawnPoint>) -> Result<((f64, f64, f64), bool), SessionError> {
        if let Some(point) = point.filter(|point| point.dimension == self.dimension) {
            if let Some(found) = self.spawn_block_location(point)? {
                return Ok((found, false));
            }
        }
        if self.dimension != Dimension::Overworld {
            self.switch_world(Dimension::Overworld);
        }
        let (x, y, z) = self.player_spawn()?;
        Ok(((x, y, z), point.is_some()))
    }

    /// Reaparece tras morir: en la cama o el ancla si sigue en pie, si no en el origen
    /// del overworld (`ServerPlayer.findRespawnAndUseSpawnBlock`).
    fn respawn_after_death(&mut self) -> Result<(), SessionError> {
        self.dead = false;
        self.vitals = Vitals::FULL;
        self.breath = Breath::FRESH;
        self.fall_distance = 0.0;
        if self.dimensions.is_none() {
            self.send_health()?;
            let (x, y, z) = self.player_spawn()?;
            return self.teleport(x, y, z);
        }
        self.entities.set_tracking_epoch(self.entity_id, None);
        let before = self.dimension;
        let point = self.respawn_point;
        self.switch_world(point.map_or(Dimension::Overworld, |point| point.dimension));
        let ((x, y, z), failed) = self.respawn_location(point)?;
        if failed {
            // `block.minecraft.spawn.not_valid`.
            self.respawn_point = None;
        }
        let changed = before != self.dimension;
        self.arrive(x, y, z, self.sent_yaw, changed, 0)?;
        if failed {
            self.message_local("No tienes cama ni ancla de reaparición cargada, o estaba obstruida")?;
        }
        Ok(())
    }

    /// Usar un bloque propio de las dimensiones sobre `position`: cama, ancla y ojo de
    /// ender en un marco. Devuelve `true` si lo gestionó (y no hay que colocar nada más).
    fn use_dimension_block(&mut self, position: BlockCoord) -> Result<bool, SessionError> {
        let clicked = self.block_state(position);
        let held = self.inventory.held();
        let held_item = (!held.is_empty()).then_some(held.item_id);
        if respawn::is_bed(clicked) {
            let outcome = respawn::use_bed(self.dimension, clicked, position);
            self.apply_spawn_block(outcome)?;
            return Ok(true);
        }
        if respawn::anchor_charges(clicked).is_some() {
            let glowstone = held_item == Some(item_ids::GLOWSTONE);
            let outcome = respawn::use_anchor(self.dimension, clicked, position, glowstone);
            if outcome == respawn::BlockUse::Pass {
                return Ok(false);
            }
            if let respawn::BlockUse::Charge(state) = outcome {
                self.change_block(position, state)?;
                if !self.creative {
                    self.consume_held()?;
                }
                return Ok(true);
            }
            self.apply_spawn_block(outcome)?;
            return Ok(true);
        }
        if held_item == Some(item_ids::ENDER_EYE) && end_portal::is_frame(clicked) {
            if !self.may_edit(position) {
                self.resend_block(position)?;
                return Ok(true);
            }
            let Some(with_eye) = end_portal::with_eye(clicked) else {
                return Ok(true);
            };
            self.change_block(position, with_eye)?;
            if !self.creative {
                self.consume_held()?;
            }
            let cells = {
                let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                end_portal::completed_portal(&|cell| world.block_state(cell), position)
            };
            if let Some(cells) = cells {
                let changes: Vec<_> = cells.into_iter().map(|cell| (cell, end_portal::END_PORTAL)).collect();
                self.set_blocks_plain(&changes)?;
            }
            return Ok(true);
        }
        if crate::domain::block_state::is(clicked, "dragon_egg") {
            self.teleport_dragon_egg(position)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Teletransporta un huevo de dragón al pulsarlo o golpearlo en supervivencia.
    fn teleport_dragon_egg(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let moved = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .teleport_dragon_egg(position);
        let Some((dest, state, packed)) = moved else {
            return Ok(());
        };
        self.broadcast_packet(&ClientboundPacket::Combat(
            crate::domain::combat::packets::CombatPacket::LevelEvent {
                event: crate::domain::combat::packets::LEVEL_EVENT_DRAGON_EGG_TELEPORT,
                position,
                data: packed,
            },
        ))?;
        self.broadcast_packet(&ClientboundPacket::BlockUpdate {
            position,
            state: crate::domain::flat_world::BLOCK_STATE_AIR,
        })?;
        self.broadcast_packet(&ClientboundPacket::BlockUpdate {
            position: dest,
            state,
        })?;
        self.update_light(position)?;
        self.update_light(dest)?;
        self.settle_gravity(position)?;
        self.settle_gravity(dest)
    }

    /// Fija la reaparición o hace explotar la cama o el ancla.
    fn apply_spawn_block(&mut self, outcome: respawn::BlockUse) -> Result<(), SessionError> {
        match outcome {
            respawn::BlockUse::SetSpawn(point) => {
                let changed = self.respawn_point != Some(point);
                self.respawn_point = Some(point);
                if changed {
                    // `block.minecraft.set_spawn`.
                    self.message_local("Punto de reaparición establecido")?;
                }
                let day_time = self.overworld_time().rem_euclid(24_000);
                let thundering = {
                    let world = match self.dimensions {
                        Some(dimensions) => dimensions.world(Dimension::Overworld),
                        None => self.world,
                    };
                    world.lock().unwrap_or_else(PoisonError::into_inner).weather()
                        == crate::domain::weather::THUNDER
                };
                if respawn::is_bed(self.block_state(point.position))
                    && !thundering
                    && !(NIGHT_START..NIGHT_END).contains(&day_time)
                {
                    // `block.minecraft.bed.no_sleep`.
                    self.message_local("Solo puedes dormir de noche o durante una tormenta")?;
                }
            }
            respawn::BlockUse::Explode(cells) => {
                // `bed_rule.destroy_on_use` / el ancla fuera del Nether: el bloque se
                // quita y explota donde estaba. Se usa la explosión del TNT (radio 4,
                // sin fuego); vanilla usa radio 5 con fuego.
                for &cell in &cells {
                    self.change_block(cell, BLOCK_STATE_AIR)?;
                }
                if let Some(&center) = cells.first() {
                    let entity_id = self.entities.allocate_entity_id();
                    self.world
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .prime(entity_id, center, 1);
                    self.broadcast_packet(&tnt::add_entity_packet(entity_id, center))?;
                }
            }
            respawn::BlockUse::Charge(_) | respawn::BlockUse::Pass => {}
        }
        Ok(())
    }

    /// Tras cambiar un bloque: si era parte del marco de un portal del Nether, el
    /// portal de al lado se apaga (`NetherPortalBlock.updateShape`).
    fn check_portals_near(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let neighbours = [
            position.offset((1, 0, 0)),
            position.offset((-1, 0, 0)),
            position.offset((0, 1, 0)),
            position.offset((0, -1, 0)),
            position.offset((0, 0, 1)),
            position.offset((0, 0, -1)),
        ];
        let min_y = self.dimension.min_y();
        for neighbour in neighbours {
            let broken = {
                let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                let get = |cell: BlockCoord| world.block_state(cell);
                !nether_portal::portal_survives(&get, neighbour, min_y)
            };
            if broken {
                // Al quitar uno, sus vecinos de portal se revisan en cadena.
                self.change_block(neighbour, BLOCK_STATE_AIR)?;
            }
        }
        Ok(())
    }

    /// Puerta del End: desde las islas se vuelve a la plataforma o puerta vinculada; desde
    /// el centro se busca o crea la puerta de retorno + isla de aterrizaje.
    pub(super) fn cross_end_gateway(&mut self, cell: BlockCoord) -> Result<(), SessionError> {
        if self.dimension != Dimension::End {
            return Ok(());
        }
        let valid = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            crate::domain::block_state::is(world.block_state(cell), "end_gateway")
                && world.trigger_end_gateway_cooldown(cell)
        };
        if !valid {
            return Ok(());
        }
        if let Some(block) = crate::domain::block_state::by_name("end_gateway") {
            self.broadcast_progression(
                crate::domain::progression_packets::ProgressionPacket::BlockEvent {
                    position: cell,
                    action: 1,
                    param: 0,
                    block: block.index() as i32,
                },
            )?;
        }
        let (x, y, z) = self.resolve_end_gateway(cell)?;
        self.teleport(x, y, z)?;
        self.portal_cooldown_until = Some(Instant::now() + PORTAL_COOLDOWN);
        self.left_portal = false;
        Ok(())
    }

    /// `TheEndGatewayBlockEntity.getPortalPosition` + `findOrCreateValidTeleportPos`.
    fn resolve_end_gateway(&mut self, cell: BlockCoord) -> Result<(f64, f64, f64), SessionError> {
        use crate::domain::dimensions::end_fight;
        let existing = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.end_gateway_config(cell)
        };
        if let Some(cfg) = existing {
            if !cfg.exact {
                self.generate_around(cfg.exit.x, cfg.exit.z, 1)?;
            } else {
                self.generate_around(cfg.exit.x, cfg.exit.z, 0)?;
            }
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            return Ok(end_fight::find_exit_position(
                &|p| world.block_state(p),
                cfg.exit,
                cfg.exact,
            ));
        }
        if cell.x.abs() > 320 || cell.z.abs() > 320 {
            let spawn = end_portal::END_SPAWN;
            self.generate_around(spawn.x, spawn.z, 1)?;
            return Ok((
                f64::from(spawn.x) + 0.5,
                f64::from(spawn.y),
                f64::from(spawn.z) + 0.5,
            ));
        }
        // `findExitPortalXZPosTentative`: retrocede hasta 16 chunks mientras no esté vacío,
        // luego avanza hasta 16 chunks mientras esté vacío.
        let len = (f64::from(cell.x).powi(2) + f64::from(cell.z).powi(2)).sqrt();
        let (dx, dz) = if len > 1e-6 {
            (f64::from(cell.x) / len, f64::from(cell.z) / len)
        } else {
            (1.0, 0.0)
        };
        let (mut px, mut pz) = (dx * 1_024.0, dz * 1_024.0);
        for _ in 0..16 {
            let (cx, cz) = ((px / 16.0).floor() as i32, (pz / 16.0).floor() as i32);
            self.generate_around(cx * 16, cz * 16, 0)?;
            let empty = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_end_chunk_empty(cx, cz);
            if empty {
                break;
            }
            px -= dx * 16.0;
            pz -= dz * 16.0;
        }
        for _ in 0..16 {
            let (cx, cz) = ((px / 16.0).floor() as i32, (pz / 16.0).floor() as i32);
            self.generate_around(cx * 16, cz * 16, 0)?;
            let empty = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_end_chunk_empty(cx, cz);
            if !empty {
                break;
            }
            px += dx * 16.0;
            pz += dz * 16.0;
        }
        let (cx, cz) = ((px / 16.0).floor() as i32, (pz / 16.0).floor() as i32);
        self.generate_around(cx * 16 + 8, cz * 16 + 8, 1)?;
        let valid = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            end_fight::find_valid_spawn_in_chunk(&|p| world.block_state(p), cx, cz)
        };
        let spot = match valid {
            Some(found) => found,
            None => {
                let origin = BlockCoord::new((px + 0.5).floor() as i32, 75, (pz + 0.5).floor() as i32);
                self.place_quietly(&end_fight::place_end_island_blocks(origin))?;
                origin
            }
        };
        self.generate_around(spot.x, spot.z, 1)?;
        let tallest = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            end_fight::tallest_block(&|p| world.block_state(p), spot, 16, true)
        };
        let exit = tallest.offset((0, 10, 0));
        self.generate_around(exit.x, exit.z, 1)?;
        self.place_quietly(&end_fight::gateway_shell(exit))?;
        {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.set_end_gateway_config(exit, cell, false);
            world.set_end_gateway_config(cell, exit, false);
        }
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(end_fight::find_exit_position(
            &|p| world.block_state(p),
            exit,
            false,
        ))
    }

    /// `EndCrystalItem.useOn`: sobre obsidiana o roca madre con aire encima y sin entidades
    /// en la casilla 1×2×1. En el End puede iniciar la re-invocación del dragón.
    pub(super) fn place_end_crystal(&mut self, clicked: BlockCoord) -> Result<(), SessionError> {
        if self.dimension != Dimension::End {
            return Ok(());
        }
        let clicked_state = self.block_state(clicked);
        if !crate::domain::block_state::is(clicked_state, "obsidian")
            && !crate::domain::block_state::is(clicked_state, "bedrock")
        {
            return Ok(());
        }
        let above = clicked.offset((0, 1, 0));
        if !self.may_edit(above) || self.block_state(above) != BLOCK_STATE_AIR {
            return Ok(());
        }
        let min_x = f64::from(above.x);
        let min_y = f64::from(above.y);
        let min_z = f64::from(above.z);
        let player_in = self.entities.snapshot().into_iter().any(|p| {
            p.x + 0.3 > min_x
                && p.x - 0.3 < min_x + 1.0
                && p.y + 1.8 > min_y
                && p.y < min_y + 2.0
                && p.z + 0.3 > min_z
                && p.z - 0.3 < min_z + 1.0
        });
        let blocked = player_in || {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.end_crystal_space_occupied(above)
                || world.mobs().into_iter().any(|m| {
                    m.is_alive()
                        && m.x + 0.5 > min_x
                        && m.x - 0.5 < min_x + 1.0
                        && m.y + 1.8 > min_y
                        && m.y < min_y + 2.0
                        && m.z + 0.5 > min_z
                        && m.z - 0.5 < min_z + 1.0
                })
        };
        if blocked {
            return Ok(());
        }
        let events = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.place_end_crystal(min_x + 0.5, min_y, min_z + 0.5, || {
                self.entities.allocate_entity_id()
            })
        };
        for body in &events.spawn {
            self.broadcast_packet(&crate::domain::dimensions::end_fight::spawn_packet(body))?;
        }
        for item in &events.data {
            self.broadcast_packet(&crate::domain::dimensions::end_fight::datum_packet(item))?;
        }
        for &(position, state) in &events.blocks {
            self.broadcast_packet(&ClientboundPacket::BlockUpdate { position, state })?;
        }
        if !self.creative {
            self.consume_held()?;
        }
        Ok(())
    }
}
