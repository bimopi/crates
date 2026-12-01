// El servidor multijugador visto desde una sesión (fases 7 y 9): comandos, órdenes
// de otras sesiones, chat, lista de jugadores, permisos, anti-trampas y canales de
// plugin. Otro `impl Session` del mismo módulo; el estado propio va en `self.server`.

use mc_commands::domain::text::Text as McText;
use mc_commands::ports::CommandSource as McCommandSource;

use crate::application::commands::{self as vanilla_commands, CommandHost, SourceInfo, SourceKind};
use crate::application::hub::{uuid_value, PlayerInfo, PlayerOrder, ServerConfig, ServerHub};
use crate::application::multiplayer;
use crate::domain::server_packets::{info_actions, PlayerInfoUpdate, ServerPacket, ServerboundServerPacket};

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

    fn apply_order_now(&mut self, order: PlayerOrder) -> Result<(), SessionError> {
        match order {
            PlayerOrder::Kick(reason) => {
                // Se manda y se marca; el bucle cierra la conexión en la siguiente vuelta.
                println!("[jugador] {} expulsado: {}", self.player_name, reason.plain());
                self.send_server(ServerPacket::Disconnect { reason: reason.clone() })?;
                self.server.kicked = Some(reason);
                Ok(())
            }
            PlayerOrder::SetGameMode(mode) => self.set_game_mode(mode),
            PlayerOrder::Teleport { x, y, z, yaw, pitch } => self.teleport_to(x, y, z, yaw, pitch),
            PlayerOrder::Give { item_id, count } => {
                for stack in vanilla_commands::stacks_for(item_id, count) {
                    if !self.give_item(stack)? {
                        // Sin sitio: cae a los pies, como `ItemEntity` de `/give`.
                        if let Some(position) = self.feet_block() {
                            self.spawn_drop(position, stack)?;
                        }
                    }
                }
                Ok(())
            }
            PlayerOrder::Clear { item, max, reply } => {
                let removed = self.clear_items(item, max)?;
                let _ = reply.try_send(removed);
                Ok(())
            }
            PlayerOrder::Kill => {
                let name = self.player_name.clone();
                self.die_with(format!("{name} fue eliminado"))
            }
            PlayerOrder::RefreshPermissions => self.send_permissions(),
            PlayerOrder::Message(text) => self.system_text(text),
            PlayerOrder::EffectGive { effect, ticks, amplifier, particles } => {
                let mut instance = crate::domain::effects::EffectInstance::new(
                    crate::domain::effects::Effect(effect),
                    ticks,
                    amplifier,
                );
                instance.visible = particles;
                self.give_effect(instance)
            }
            PlayerOrder::EffectClear { effect } => self.clear_effects(effect),
            PlayerOrder::Experience { amount, levels, set } => self.command_experience(amount, levels, set),
            PlayerOrder::Enchant { enchantment, level } => self.enchant_held(&enchantment, level),
        }
    }

    /// `/effect clear`: quita uno o todos los efectos y se lo dice al cliente.
    fn clear_effects(&mut self, effect: Option<i32>) -> Result<(), SessionError> {
        let removed: Vec<crate::domain::effects::Effect> = match effect {
            Some(id) => {
                let effect = crate::domain::effects::Effect(id);
                if self.combat.effects.remove(effect) {
                    vec![effect]
                } else {
                    Vec::new()
                }
            }
            None => self.combat.effects.clear(),
        };
        for effect in removed {
            self.send(&ClientboundPacket::Combat(crate::domain::combat::packets::CombatPacket::RemoveEffect {
                entity_id: self.entity_id,
                effect: effect.0,
            }))?;
        }
        Ok(())
    }

    /// `/xp add|set` (`ExperienceCommand`): puntos o niveles. Fijar puntos por encima
    /// de lo que cabe en el nivel no hace nada, como vanilla.
    fn command_experience(&mut self, amount: i32, levels: bool, set: bool) -> Result<(), SessionError> {
        let experience = &mut self.phase6.extras.experience;
        match (levels, set) {
            (true, false) => experience.add_levels(amount),
            (false, false) => experience.add_points(amount),
            (true, true) => {
                let current = experience.level;
                experience.add_levels(amount - current);
            }
            (false, true) => {
                let needed = crate::domain::experience::needed_for_next(experience.level);
                if amount > needed {
                    return Ok(());
                }
                experience.progress = amount as f32 / needed as f32;
            }
        }
        self.phase6.dirty = true;
        self.send_experience()
    }

    /// `/enchant` sobre la pila de la mano: tiene que admitir el encantamiento y no
    /// chocar con los que ya lleva (`EnchantCommand`). Si no, se le avisa al jugador.
    fn enchant_held(&mut self, enchantment: &str, level: i32) -> Result<(), SessionError> {
        let held = self.inventory.held();
        let name = McText::literal(self.player_name.clone());
        if held.is_empty() {
            return self.system_text(McText::translatable("commands.enchant.failed.itemless", vec![name]).color("red"));
        }
        let Some(gameplay) = self.gameplay else {
            return Ok(());
        };
        let registry = &gameplay.enchantments;
        let Some(def) = registry.get(enchantment) else {
            return Ok(());
        };
        let current = held.enchantments();
        let clashes = current
            .0
            .iter()
            .any(|(other, _)| *other != def.name && !registry.compatible(other, &def.name));
        if !def.can_enchant(held) || clashes {
            return self.system_text(McText::translatable("commands.enchant.failed.incompatible", vec![name]).color("red"));
        }
        let mut enchantments = current;
        // `ItemEnchantments.Mutable.upgrade`: se queda el nivel más alto.
        let level = level.max(enchantments.level(&def.name));
        enchantments.set(&def.name, level);
        let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        self.inventory.set_slot(menu_slot, held.with_enchantments(enchantments));
        self.resync_held()
    }

    /// Cambia el modo de juego (`ServerPlayer.setGameMode`): habilidades, salud, la
    /// lista de jugadores de todos y el modo guardado.
    fn set_game_mode(&mut self, mode: u8) -> Result<(), SessionError> {
        let mode = mode.min(3);
        self.server.game_mode = mode;
        self.creative = mode == 1;
        self.flying = mode == 3;
        self.fall_distance = 0.0;
        if mode == 1 || mode == 3 {
            self.dead = false;
            self.vitals = Vitals::FULL;
            self.breath = Breath::FRESH;
        }
        self.send(&ClientboundPacket::GameEvent {
            event: GAME_EVENT_CHANGE_GAME_MODE,
            param: f32::from(mode),
        })?;
        self.send_abilities()?;
        self.send_health()?;
        self.server_hub().update_player(self.entity_id, |info| info.game_mode = mode);
        self.broadcast_packet_everywhere(&ClientboundPacket::Server(ServerPacket::PlayerInfoUpdate {
            actions: info_actions::UPDATE_GAME_MODE,
            entries: vec![self.info_update()],
        }))
    }

    /// Habilidades del modo actual (`GameType.updatePlayerAbilities`).
    fn send_abilities(&mut self) -> Result<(), SessionError> {
        let mode = self.server.game_mode;
        let creative = mode == 1;
        let spectator = mode == 3;
        self.send(&ClientboundPacket::Abilities {
            invulnerable: creative || spectator,
            flying: self.flying || spectator,
            can_fly: creative || spectator,
            instabuild: creative,
        })
    }

    /// Teletransporte de comando: posición y rotación, sin mensaje propio (lo pone el comando).
    fn teleport_to(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) -> Result<(), SessionError> {
        self.fall_distance = 0.0;
        self.server.movement.reset();
        self.ensure_chunks(x, z)?;
        self.send_position(x, y, z, yaw, pitch)?;
        self.remember_motion(Some((x, y, z)), Some((yaw, pitch)), self.sent_on_ground);
        Ok(())
    }

    /// Quita objetos del inventario (`/clear`): todos, o los de `item`, hasta `max`.
    /// Con `max = 0` solo cuenta. Devuelve cuántos.
    fn clear_items(&mut self, item: Option<i32>, max: Option<i32>) -> Result<i32, SessionError> {
        let limit = max.unwrap_or(i32::MAX);
        let mut total = 0;
        let mut changed = false;
        for slot in inventory::ARMOR_MENU_START..inventory::MENU_SLOTS {
            let stack = self.inventory.slot(slot);
            if stack.is_empty() || item.is_some_and(|wanted| wanted != stack.item_id) {
                continue;
            }
            if limit == 0 {
                total += stack.count;
                continue;
            }
            let take = stack.count.min(limit - total);
            if take <= 0 {
                break;
            }
            total += take;
            let left = stack.count - take;
            let rest = if left > 0 {
                ItemStack { count: left, ..stack }
            } else {
                ItemStack::empty()
            };
            self.inventory.set_slot(slot, rest);
            changed = true;
        }
        if changed {
            self.send_inventory()?;
            self.sync_equipment()?;
        }
        Ok(total)
    }

    // ------------------------------------------------------------ lista y latencia

    /// El keepalive volvió: latencia nueva, anunciada a todos como en vanilla.
    fn note_keep_alive_reply(&mut self, round_trip: Duration) -> Result<(), SessionError> {
        self.server.note_latency(round_trip);
        let latency = self.server.latency;
        self.server_hub().update_player(self.entity_id, |info| info.latency = latency);
        if !self.joined {
            return Ok(());
        }
        self.broadcast_packet_everywhere(&ClientboundPacket::Server(ServerPacket::PlayerInfoUpdate {
            actions: info_actions::UPDATE_LATENCY,
            entries: vec![self.info_update()],
        }))
    }

    // ------------------------------------------------------------ construir y anti-trampas

    /// ¿Puede este jugador cambiar bloques en `position`? Aventura y espectador no
    /// (`mayBuild`), y quien no es operador no toca la zona protegida del origen
    /// (`MinecraftServer.isUnderSpawnProtection`).
    fn may_edit(&self, position: BlockCoord) -> bool {
        if self.server.game_mode >= 2 {
            return false;
        }
        let radius = self.server_hub().config.spawn_protection;
        if radius <= 0 || self.permission() > 0 || self.server_hub().access().ops.is_empty() {
            return true;
        }
        position.x.abs().max(position.z.abs()) > radius
    }

    /// Alcance de rotura y colocación desde los ojos.
    fn within_reach(&self, position: BlockCoord) -> bool {
        let Some(feet) = self.feet() else {
            return true;
        };
        let reachable = multiplayer::within_block_reach(feet, position, self.creative);
        if !reachable {
            println!(
                "[anti-trampas] {} intentó tocar {},{},{} fuera de su alcance",
                self.player_name, position.x, position.y, position.z
            );
        }
        reachable
    }

    /// `moved too quickly`: falso si el salto es demasiado grande para un paquete.
    fn passes_speed_check(&mut self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        let enabled = self.server_hub().config.movement_check
            && self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .game_rules()
                .bool("player_movement_check");
        if !enabled || self.server.game_mode == 3 {
            return true;
        }
        let accepted = self.server.movement.accept(from, to, Instant::now());
        if !accepted {
            println!(
                "[anti-trampas] {} se movió demasiado rápido: {:.2},{:.2},{:.2}",
                self.player_name,
                to.0 - from.0,
                to.1 - from.1,
                to.2 - from.2
            );
        }
        accepted
    }

    /// Lote de chunks permitido ahora por el ritmo del cliente.
    fn chunk_allowance(&mut self) -> usize {
        self.server.pacer.allowance(Instant::now())
    }

    fn chunk_batch_sent(&mut self, count: usize) {
        self.server.pacer.sent(count, Instant::now());
    }

    // ------------------------------------------------------------ comandos propios

    fn select_block(&mut self, block: &block_palette::PaletteBlock) -> Result<(), SessionError> {
        self.hold_item(block.item_id)?;
        self.message_local(&format!("Ahora colocas: {}", block.name))
    }

    /// Pone `item_id` en la mano: lo selecciona si ya está en la barra, o lo mete en la
    /// casilla seleccionada.
    fn hold_item(&mut self, item_id: i32) -> Result<(), SessionError> {
        if let Some(index) = self.inventory.hotbar_index_of(item_id) {
            self.inventory.set_selected(index);
            self.send(&ClientboundPacket::SetHeldSlot { slot: index as i32 })?;
        } else {
            let stack = ItemStack::of(item_id);
            let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
            self.inventory.set_slot(menu_slot, stack);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item: stack,
            })?;
        }
        self.sync_equipment()
    }

    /// `/mobs`: resumen de criaturas, o `/mobs clear` para quitarlas todas.
    fn run_mobs(&mut self, clear: bool) -> Result<(), SessionError> {
        if clear {
            let ids = self
                .world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear_mobs();
            let count = ids.len();
            if !ids.is_empty() {
                self.broadcast_packet(&ClientboundPacket::RemoveEntities { ids })?;
            }
            return self.message_local(&format!("Criaturas quitadas: {count}"));
        }
        let stats = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mob_stats();
        let busiest = match stats.busiest_chunk {
            Some(((x, z), count)) => format!("chunk {x},{z} con {count}"),
            None => "ninguno".to_owned(),
        };
        self.message_local(&format!(
            "Criaturas: {} ({} de huevo). Chunk con más: {busiest}. Último tic: {} µs.",
            stats.total, stats.persistent, stats.tick_micros
        ))
    }

    fn run_legacy(&mut self, command: vanilla_commands::LegacyCommand) -> Result<(), SessionError> {
        match command {
            vanilla_commands::LegacyCommand::Spawn => {
                let (x, y, z) = self.player_spawn()?;
                self.teleport(x, y, z)
            }
            vanilla_commands::LegacyCommand::Block(name) => match block_palette::by_name(&name) {
                Some(block) => self.select_block(block),
                None => {
                    let options = block_palette::names().join(", ");
                    self.message_local(&format!("Bloque desconocido. Opciones: {options}"))
                }
            },
            vanilla_commands::LegacyCommand::Egg(kind) => match MobKind::from_name(&kind) {
                Some(kind) => {
                    self.hold_item(kind.spawn_egg())?;
                    self.message_local(&format!("Ahora tienes un huevo de {}", kind.name()))
                }
                None => self.message_local("Huevos: cow, pig, sheep, chicken"),
            },
            vanilla_commands::LegacyCommand::Mobs { clear } => self.run_mobs(clear),
        }
    }
}

