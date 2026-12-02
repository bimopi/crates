use mc_commands::ports::CommandSource as McCommandSource;

use crate::application::commands::{self as vanilla_commands, CommandHost, SourceInfo, SourceKind};
use crate::application::hub::{uuid_value, PlayerInfo, PlayerOrder, ServerConfig, ServerHub};
use crate::application::multiplayer;
use crate::domain::server_packets::{info_actions, PlayerInfoUpdate, ServerPacket, ServerboundServerPacket};
// El servidor multijugador visto desde una sesión (fases 7 y 9): comandos, órdenes
// de otras sesiones, chat, lista de jugadores, permisos, anti-trampas y canales de
// plugin. Otro `impl Session` del mismo módulo; el estado propio va en `self.server`.

use mc_commands::domain::text::Text as McText;

/// Canal de la marca del servidor y del cliente.
const BRAND_CHANNEL: &str = "minecraft:brand";
/// El cliente anuncia los canales que escucha. La carga son nombres separados por NUL.
const REGISTER_CHANNEL: &str = "minecraft:register";
const UNREGISTER_CHANNEL: &str = "minecraft:unregister";
/// Ids de `EntityEvent` del nivel de permiso: 24 + nivel (0–4).
const ENTITY_EVENT_PERMISSION_BASE: u8 = 24;
/// `EntityEvent` de la información de depuración reducida (22 sí, 23 no).
const ENTITY_EVENT_REDUCED_DEBUG: u8 = 22;
const ENTITY_EVENT_FULL_DEBUG: u8 = 23;
/// `GameEvent` del cambio de modo de juego y de la reaparición inmediata.
const GAME_EVENT_CHANGE_GAME_MODE: u8 = 3;
const GAME_EVENT_IMMEDIATE_RESPAWN: u8 = 11;

