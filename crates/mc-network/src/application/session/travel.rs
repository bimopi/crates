/// Estado de fuego sin lados (`fire[age=0]`, el por defecto).
const FIRE: i32 = 4_962;
/// Tiempo que hay que estar en el portal del Nether, por modo (`getPortalTransitionTime`).
const PORTAL_TIME_SURVIVAL: Duration =
    Duration::from_millis(50 * nether_portal::SURVIVAL_TRANSITION_TICKS as u64);
const PORTAL_TIME_CREATIVE: Duration =
    Duration::from_millis(50 * nether_portal::CREATIVE_TRANSITION_TICKS as u64);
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

    /// Cambia el mundo, el difusor y los generadores de esta conexión a otra dimensión,
    /// sin mandar nada al cliente. Los chunks del nivel anterior se olvidan.
    fn switch_world(&mut self, to: Dimension) {
        let Some(dimensions) = self.dimensions else {
            return;
        };
        if to == self.dimension {
            return;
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
        let dimension_type_id = self.registry_index(DIMENSION_TYPE_REGISTRY, self.dimension.dimension_type())?;
        self.send(&ClientboundPacket::Respawn {
            dimension_type_id,
            dimension: self.dimension,
            game_mode: if self.creative { 1 } else { 0 },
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
        self.entities.update_position(self.entity_id, x, y, z);
        self.entities.update_rotation(self.entity_id, yaw, pitch);
        self.sent_x = x;
        self.sent_y = y;
        self.sent_z = z;
        self.sent_yaw = yaw;
        self.send_inventory()?;
        self.send_health()?;
        if changed_level {
            self.send_existing_drops()?;
            self.send_existing_mobs()?;
            self.send_players_here()?;
        }
        self.broadcast_except(&ClientboundPacket::AddPlayerEntity {
            entity_id: self.entity_id,
            uuid: self.uuid,
            x,
            y,
            z,
            yaw,
            pitch,
        })?;
        self.sync_equipment()?;
        Ok(())
    }

    /// Manda los jugadores que ya están en la dimensión actual.
    fn send_players_here(&mut self) -> Result<(), SessionError> {
        let others: Vec<_> = self
            .entities
            .snapshot()
            .into_iter()
            .filter(|player| player.entity_id != self.entity_id && self.same_dimension(player.entity_id))
            .collect();
        for player in others {
            self.send(&ClientboundPacket::AddPlayerEntity {
                entity_id: player.entity_id,
                uuid: player.uuid,
                x: player.x,
                y: player.y,
                z: player.z,
                yaw: player.yaw,
                pitch: player.pitch,
            })?;
            self.send(&ClientboundPacket::SetEquipment {
                entity_id: player.entity_id,
                slots: vec![
                    (0, player.held),
                    (1, player.offhand),
                    (2, player.armor[0]),
                    (3, player.armor[1]),
                    (4, player.armor[2]),
                    (5, player.armor[3]),
                ],
            })?;
        }
        Ok(())
    }

    /// Cambia de dimensión y aparece en `(x, y, z)`. Los de la dimensión de antes ven
    /// desaparecer al jugador.
    fn travel(&mut self, to: Dimension, prepare: impl FnOnce(&mut Self) -> Result<(f64, f64, f64, f32), SessionError>) -> Result<(), SessionError> {
        if self.dimensions.is_none() {
            return Ok(());
        }
        self.broadcast_except(&ClientboundPacket::RemoveEntities {
            ids: vec![self.entity_id],
        })?;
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
        if !self.joined || self.dead || self.dimensions.is_none() || self.awaiting_teleport.is_some() {
            return Ok(());
        }
        let Some((x, y, z)) = self.feet() else {
            return Ok(());
        };
        let feet = BlockCoord::new(x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let (at_feet, at_head) = (self.block_state(feet), self.block_state(feet.offset((0, 1, 0))));
        let in_end_portal = at_feet == end_portal::END_PORTAL;
        let in_nether_portal = nether_portal::is_portal(at_feet) || nether_portal::is_portal(at_head);
        if !in_end_portal && !in_nether_portal {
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
        let entered = *self.portal_entered.get_or_insert_with(Instant::now);
        let needed = if self.creative { PORTAL_TIME_CREATIVE } else { PORTAL_TIME_SURVIVAL };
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
            if !has_fountain {
                let center = BlockCoord::new(0, session.spawn_surface()? as i32, 0);
                session.place_quietly(&end_portal::exit_fountain(center, false))?;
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
        let y = self.spawn_surface()?;
        Ok(((0.5, y, 0.5), point.is_some()))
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
            let y = self.spawn_surface()?;
            return self.teleport(0.5, y, 0.5);
        }
        self.broadcast_except(&ClientboundPacket::RemoveEntities {
            ids: vec![self.entity_id],
        })?;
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
}