impl<'a, T, P, E, R, B, D, S> McCommandSource for Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    fn permission_level(&self) -> u8 {
        self.server.source.level
    }

    fn player_names(&self) -> Vec<String> {
        self.entities.snapshot().into_iter().map(|player| player.name).collect()
    }
}

impl<'a, T, P, E, R, B, D, S> CommandHost for Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    fn source(&self) -> &SourceInfo {
        &self.server.source
    }

    fn hub(&self) -> &ServerHub {
        self.server_hub()
    }

    fn world(&self) -> &Mutex<WorldState> {
        self.world
    }

    fn online(&self) -> Vec<PlayerSnapshot> {
        self.entities.snapshot()
    }

    fn feedback(&mut self, text: McText) {
        let _ = self.system_text(text);
    }

    fn broadcast(&mut self, packet: &ClientboundPacket) {
        // Lo del mundo, a la dimensión de este jugador; el resto, a todos.
        let _ = if crate::application::commands::world_scoped(packet) {
            self.broadcast_packet(packet)
        } else {
            self.broadcast_packet_everywhere(packet)
        };
    }

    fn send_to(&mut self, entity_id: i32, packet: &ClientboundPacket) {
        if entity_id == self.entity_id {
            let _ = self.send(packet);
            return;
        }
        let Some(target) = self.server_hub().player(entity_id) else {
            return;
        };
        if let Ok(payload) = packet::encode_clientbound(packet, self.encoder) {
            self.send_to_subscription(target.subscription, frame::encode(&payload));
        }
    }

    fn apply_order(&mut self, order: PlayerOrder) {
        let _ = self.apply_order_now(order);
    }

    fn chat_type(&self, name: &str) -> i32 {
        self.registry_index("minecraft:chat_type", name).unwrap_or(0)
    }

    fn allocate_entity_id(&self) -> i32 {
        self.entities.allocate_entity_id()
    }

    fn legacy(&mut self, command: vanilla_commands::LegacyCommand) -> mc_commands::domain::error::CommandResult {
        match self.run_legacy(command) {
            Ok(()) => Ok(1),
            Err(_) => Ok(0),
        }
    }
}

/// Puntos dentro del nivel actual, como `/xp query points` (`experienceProgress ·
/// getXpNeededForNextLevel`, redondeado).
fn experience_points(experience: &crate::domain::experience::Experience) -> i32 {
    (experience.progress * crate::domain::experience::needed_for_next(experience.level) as f32).round() as i32
}
