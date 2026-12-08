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
    /// Posición de aparición: la guardada del jugador, o la superficie del origen ya
    /// generada con el terreno real.
    fn spawn_position(
        &mut self,
        player: Option<&StoredPlayer>,
    ) -> Result<(f64, f64, f64, f32, f32), SessionError> {
        match player {
            Some(player) => {
                let position = player.position;
                Ok((position.x, position.y, position.z, position.yaw, position.pitch))
            }
            None => {
                let (x, y, z) = self.player_spawn()?;
                Ok((x, y, z, 0.0, 0.0))
            }
        }
    }

    /// Si la posición guardada quedó dentro del terreno (por ejemplo, tras un cambio de
    /// semilla o de altura), la sube a la superficie de su columna.
    fn unburied(&self, x: f64, y: f64, z: f64) -> f64 {
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        if world.blocks_body(x, y, z) {
            let column_x = x.floor() as i32;
            let column_z = z.floor() as i32;
            crate::domain::spawn::column_spawn(&|position| world.block_state(position), column_x, column_z)
                .map(|feet| f64::from(feet.y))
                .unwrap_or_else(|| f64::from(world.column_at(column_x, column_z).sky_top + 1))
        } else {
            y
        }
    }

    /// Estado actual del jugador para guardarlo: posición, modo, vida y hambre
    /// e inventario (solo las casillas del menú con objeto).
    /// Guarda al jugador cada `PLAYER_SAVE_INTERVAL` para que un cierre no pierda
    /// lo último. El archivo se escribe de forma atómica.
    fn autosave_player(&mut self) {
        if self.last_player_save.elapsed() < PLAYER_SAVE_INTERVAL {
            return;
        }
        self.last_player_save = Instant::now();
        let current = self.stored_player();
        // Un jugador quieto no reescribe ni sincroniza `players.txt` cada 2 s.
        if self.last_saved_player.as_ref() == Some(&current) {
            return;
        }
        self.player_store.save(&self.player_name, current.clone());
        self.last_saved_player = Some(current);
    }

    fn stored_player(&self) -> StoredPlayer {
        let position = self
            .entities
            .get(self.entity_id)
            .map(|player| StoredPosition {
                x: player.x,
                y: player.y,
                z: player.z,
                yaw: player.yaw,
                pitch: player.pitch,
            })
            .unwrap_or(StoredPosition {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                yaw: 0.0,
                pitch: 0.0,
            });
        // La rejilla de fabricación y su resultado no se guardan: al salir vuelven al
        // inventario (`leave`), como cuando vanilla cierra el menú.
        let slots: Vec<(usize, ItemStack)> = self
            .inventory
            .menu_slots()
            .into_iter()
            .enumerate()
            .filter(|(slot, stack)| *slot >= 5 && !stack.is_empty())
            .collect();
        let items = slots
            .iter()
            .map(|(slot, stack)| (*slot, stack.item_id, stack.count))
            .collect();
        let item_components = slots
            .iter()
            .filter(|(_, stack)| !stack.components.is_empty())
            .map(|(slot, stack)| {
                (
                    *slot,
                    crate::domain::components::text_format::encode(&stack.patch()),
                )
            })
            .collect();
        StoredPlayer {
            position,
            mode: i32::from(self.server.game_mode),
            health: self.vitals.health,
            food: self.vitals.food,
            saturation: self.vitals.saturation,
            exhaustion: self.vitals.exhaustion,
            items,
            dimension: self.dimension,
            respawn: self.respawn_point,
            item_components,
            seen_credits: self.seen_credits,
        }
    }

    fn leave(&mut self) {
        self.leave_multiplayer();
        if let Some(id) = self.subscription.take() {
            self.broadcaster.unregister(id);
        }
        self.chat_rx = None;
        if self.joined {
            self.quit_event();
            self.joined = false;
            self.leave_phase6();
            self.player_store
                .save(&self.player_name, self.stored_player());
            self.entities.remove(self.entity_id);
            if let Some(dimensions) = self.dimensions {
                dimensions.forget_player(self.entity_id);
            }
            if let Ok(payload) = packet::encode_clientbound(
                &ClientboundPacket::PlayerInfoRemove {
                    uuids: vec![self.uuid],
                },
                self.encoder,
            ) {
                // La lista de jugadores es de todas las dimensiones.
                self.broadcast_everywhere(frame::encode(&payload));
            }
            // Solo quien llegó a entrar sale: una conexión cortada en el login o la
            // configuración no anuncia una salida que nadie vio empezar.
            let text = McText::translatable(
                "multiplayer.player.left",
                vec![McText::literal(self.player_name.clone())],
            )
            .color("yellow");
            let _ = self.broadcast_text(text);
        }
    }

    fn send_join_world(&mut self) -> Result<(), SessionError> {
        println!("[jugador] {} entra al mundo", self.player_name);
        // Se entra en la dimensión donde se guardó al jugador.
        let stored = self.player_store.load(&self.player_name);
        if let Some(player) = &stored {
            self.respawn_point = player.respawn;
            self.seen_credits = player.seen_credits;
            self.switch_world(player.dimension);
        }
        let (id, receiver) = self.broadcaster.register();
        self.subscription = Some(id);
        self.chat_rx = Some(receiver);
        self.entity_id = self.entities.allocate_entity_id();
        self.joined = true;
        if let Some(dimensions) = self.dimensions {
            dimensions.set_player(self.entity_id, self.dimension);
        }
        let dimension_type_id =
            self.registry_index(DIMENSION_TYPE_REGISTRY, self.dimension.dimension_type())?;
        self.view_distance = self.wanted_view_distance();
        self.send(&ClientboundPacket::PlayLogin {
            entity_id: self.entity_id,
            dimension_type_id,
            view_radius: self.view_distance,
            dimension: self.dimension,
        })?;
        self.send(&ClientboundPacket::GameEvent {
            event: GAME_EVENT_LOAD_CHUNKS,
            param: 0.0,
        })?;
        // Restaura el estado guardado antes de anunciar habilidades, inventario y
        // salud. Sin jugador guardado se quedan los valores por defecto.
        self.restore_game_mode(stored.as_ref().map(|player| player.mode));
        if let Some(player) = &stored {
            self.vitals = Vitals {
                health: player.health,
                food: player.food,
                saturation: player.saturation,
                exhaustion: player.exhaustion,
                timer: 0,
            };
            for (slot, item_id, count) in &player.items {
                let components = player
                    .item_components
                    .iter()
                    .find(|(at, _)| at == slot)
                    .map(|(_, text)| {
                        crate::domain::components::ComponentsRef::intern(
                            crate::domain::components::text_format::decode(text),
                        )
                    })
                    .unwrap_or_default();
                self.inventory.set_slot(
                    *slot,
                    ItemStack {
                        count: *count,
                        item_id: *item_id,
                        components,
                    },
                );
            }
        }
        self.send_abilities()?;
        self.send_inventory()?;
        self.send_health()?;
        self.join_phase6()?;
        let time = self.overworld_time();
        self.send(&ClientboundPacket::SetTime { total_ticks: time })?;
        let weather = if self.dimension.has_weather() {
            self.world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .weather()
        } else {
            0
        };
        for packet in world_tick::weather_packets(weather) {
            self.send(&packet)?;
        }
        let (spawn_x, spawn_y, spawn_z, spawn_yaw, spawn_pitch) =
            self.spawn_position(stored.as_ref())?;
        self.view_distance = self.wanted_view_distance();
        self.send(&ClientboundPacket::SetChunkCacheRadius {
            radius: self.view_distance,
        })?;
        // Como `PlayerList.sendLevelInfo` y `placeNewPlayer`: el borde y la distancia
        // de simulación, aparte de la de vista.
        let border = self.rules.border;
        self.send(&ClientboundPacket::InitializeBorder {
            center_x: border.center_x,
            center_z: border.center_z,
            size: border.size,
            absolute_max_size: border.absolute_max_size,
            warning_blocks: border.warning_blocks,
            warning_time: border.warning_time,
        })?;
        self.send(&ClientboundPacket::SetSimulationDistance {
            distance: self.rules.simulation_distance,
        })?;
        self.ensure_chunks(spawn_x, spawn_z)?;
        let spawn_y = self.unburied(spawn_x, spawn_y, spawn_z);
        self.send_existing_drops()?;
        self.send_existing_mobs()?;
        self.send_position(spawn_x, spawn_y, spawn_z, spawn_yaw, spawn_pitch)?;
        let others = self.entities.snapshot();
        self.entities.register(PlayerSnapshot {
            entity_id: self.entity_id,
            uuid: self.uuid,
            name: self.player_name.clone(),
            x: spawn_x,
            y: spawn_y,
            z: spawn_z,
            yaw: spawn_yaw,
            pitch: spawn_pitch,
            on_ground: true,
            tracking_epoch: None,
            held: self.inventory.held(),
            offhand: self.inventory.offhand(),
            armor: [
                self.inventory.armor(0),
                self.inventory.armor(1),
                self.inventory.armor(2),
                self.inventory.armor(3),
            ],
        });
        // Publica el perfil antes de habilitar el seguimiento de la entidad.
        self.send_multiplayer_join(&others)?;
        self.announce_join_info()?;
        self.entities.set_tracking_epoch(self.entity_id, Some(self.tracking_epoch));
        self.sent_x = spawn_x;
        self.sent_y = spawn_y;
        self.sent_z = spawn_z;
        self.sent_yaw = spawn_yaw;
        self.sent_pitch = spawn_pitch;
        self.sent_on_ground = true;
        self.next_player_tracking = Some(Instant::now());
        self.join_event();
        let text = McText::translatable(
            "multiplayer.player.joined",
            vec![McText::literal(self.player_name.clone())],
        )
        .color("yellow");
        self.broadcast_text(text)?;
        Ok(())
    }
}
