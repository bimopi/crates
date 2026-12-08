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

    fn handle(&mut self, packet: ServerboundPacket) -> Result<bool, SessionError> {
        match packet {
            ServerboundPacket::Intention {
                intent: ClientIntent::Status,
                ..
            } => {
                self.state = ProtocolState::Status;
                Ok(true)
            }
            ServerboundPacket::Intention {
                protocol_version,
                intent: ClientIntent::Login,
                ..
            } => {
                match route_for_server(protocol_version, self.game_version) {
                    Ok(JavaClientRoute::Native) => {}
                    Err(unsupported) => {
                        self.send(&ClientboundPacket::LoginDisconnect {
                            reason: unsupported.disconnect_reason(self.game_version),
                        })?;
                        return Ok(false);
                    }
                }
                self.state = ProtocolState::Login;
                self.login_stage = LoginStage::Hello;
                Ok(true)
            }
            ServerboundPacket::Intention {
                intent: ClientIntent::Transfer,
                ..
            } => {
                let reason = "Las transferencias no están soportadas".to_owned();
                self.send(&ClientboundPacket::LoginDisconnect { reason })?;
                Ok(false)
            }
            ServerboundPacket::StatusRequest => {
                if self.status_requested {
                    return Ok(false);
                }
                self.status_requested = true;
                let mut status = self.status_source.current_status();
                // La lista de servidores muestra cuántos hay de verdad, no un número fijo.
                if let Some(players) = status.players.as_mut() {
                    players.online = i32::try_from(self.entities.count()).unwrap_or(i32::MAX);
                }
                self.fill_status(&mut status);
                self.send(&ClientboundPacket::StatusResponse(status))?;
                Ok(true)
            }
            ServerboundPacket::PingRequest { time } => {
                self.send(&ClientboundPacket::PongResponse { time })?;
                Ok(false)
            }
            ServerboundPacket::LoginHello { name, .. } => {
                if self.login_stage != LoginStage::Hello {
                    return Ok(false);
                }
                if !is_valid_player_name(&name) {
                    let reason = "Nombre de jugador no válido".to_owned();
                    self.send(&ClientboundPacket::LoginDisconnect { reason })?;
                    return Ok(false);
                }
                let profile = self.profiles.offline_profile(&name);
                // Bloqueos, lista blanca y `max-players`, como `PlayerList.canPlayerLogin`.
                if !self.check_login_allowed(profile.id, &name)? {
                    return Ok(false);
                }
                let session_id = self.profiles.new_session_id();
                self.uuid = profile.id;
                self.player_name = name;
                // Como vanilla: primero se avisa del umbral sin comprimir y a partir de ahí todo va comprimido.
                self.send(&ClientboundPacket::LoginCompression {
                    threshold: frame::COMPRESSION_THRESHOLD as i32,
                })?;
                self.compression = true;
                self.send(&ClientboundPacket::LoginFinished {
                    profile,
                    session_id,
                })?;
                self.login_stage = LoginStage::AwaitingAcknowledgement;
                Ok(true)
            }
            ServerboundPacket::LoginAcknowledged => {
                if self.login_stage != LoginStage::AwaitingAcknowledgement {
                    return Ok(false);
                }
                self.state = ProtocolState::Configuration;
                self.configuration_stage = ConfigurationStage::AwaitingKnownPacks;
                self.send_brand()?;
                self.send(&ClientboundPacket::EnabledFeatures {
                    features: vec![VANILLA_FEATURE.to_owned()],
                })?;
                self.send(&ClientboundPacket::SelectKnownPacks {
                    packs: vec![KnownPack::vanilla_core_for(self.game_version.name)],
                })?;
                Ok(true)
            }
            ServerboundPacket::ConfigSelectKnownPacks { packs } => {
                if self.configuration_stage != ConfigurationStage::AwaitingKnownPacks {
                    return Ok(false);
                }
                if packs != vec![KnownPack::vanilla_core_for(self.game_version.name)] {
                    let reason = format!(
                        "Tu cliente necesita el paquete vanilla {}",
                        self.game_version.name
                    );
                    self.send(&ClientboundPacket::ConfigurationDisconnect { reason })?;
                    return Ok(false);
                }
                let catalog = self.catalog;
                for registry in &catalog.registries {
                    self.send(&ClientboundPacket::RegistryData {
                        registry: registry.key.clone(),
                        entry_ids: registry.entry_ids.clone(),
                    })?;
                }
                self.send(&ClientboundPacket::UpdateTags {
                    registries: catalog.tags.clone(),
                })?;
                self.send(&ClientboundPacket::FinishConfiguration)?;
                self.configuration_stage = ConfigurationStage::AwaitingFinish;
                Ok(true)
            }
            ServerboundPacket::ConfigFinish => {
                if self.configuration_stage != ConfigurationStage::AwaitingFinish {
                    return Ok(false);
                }
                self.state = ProtocolState::Play;
                self.last_keep_alive = Instant::now();
                self.send_join_world()?;
                Ok(true)
            }
            ServerboundPacket::PlayerAction {
                action,
                position,
                sequence,
            } => {
                self.handle_dig(action, position)?;
                self.send(&ClientboundPacket::BlockChangedAck { sequence })?;
                Ok(true)
            }
            ServerboundPacket::UseItemOn {
                position,
                direction,
                hit_y,
                sequence,
            } => {
                self.handle_place(position, direction, hit_y)?;
                self.send(&ClientboundPacket::BlockChangedAck { sequence })?;
                Ok(true)
            }
            ServerboundPacket::ClientInformation { view_distance } => {
                self.client_view_distance = Some(view_distance);
                self.apply_view_distance()?;
                Ok(true)
            }
            ServerboundPacket::AcceptTeleportation { id } => {
                match self.awaiting_teleport {
                    Some(pending) if pending.id == id => {
                        println!("[teletransporte] {} confirmó id {id}", self.player_name);
                        self.awaiting_teleport = None;
                    }
                    Some(pending) => println!(
                        "[teletransporte] {} confirmó id {id}, se esperaba {}",
                        self.player_name, pending.id
                    ),
                    None => {}
                }
                Ok(true)
            }
            ServerboundPacket::UseItem {
                hand,
                yaw,
                pitch,
                sequence,
            } => {
                self.use_item(hand, yaw, pitch)?;
                // El cliente predijo el uso (un cubo recoge o vierte en su copia del
                // mundo) y espera esta confirmación para cambiar su predicción por lo
                // que diga el servidor. Sin ella se quedaba con bloques fantasma: lava
                // u obsidiana donde no estaban, que luego "saltaban" de sitio.
                self.send(&ClientboundPacket::BlockChangedAck { sequence })?;
                Ok(true)
            }
            ServerboundPacket::Combat(action) => {
                self.handle_combat(action)?;
                Ok(true)
            }
            ServerboundPacket::ClientCommand { action } => {
                if action == 0 && self.dead {
                    self.respawn_after_death()?;
                } else if action == 0 && self.watching_credits {
                    self.watching_credits = false;
                    self.exit_end_to_overworld()?;
                } else if action == 1 {
                    self.send_stats()?;
                }
                Ok(true)
            }
            ServerboundPacket::SetCarriedItem { slot } => {
                if let Ok(index) = usize::try_from(slot) {
                    if self.inventory.set_selected(index) {
                        self.using_item = None;
                        self.stop_using()?;
                        self.breaking = None;
                        self.combat.attack_reset = Instant::now();
                        self.sync_equipment()?;
                    }
                }
                Ok(true)
            }
            ServerboundPacket::SetCreativeSlot { slot, item } => {
                if self.creative {
                    self.handle_creative_slot(slot, item)?;
                }
                Ok(true)
            }
            ServerboundPacket::ContainerClick {
                container_id,
                state_id,
                slot,
                button,
                click_type,
            } => {
                self.click_container(container_id, state_id, slot, button, click_type)?;
                Ok(true)
            }
            ServerboundPacket::ContainerButtonClick {
                container_id,
                button_id,
            } => {
                self.click_container_button(container_id, button_id)?;
                Ok(true)
            }
            ServerboundPacket::ContainerClose { container_id } => {
                self.close_container(container_id)?;
                Ok(true)
            }
            ServerboundPacket::Progression(packet) => {
                self.handle_progression(packet)?;
                Ok(true)
            }
            ServerboundPacket::KeepAlive { id } => {
                if id == self.keep_alive_id && self.keep_alive_pending.is_some() {
                    self.keep_alive_pending = None;
                    self.note_keep_alive_reply(self.last_keep_alive.elapsed())?;
                }
                Ok(true)
            }
            ServerboundPacket::Chat { message } => {
                self.handle_chat(&message)?;
                Ok(true)
            }
            ServerboundPacket::Server(packet) => self.handle_server_packet(packet),
            ServerboundPacket::ChatCommand { command } => {
                println!("[comando] {}: /{}", self.player_name, command);
                self.run_command(&command)?;
                Ok(true)
            }
            ServerboundPacket::PlayerAbilities { flying } => {
                // `ServerGamePacketListenerImpl.handlePlayerAbilities`: solo puede volar
                // quien tiene `mayfly` (creativo o espectador); el espectador siempre vuela.
                let spectator = self.server.game_mode == 3;
                let may_fly = self.creative || spectator;
                self.flying = if spectator { true } else { flying && may_fly };
                if self.flying {
                    self.fall_distance = 0.0;
                    self.set_fall_flying(false)?;
                }
                self.send_abilities()?;
                Ok(true)
            }
            ServerboundPacket::MovePlayer {
                position,
                rotation,
                on_ground,
            } => {
                if self.dead {
                    return Ok(true);
                }
                if self.awaiting_teleport.is_some() {
                    // Como vanilla: hasta que el cliente confirme la corrección, solo cuenta la rotación.
                    self.remember_motion(None, rotation, on_ground);
                    return Ok(true);
                }
                let previous = self.feet();
                if let Some((x, y, z)) = position {
                    if let Some(previous) = previous {
                        if !self.accept_position(previous, (x, y, z))
                            || !self.passes_speed_check(previous, (x, y, z))
                        {
                            self.remember_motion(None, rotation, on_ground);
                            let (yaw, pitch) = self.look_angles();
                            self.correct_position(previous.0, previous.1, previous.2, yaw, pitch)?;
                            return Ok(true);
                        }
                    }
                    self.remember_motion(position, rotation, on_ground);
                    self.ensure_chunks(x, z)?;
                    if let Some(previous) = previous {
                        self.exhaust_from_move(previous, (x, y, z))?;
                        self.note_fall(previous, (x, y, z))?;
                        self.step_fall_flying_move(previous, (x, y, z), on_ground)?;
                    }
                    if !self.dead {
                        self.collect_drops(x, y, z)?;
                    }
                }
                if position.is_none() {
                    self.remember_motion(None, rotation, on_ground);
                }
                Ok(true)
            }
        }
    }
}
include!("combat.rs");
include!("net.rs");
include!("travel.rs");
include!("decoration.rs");
include!("world_reactions.rs");
include!("containers.rs");
include!("progression.rs");
