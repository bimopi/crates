/// Tras cruzar no se vuelve a cruzar hasta pasado esto y haber salido del portal.
const PORTAL_COOLDOWN: Duration = Duration::from_millis(50 * nether_portal::PORTAL_COOLDOWN_TICKS as u64);
/// `GameEvent.LEVEL_CHUNKS_LOAD_START`: el cliente espera a los chunks del nivel nuevo.
const RESPAWN_KEEP_ALL: u8 = 3;
/// Hora del día (en tics) a partir de la que se puede dormir (`can_sleep: when_dark`).
const NIGHT_START: i64 = 12_542;
const NIGHT_END: i64 = 23_460;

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
    /// Juega con las tres dimensiones: el mundo y el difusor que se pasaron a `new`
    /// deben ser los del overworld de este conjunto.
    pub fn with_dimensions(mut self, dimensions: &'a Dimensions<B>) -> Self {
        self.dimensions = Some(dimensions);
        self.world = dimensions.world(Dimension::Overworld);
        self.broadcaster = dimensions.broadcaster(Dimension::Overworld);
        self
    }

    /// Un marco para todos los jugadores de todas las dimensiones (chat, lista).
    fn broadcast_everywhere(&mut self, framed: Vec<u8>) {
        match self.dimensions {
            Some(dimensions) => dimensions.broadcast_all(framed),
            None => self.broadcaster.broadcast(framed),
        }
    }

    /// Como `broadcast_everywhere`, sin mandárselo a esta conexión.
    fn broadcast_everywhere_except(&mut self, framed: Vec<u8>) {
        let subscription = self.subscription.unwrap_or(u64::MAX);
        match self.dimensions {
            Some(dimensions) => dimensions.broadcast_all_except(self.dimension, subscription, framed),
            None => self.broadcaster.broadcast_except(subscription, framed),
        }
    }

    /// Un paquete para todos los jugadores de todas las dimensiones.
    fn broadcast_packet_everywhere(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        self.broadcast_everywhere(frame::encode(&payload));
        Ok(())
    }

    /// Un paquete para todos los de todas las dimensiones menos esta conexión.
    fn broadcast_packet_everywhere_except(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        self.broadcast_everywhere_except(frame::encode(&payload));
        Ok(())
    }

    /// Un marco para una sola conexión, esté en la dimensión que esté.
    fn send_to_subscription(&mut self, subscription: u64, framed: Vec<u8>) {
        match self.dimensions {
            Some(dimensions) => {
                for (_, _, broadcaster) in dimensions.each() {
                    broadcaster.send_to(subscription, framed.clone());
                }
            }
            None => self.broadcaster.send_to(subscription, framed),
        }
    }

    /// ¿Está ese jugador en la misma dimensión que este?
    fn same_dimension(&self, entity_id: i32) -> bool {
        self.dimensions
            .is_none_or(|dimensions| dimensions.player_dimension(entity_id) == self.dimension)
    }

    /// Hora del mundo: la del overworld, que es la que avanza.
    fn overworld_time(&self) -> i64 {
        let world = match self.dimensions {
            Some(dimensions) => dimensions.world(Dimension::Overworld),
            None => self.world,
        };
        world.lock().unwrap_or_else(PoisonError::into_inner).time()
    }

    /// Cambia el mundo, el difusor y los generadores de esta conexión a otra dimensión.
    /// Al salir del End quita la barra del dragón: el cliente no la borra solo.
    /// Los chunks del nivel anterior se olvidan.
    fn switch_world(&mut self, to: Dimension) {
        let Some(dimensions) = self.dimensions else {
            return;
        };
        if to == self.dimension {
            return;
        }
        if self.dimension == Dimension::End {
            self.drop_end_boss_bar();
        }
        if let Some(id) = self.subscription.take() {
            self.broadcaster.unregister(id);
        }
        self.world = dimensions.world(to);
        self.broadcaster = dimensions.broadcaster(to);
        self.dimension = to;
        if self.joined {
            let (id, receiver) = self.broadcaster.register();
            self.subscription = Some(id);
            self.chat_rx = Some(receiver);
            dimensions.set_player(self.entity_id, to);
            if let Some(hub) = self.hub {
                hub.set_subscription(self.entity_id, id);
            }
        }
        self.loaded_chunks.clear();
        self.pending_chunks.clear();
        self.chunk_center = None;
    }

    /// `ClientboundBossEventPacket` de quitar, solo para esta conexión.
    fn drop_end_boss_bar(&mut self) {
        let bar = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .end_boss_bar();
        if let Some((entity_id, _)) = bar {
            let _ = self.send(&crate::domain::dimensions::end_fight::boss_packet(
                crate::domain::dimensions::end_fight::EndBoss::Remove { entity_id },
            ));
        }
    }

    /// Genera los chunks alrededor de un bloque en el mundo actual.
    fn generate_around(&mut self, x: i32, z: i32, radius: i32) -> Result<(), SessionError> {
        let chunks = chunks_around(x.div_euclid(16), z.div_euclid(16), radius);
        self.prepare_full_chunks(&chunks)
    }

    /// Pone bloques en el mundo actual y los anuncia a los demás de la dimensión (este
    /// cliente los verá al recibir sus chunks).
    fn place_quietly(&mut self, changes: &[(BlockCoord, i32)]) -> Result<(), SessionError> {
        let changed: Vec<(BlockCoord, i32)> = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            changes
                .iter()
                .copied()
                .filter(|&(position, state)| world.set_block_state(position, state))
                .collect()
        };
        for (position, state) in changed {
            self.broadcast_except(&ClientboundPacket::BlockUpdate { position, state })?;
        }
        Ok(())
    }

    /// Pone bloques sin avisar a los vecinos (la bandera 18 de vanilla): el portal se
    /// enciende entero de golpe, sin que cada casilla nueva vea un marco a medias.
    fn set_blocks_plain(&mut self, changes: &[(BlockCoord, i32)]) -> Result<(), SessionError> {
        let changed: Vec<(BlockCoord, i32)> = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            changes
                .iter()
                .copied()
                .filter(|&(position, state)| world.set_block_state(position, state))
                .collect()
        };
        for &(position, state) in &changed {
            self.broadcast_packet(&ClientboundPacket::BlockUpdate { position, state })?;
        }
        if let Some(&(position, _)) = changed.first() {
            self.update_light(position)?;
        }
        Ok(())
    }

    /// Llega al mundo actual (ya cambiado con `switch_world`): `Respawn`, habilidades,
    /// chunks, posición, y se anuncia a los de la dimensión. Es el
    /// `ServerPlayer.teleport` de vanilla entre niveles, y la reaparición tras morir.
    fn arrive(&mut self, x: f64, y: f64, z: f64, yaw: f32, changed_level: bool, data_to_keep: u8) -> Result<(), SessionError> {
        if changed_level {
            self.clear_visible_players()?;
        }
        let dimension_type_id = self.registry_index(DIMENSION_TYPE_REGISTRY, self.dimension.dimension_type())?;
        self.send(&ClientboundPacket::Respawn {
            dimension_type_id,
            dimension: self.dimension,
            game_mode: i32::from(self.server.game_mode),
            data_to_keep,
        })?;
        self.send_abilities()?;
        self.send(&ClientboundPacket::GameEvent {
            event: GAME_EVENT_LOAD_CHUNKS,
            param: 0.0,
        })?;
        let time = self.overworld_time();
        self.send(&ClientboundPacket::SetTime { total_ticks: time })?;
        let weather = if self.dimension.has_weather() {
            self.world.lock().unwrap_or_else(PoisonError::into_inner).weather()
        } else {
            0
        };
        for packet in world_tick::weather_packets(weather) {
            self.send(&packet)?;
        }
        self.send(&ClientboundPacket::SetChunkCacheRadius {
            radius: self.view_distance,
        })?;
        if changed_level {
            self.loaded_chunks.clear();
            self.chunk_center = None;
        }
        self.fall_distance = 0.0;
        self.ensure_chunks(x, z)?;
        let pitch = self.sent_pitch;
        self.send_position(x, y, z, yaw, pitch)?;
        self.remember_motion(Some((x, y, z)), Some((yaw, pitch)), true);
        self.send_inventory()?;
        self.send_health()?;
        self.send_experience()?;
        if data_to_keep == RESPAWN_KEEP_ALL {
            if self.combat.absorption > 0.0 {
                self.send_absorption()?;
            }
            let effects: Vec<_> = self.combat.effects.iter().copied().collect();
            for instance in effects {
                self.send(&ClientboundPacket::Combat(CombatPacket::UpdateEffect {
                    entity_id: self.entity_id,
                    effect: instance.effect.0,
                    amplifier: instance.amplifier,
                    duration: instance.duration,
                    flags: instance.flags(),
                }))?;
            }
        }
        if changed_level {
            self.send_existing_drops()?;
            self.send_existing_mobs()?;
            self.send_combat_world()?;
        }
        self.sync_equipment()?;
        self.tracking_epoch = self.tracking_epoch.wrapping_add(1);
        self.entities.set_tracking_epoch(self.entity_id, Some(self.tracking_epoch));
        Ok(())
    }

    /// Cambia de dimensión y aparece en `(x, y, z)`. Los de la dimensión de antes ven
    /// desaparecer al jugador.
    fn travel(&mut self, to: Dimension, prepare: impl FnOnce(&mut Self) -> Result<(f64, f64, f64, f32), SessionError>) -> Result<(), SessionError> {
        if self.dimensions.is_none() {
            return Ok(());
        }
        self.entities.set_tracking_epoch(self.entity_id, None);
        let changed = to != self.dimension;
        self.switch_world(to);
        let (x, y, z, yaw) = prepare(self)?;
        println!("[dimensión] {} viaja a {} ({x:.1} {y:.1} {z:.1})", self.player_name, to.key());
        self.arrive(x, y, z, yaw, changed, RESPAWN_KEEP_ALL)?;
        self.portal_entered = None;
        self.portal_cooldown_until = Some(Instant::now() + PORTAL_COOLDOWN);
        self.left_portal = false;
        Ok(())
    }

    /// Mira si el jugador está en un portal y, si lleva el tiempo suficiente, cruza.
    /// Se llama en cada vuelta del bucle de la sesión.
    fn tick_portal(&mut self) -> Result<(), SessionError> {
        if !self.joined
            || self.dead
            || self.watching_credits
            || self.dimensions.is_none()
            || self.awaiting_teleport.is_some()
        {
            return Ok(());
        }
        let Some((x, y, z)) = self.feet() else {
            return Ok(());
        };
        let feet = BlockCoord::new(x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let (at_feet, at_head) = (self.block_state(feet), self.block_state(feet.offset((0, 1, 0))));
        let in_end_portal = at_feet == end_portal::END_PORTAL;
        let in_nether_portal = nether_portal::is_portal(at_feet) || nether_portal::is_portal(at_head);
        let gateway_at_feet = crate::domain::block_state::is(at_feet, "end_gateway");
        let gateway_at_head = crate::domain::block_state::is(at_head, "end_gateway");
        if !in_end_portal && !in_nether_portal && !gateway_at_feet && !gateway_at_head {
            self.portal_entered = None;
            self.left_portal = true;
            return Ok(());
        }
        let cooling = self.portal_cooldown_until.is_some_and(|until| Instant::now() < until);
        if cooling || !self.left_portal {
            return Ok(());
        }
        if in_end_portal {
            return self.cross_end_portal();
        }
        if gateway_at_feet || gateway_at_head {
            let cell = if gateway_at_feet { feet } else { feet.offset((0, 1, 0)) };
            return self.cross_end_gateway(cell);
        }
        let (allow_nether, delay_ticks) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            let rules = world.game_rules();
            let delay = if self.creative {
                rules.int("players_nether_portal_creative_delay")
            } else {
                rules.int("players_nether_portal_default_delay")
            };
            (rules.bool("allow_entering_nether_using_portals"), delay.max(0) as u64)
        };
        if !allow_nether {
            return Ok(());
        }
        let entered = *self.portal_entered.get_or_insert_with(Instant::now);
        let needed = Duration::from_millis(50 * delay_ticks);
        if entered.elapsed() < needed {
            return Ok(());
        }
        let axis = nether_portal::portal_axis(at_feet)
            .or_else(|| nether_portal::portal_axis(at_head))
            .unwrap_or(nether_portal::Axis::X);
        self.cross_nether_portal(x, y, z, axis)
    }

    /// `NetherPortalBlock.getExitPortal`: busca un portal cerca de las coordenadas
    /// escaladas en la otra dimensión y, si no hay, crea uno.
    fn cross_nether_portal(&mut self, x: f64, y: f64, z: f64, axis: nether_portal::Axis) -> Result<(), SessionError> {
        let from = self.dimension;
        let to = match from {
            Dimension::Nether => Dimension::Overworld,
            Dimension::Overworld => Dimension::Nether,
            Dimension::End => return Ok(()),
        };
        let target_x = dimensions::scaled_coordinate(x, from, to).floor() as i32;
        let target_z = dimensions::scaled_coordinate(z, from, to).floor() as i32;
        let max_placeable = to.min_y() + to.logical_height() - 1;
        let target = BlockCoord::new(target_x, (y.floor() as i32).clamp(to.min_y(), max_placeable), target_z);
        let radius = if to == Dimension::Nether {
            nether_portal::NETHER_SEARCH_RADIUS
        } else {
            nether_portal::OVERWORLD_SEARCH_RADIUS
        };
        self.travel(to, move |session| {
            let existing = {
                let world = session.world.lock().unwrap_or_else(PoisonError::into_inner);
                nether_portal::closest_portal(world.nether_portals().into_iter(), target, radius)
            };
            let portal = match existing {
                Some(found) => {
                    session.generate_around(found.x, found.z, 1)?;
                    found
                }
                None => {
                    session.generate_around(target.x, target.z, 2)?;
                    let created = {
                        let world = session.world.lock().unwrap_or_else(PoisonError::into_inner);
                        let get = |position: BlockCoord| world.block_state(position);
                        let height = |x: i32, z: i32| world.motion_blocking_height(x, z);
                        let portal_world = nether_portal::PortalWorld {
                            get: &get,
                            motion_blocking: &height,
                            min_y: to.min_y(),
                            max_placeable_y: max_placeable,
                        };
                        nether_portal::create_portal(&portal_world, target, axis)
                    };
                    match created {
                        Some((corner, changes)) => {
                            session.place_quietly(&changes)?;
                            corner
                        }
                        None => target,
                    }
                }
            };
            let (px, py, pz) = {
                let world = session.world.lock().unwrap_or_else(PoisonError::into_inner);
                nether_portal::arrival_point(&|position| world.block_state(position), portal)
            };
            Ok((px, py, pz, session.sent_yaw))
        })
    }
}
include!("travel/cross_end_portal_to_check_portals_near.rs");