/// Hub de reserva para sesiones creadas sin `with_hub` (pruebas y código antiguo).
fn fallback_hub() -> &'static ServerHub {
    static HUB: std::sync::OnceLock<ServerHub> = std::sync::OnceLock::new();
    HUB.get_or_init(|| ServerHub::new(ServerConfig::default()))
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
    /// Comparte con esta sesión el estado del servidor multijugador.
    pub fn with_hub(mut self, hub: &'a ServerHub) -> Self {
        self.hub = Some(hub);
        self
    }

    fn server_hub(&self) -> &'a ServerHub {
        match self.hub {
            Some(hub) => hub,
            None => fallback_hub(),
        }
    }

    fn send_server(&mut self, packet: ServerPacket) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::Server(packet))
    }

    fn system_text(&mut self, message: McText) -> Result<(), SessionError> {
        self.send_server(ServerPacket::SystemMessage { message, overlay: false })
    }

    fn broadcast_text(&mut self, message: McText) -> Result<(), SessionError> {
        self.broadcast_packet_everywhere(&ClientboundPacket::Server(ServerPacket::SystemMessage {
            message,
            overlay: false,
        }))
    }

    // ------------------------------------------------------------ entrada y salida

    /// Comprueba bloqueos, lista blanca y plazas antes de aceptar el login.
    fn check_login_allowed(&mut self, uuid: Uuid, name: &str) -> Result<bool, SessionError> {
        let online = self.entities.count();
        let address = self.transport.peer_address();
        match self.server_hub().check_login(uuid, name, address.as_deref(), online) {
            Ok(()) => Ok(true),
            Err(reason) => {
                println!("[jugador] {name} rechazado: {}", reason.plain());
                self.send_server(ServerPacket::LoginDisconnect { reason: *reason })?;
                Ok(false)
            }
        }
    }

    /// La marca del servidor, al empezar la configuración.
    fn send_brand(&mut self) -> Result<(), SessionError> {
        let mut data = Vec::new();
        // Sin hub, la marca sigue siendo vanilla (pruebas). Con hub, sale de server.properties.
        let brand = self.server_hub().config.brand.clone();
        crate::application::codec::writer::write_string(&mut data, &brand);
        self.send_server(ServerPacket::ConfigCustomPayload {
            channel: BRAND_CHANNEL.to_owned(),
            data,
        })
    }

    fn info_update(&self) -> PlayerInfoUpdate {
        PlayerInfoUpdate {
            uuid: self.uuid,
            name: self.player_name.clone(),
            game_mode: i32::from(self.server.game_mode),
            listed: true,
            latency: self.server.latency,
            display_name: None,
        }
    }

    fn remote_player_info(&self, player: &PlayerSnapshot) -> PlayerInfoUpdate {
        let info = self.server_hub().player(player.entity_id);
        PlayerInfoUpdate {
            uuid: player.uuid,
            name: player.name.clone(),
            game_mode: info.as_ref().map_or(0, |info| i32::from(info.game_mode)),
            listed: true,
            latency: info.as_ref().map_or(0, |info| info.latency),
            display_name: None,
        }
    }

    /// Modo de juego de entrada: el guardado o el modo por defecto del servidor.
    fn restore_game_mode(&mut self, stored: Option<i32>) {
        let mode = match stored {
            Some(mode) => mode.clamp(0, 3) as u8,
            None => self.server_hub().default_game_mode(),
        };
        self.server.game_mode = mode;
        self.creative = mode == 1;
    }

    /// Lo que el servidor multijugador manda al entrar: modo, permisos y comandos, datos
    /// del servidor, la lista con modo y latencia de todos, marcadores y barras.
    fn send_multiplayer_join(&mut self, others: &[PlayerSnapshot]) -> Result<(), SessionError> {
        let hub = self.server_hub();
        let subscription = self.subscription.unwrap_or(u64::MAX);
        let address = self.transport.peer_address();
        self.server.orders = Some(hub.join(PlayerInfo {
            entity_id: self.entity_id,
            uuid: self.uuid,
            name: self.player_name.clone(),
            game_mode: self.server.game_mode,
            latency: self.server.latency,
            address,
            subscription,
            xp_level: self.phase6.extras.experience.level,
            xp_points: experience_points(&self.phase6.extras.experience),
        }));
        self.refresh_source();
        self.send(&ClientboundPacket::GameEvent {
            event: GAME_EVENT_CHANGE_GAME_MODE,
            param: f32::from(self.server.game_mode),
        })?;
        let (reduced_debug, immediate_respawn) = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            (
                world.game_rules().bool("reduced_debug_info"),
                world.game_rules().bool("immediate_respawn"),
            )
        };
        self.send_server(ServerPacket::EntityEvent {
            entity_id: self.entity_id,
            event: if reduced_debug {
                ENTITY_EVENT_REDUCED_DEBUG
            } else {
                ENTITY_EVENT_FULL_DEBUG
            },
        })?;
        if immediate_respawn {
            self.send(&ClientboundPacket::GameEvent {
                event: GAME_EVENT_IMMEDIATE_RESPAWN,
                param: 1.0,
            })?;
        }
        self.send_permissions()?;
        let motd = McText::literal(hub.config.motd.clone());
        self.send_server(ServerPacket::ServerData { motd })?;
        // La lista: uno mismo y los que ya estaban, con su modo y su latencia reales.
        let actions = info_actions::ADD_PLAYER
            | info_actions::UPDATE_GAME_MODE
            | info_actions::UPDATE_LISTED
            | info_actions::UPDATE_LATENCY;
        let mut entries = vec![self.info_update()];
        entries.extend(others.iter().map(|player| self.remote_player_info(player)));
        self.send_server(ServerPacket::PlayerInfoUpdate { actions, entries })?;
        let changes = hub.scoreboard().snapshot();
        for change in changes {
            self.send_server(vanilla_commands::scoreboard_packet(change))?;
        }
        let bars: Vec<_> = hub
            .bossbars()
            .visible_to(uuid_value(self.uuid))
            .into_iter()
            .cloned()
            .collect();
        for bar in bars {
            self.send_server(ServerPacket::BossEvent {
                uuid: Uuid::from_u128(bar.uuid),
                operation: vanilla_commands::bossbar_add(&bar),
            })?;
        }
        Ok(())
    }

    /// Lo que los demás reciben de quien entra: su entrada en la lista.
    fn announce_join_info(&mut self) -> Result<(), SessionError> {
        let actions = info_actions::ADD_PLAYER
            | info_actions::UPDATE_GAME_MODE
            | info_actions::UPDATE_LISTED
            | info_actions::UPDATE_LATENCY;
        let packet = ClientboundPacket::Server(ServerPacket::PlayerInfoUpdate {
            actions,
            entries: vec![self.info_update()],
        });
        self.broadcast_packet_everywhere_except(&packet)
    }

    fn leave_multiplayer(&mut self) {
        if self.server.orders.take().is_some() {
            self.server_hub().leave(self.entity_id);
        }
    }

    /// Estado para la lista de servidores: hasta 12 jugadores de muestra (como
    /// `MinecraftServer.buildPlayerStatus`), salvo con `hide-online-players`.
    fn fill_status(&self, status: &mut crate::domain::ServerStatus) {
        let hub = self.server_hub();
        if let Some(players) = status.players.as_mut() {
            players.max = hub.config.max_players;
            if !hub.config.hide_online_players {
                players.sample = self
                    .entities
                    .snapshot()
                    .into_iter()
                    .take(12)
                    .map(|player| (player.name, player.uuid))
                    .collect();
            }
        }
    }

    // ------------------------------------------------------------ permisos y comandos

    fn permission(&self) -> u8 {
        self.server_hub().permission_level(self.uuid)
    }

    /// El nivel de permiso al cliente (`EntityEvent` 24–28) y el árbol de comandos que
    /// puede usar (`Commands.sendCommands`).
    fn send_permissions(&mut self) -> Result<(), SessionError> {
        let level = self.permission();
        self.server.sent_level = Some(level);
        self.server.source.level = level;
        self.send_server(ServerPacket::EntityEvent {
            entity_id: self.entity_id,
            event: ENTITY_EVENT_PERMISSION_BASE + level.min(4),
        })?;
        let body = vanilla_commands::dispatcher().wire_body(level);
        self.send_server(ServerPacket::Commands { body })
    }

    /// Pone al día la fuente de comandos con la posición y el nivel actuales.
    fn refresh_source(&mut self) {
        let (x, y, z) = self.feet().unwrap_or((self.sent_x, self.sent_y, self.sent_z));
        let (yaw, pitch) = self.look_angles();
        let level = self.permission();
        let mut display = McText::literal(self.player_name.clone());
        display.style.insertion = Some(self.player_name.clone());
        self.server.source = SourceInfo {
            kind: SourceKind::Player,
            name: self.player_name.clone(),
            display,
            entity_id: Some(self.entity_id),
            uuid: Some(self.uuid),
            pose: mc_commands::domain::coordinates::SourcePose { x, y, z, yaw, pitch },
            level,
        };
    }

    fn run_command(&mut self, line: &str) -> Result<(), SessionError> {
        if self.command_cancelled(line) {
            return Ok(());
        }
        if !self.server.chat.note(Instant::now()) && self.permission() == 0 {
            return self.kick(McText::key("disconnect.spam"));
        }
        self.refresh_source();
        vanilla_commands::perform(self, line);
        self.check_kicked()
    }

    fn handle_server_packet(&mut self, packet: ServerboundServerPacket) -> Result<bool, SessionError> {
        match packet {
            ServerboundServerPacket::CommandSuggestion { id, command } => {
                self.refresh_source();
                let (offset, line) = match command.strip_prefix('/') {
                    Some(rest) => (1, rest.to_owned()),
                    None => (0, command.clone()),
                };
                let suggestions = vanilla_commands::dispatcher().suggest(self, &line);
                self.send_server(ServerPacket::CommandSuggestions {
                    id,
                    start: (suggestions.start + offset) as i32,
                    length: suggestions.length as i32,
                    matches: suggestions.matches,
                })?;
            }
            ServerboundServerPacket::ChunkBatchReceived { chunks_per_tick } => {
                self.server.pacer.acknowledged(chunks_per_tick, Instant::now());
            }
            ServerboundServerPacket::CustomPayload { channel, data } => {
                if channel == BRAND_CHANNEL {
                    let mut reader = super::codec::reader::Reader::new(&data);
                    if let Ok(brand) = reader.read_string(32_767) {
                        println!("[jugador] {} usa el cliente {brand}", self.player_name);
                        self.server.brand = Some(brand);
                    }
                } else if channel == REGISTER_CHANNEL {
                    for name in multiplayer::plugin_channel_list(&data) {
                        self.server.channels.insert(name);
                    }
                } else if channel == UNREGISTER_CHANNEL {
                    for name in multiplayer::plugin_channel_list(&data) {
                        self.server.channels.remove(&name);
                    }
                } else if self.server.channels.contains(&channel) {
                    self.plugin_message_event(&channel, &data);
                }
            }
            ServerboundServerPacket::ChangeGameMode { mode } => {
                // F3+F4: solo para maestros de juego, como `handleChangeGameMode`.
                if self.permission() >= vanilla_commands::LEVEL_GAMEMASTERS {
                    let mode = mode.clamp(0, 3) as u8;
                    if mode != self.server.game_mode {
                        self.set_game_mode(mode)?;
                        let text = McText::translatable(
                            "commands.gamemode.success.self",
                            vec![vanilla_commands::mode_text(mode)],
                        );
                        self.system_text(text)?;
                    }
                }
            }
            ServerboundServerPacket::ChatAck { .. } | ServerboundServerPacket::ClientTickEnd => {}
        }
        Ok(true)
    }

    // ------------------------------------------------------------ chat

    /// Chat de un jugador: separado de los mensajes de sistema (`DisguisedChat` con el
    /// tipo `minecraft:chat`, lo que vanilla manda sin firma en modo offline).
    fn handle_chat(&mut self, message: &str) -> Result<(), SessionError> {
        if multiplayer::has_illegal_chat_characters(message) {
            return self.kick(McText::key("multiplayer.disconnect.illegal_characters"));
        }
        if self.chat_cancelled(message) {
            return Ok(());
        }
        if !self.server.chat.note(Instant::now()) && self.permission() == 0 {
            return self.kick(McText::key("disconnect.spam"));
        }
        println!("[chat] <{}> {}", self.player_name, message);
        let mut sender = McText::literal(self.player_name.clone());
        sender.style.insertion = Some(self.player_name.clone());
        let chat_type = self.registry_index("minecraft:chat_type", "minecraft:chat").unwrap_or(0);
        self.broadcast_packet_everywhere(&ClientboundPacket::Server(ServerPacket::DisguisedChat {
            message: McText::literal(message),
            chat_type,
            sender,
            target: None,
        }))
    }

    // ------------------------------------------------------------ órdenes

    /// Aplica las órdenes que otras sesiones o la consola dejaron en el buzón.
    fn poll_orders(&mut self) -> Result<(), SessionError> {
        let mut pending = Vec::new();
        if let Some(orders) = &self.server.orders {
            while let Ok(order) = orders.try_recv() {
                pending.push(order);
            }
        }
        for order in pending {
            self.apply_order_now(order)?;
        }
        // El servidor se cierra: quien está jugando sale con su mensaje y quien aún no
        // entró se corta (en el login o la configuración no hay paquete de juego).
        if self.server_hub().stop_requested() && self.server.kicked.is_none() {
            if self.state != ProtocolState::Play {
                return Err(SessionError::Io(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "el servidor se cierra",
                )));
            }
            self.apply_order_now(PlayerOrder::Kick(McText::key("multiplayer.disconnect.server_shutdown")))?;
        }
        // Si el nivel de permiso cambió por otra vía (ops.json recargado), se reenvía.
        if self.joined && self.server.sent_level.is_some_and(|level| level != self.permission()) {
            self.send_permissions()?;
        }
        self.check_kicked()
    }

    fn check_kicked(&self) -> Result<(), SessionError> {
        match &self.server.kicked {
            Some(reason) => Err(SessionError::Io(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                format!("expulsado: {}", reason.plain()),
            ))),
            None => Ok(()),
        }
    }

    fn kick(&mut self, reason: McText) -> Result<(), SessionError> {
        println!("[jugador] {} expulsado: {}", self.player_name, reason.plain());
        self.send_server(ServerPacket::Disconnect { reason: reason.clone() })?;
        self.server.kicked = Some(reason);
        self.check_kicked()
    }
}
include!("multiplayer/apply_order_now_to_experience_points.rs");
