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

    /// El portal del End: del overworld (o el Nether) a la plataforma de obsidiana;
    /// desde el End, de vuelta al punto de reaparición del overworld.
    fn cross_end_portal(&mut self) -> Result<(), SessionError> {
        if self.dimension == Dimension::End {
            let point = self.respawn_point.filter(|point| point.dimension == Dimension::Overworld);
            return self.travel(Dimension::Overworld, move |session| {
                let (x, y, z) = session.respawn_location(point)?.0;
                Ok((x, y, z, session.sent_yaw))
            });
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

    /// Usar un bloque o un objeto propio de las dimensiones sobre `position`: cama,
    /// ancla, mechero o carga ígnea (encender el portal) y ojo de ender en un marco.
    /// Devuelve `true` si lo gestionó (y no hay que colocar nada más).
    fn use_dimension_block(&mut self, position: BlockCoord, offset: (i32, i32, i32)) -> Result<bool, SessionError> {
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
        if matches!(held_item, Some(item_ids::FLINT_AND_STEEL | item_ids::FIRE_CHARGE)) {
            let target = position.offset(offset);
            if self.block_state(target) != BLOCK_STATE_AIR {
                return Ok(true);
            }
            // `BaseFireBlock.onPlace`: en el overworld y el Nether, el fuego dentro de un
            // marco vacío enciende el portal; si no, queda fuego.
            let shape = if self.dimension == Dimension::End {
                None
            } else {
                let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                nether_portal::find_empty_shape(
                    &|cell| world.block_state(cell),
                    target,
                    nether_portal::Axis::X,
                    self.dimension.min_y(),
                )
            };
            match shape {
                Some(shape) => self.set_blocks_plain(&shape.portal_blocks())?,
                None => {
                    let below = self.block_state(target.offset((0, -1, 0)));
                    if heightmap::blocks_motion(below) {
                        self.change_block(target, FIRE)?;
                    }
                }
            }
            if !self.creative && held_item == Some(item_ids::FIRE_CHARGE) {
                self.consume_held()?;
            }
            return Ok(true);
        }
        Ok(false)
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
                if respawn::is_bed(self.block_state(point.position))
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

    /// Puerta del End: desde las islas se vuelve a la plataforma; desde el centro
    /// se sale al anillo de islas, sobre el primer suelo que haya.
    fn cross_end_gateway(&mut self, cell: BlockCoord) -> Result<(), SessionError> {
        if self.dimension != Dimension::End {
            return Ok(());
        }
        let trip = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.use_end_gateway(cell)
        };
        let Some(trip) = trip else {
            return Ok(());
        };
        if !trip.blocks.is_empty() {
            self.place_quietly(&trip.blocks)?;
        }
        let block_x = trip.x.floor() as i32;
        let block_z = trip.z.floor() as i32;
        self.generate_around(block_x, block_z, 2)?;
        let (x, y, z) = if trip.exact_y {
            (trip.x, trip.y, trip.z)
        } else {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            let mut found = None;
            for radius in 0i32..32 {
                for dz in -radius..=radius {
                    for dx in -radius..=radius {
                        if radius > 0 && dx.abs() != radius && dz.abs() != radius {
                            continue;
                        }
                        let height = world.motion_blocking_height(block_x + dx, block_z + dz);
                        if height > 0 {
                            found = Some((
                                f64::from(block_x + dx) + 0.5,
                                f64::from(height),
                                f64::from(block_z + dz) + 0.5,
                            ));
                            break;
                        }
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            found.unwrap_or((trip.x, 80.0, trip.z))
        };
        self.teleport(x, y, z)?;
        self.portal_cooldown_until = Some(Instant::now() + PORTAL_COOLDOWN);
        self.left_portal = false;
        Ok(())
    }
}
