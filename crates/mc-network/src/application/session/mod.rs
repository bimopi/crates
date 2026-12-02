use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::application::dimensions::Dimensions;
use crate::domain::block_interaction::{self, Interaction};
use crate::domain::block_items;
use crate::domain::block_palette;
use crate::domain::block_ray::{self, RayHit};
use crate::domain::dimensions::respawn::{self, RespawnPoint};
use crate::domain::dimensions::{self, end_portal, nether_portal, Dimension};
use crate::domain::direction::offset_for;
use crate::domain::flat_world::{
    chunk_coord, chunks_around, BIOME_REGISTRY, BLOCK_STATE_AIR, DIMENSION_TYPE_REGISTRY,
    MAX_VIEW_DISTANCE,
};
use crate::domain::fluid;
use crate::domain::food_items;
use crate::domain::game_version::GameVersion;
use crate::domain::inventory::{self, ContainerInput, Inventory};
use crate::domain::java_client_protocol::{route_for_server, JavaClientRoute};
use crate::domain::mobs::{self, MobKind};
use crate::domain::neighbor_updates;
use crate::domain::redstone;
use crate::domain::survival::{self, Breath, Hazard, Vitals};
use crate::domain::tnt;
use crate::domain::world_rules::WorldRules;
use crate::domain::{
    falling_entity_uuid, is_valid_player_name, light_dependents, BlockCoord, ClientIntent,
    ClientboundPacket, ConfigurationStage, GroundDrop, ItemStack, KnownPack, LoginStage,
    PlayerSnapshot, ProtocolState, RegistryCatalog, ServerboundPacket, Uuid, WorldState,
    FALLING_ENTITY_TYPE,
};
use crate::domain::{fire, placement_rules};
use crate::domain::{heightmap, item_ids};
use crate::ports::transport::Received;
use crate::ports::{
    BlockBreak, BlockDrops, Broadcaster, JsonEncoder, PlayerRegistry, PlayerStore, ProfileResolver,
    StatusSource, StoredPlayer, StoredPosition, Transport,
};

use super::codec::packet::Decoded;
use super::codec::{entity, error::CodecError, frame, packet};
use crate::application::world_tick;

const VANILLA_FEATURE: &str = "minecraft:vanilla";
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(10);
/// Sin respuesta al keepalive en este tiempo, el cliente se da por caído (vanilla: 15 s;
/// aquí más margen para clientes lentos). Así una conexión muerta sin FIN no queda
/// para siempre con su cola de difusión creciendo.
const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(30);
/// Cada cuánto se guarda al jugador, para que un cierre no pierda lo último.
const PLAYER_SAVE_INTERVAL: Duration = Duration::from_secs(2);
/// Cada cuánto se reenvía una corrección que el cliente aún no ha confirmado.
const TELEPORT_RESEND_INTERVAL: Duration = Duration::from_secs(1);

/// Posición enviada al cliente que espera su confirmación `AcceptTeleportation`.
#[derive(Debug, Clone, Copy)]
struct PendingTeleport {
    id: i32,
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    sent_at: Instant,
}
const GAME_EVENT_LOAD_CHUNKS: u8 = 13;
const BLOCK_ACTION_STOP_DESTROY: i32 = 3;
// Ordinales de `ServerboundPlayerActionPacket.Action` en 26.3 (protocolo 777).
const PLAYER_ACTION_DROP_ALL_ITEMS: i32 = 4;
const PLAYER_ACTION_DROP_ITEM: i32 = 5;
const PLAYER_ACTION_RELEASE_USE_ITEM: i32 = 6;
const PLAYER_ACTION_SWAP_ITEM_WITH_OFFHAND: i32 = 7;

#[derive(Debug)]
pub enum SessionError {
    Io(io::Error),
    Codec(CodecError),
    MissingRegistryEntry {
        registry: String,
        entry: String,
    },
    /// El generador de terreno de vanilla no se pudo cargar o falló.
    Worldgen(String),
}

impl From<io::Error> for SessionError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<CodecError> for SessionError {
    fn from(error: CodecError) -> Self {
        Self::Codec(error)
    }
}

pub struct Session<'a, T, P, E, R, B, D, S> {
    transport: T,
    status_source: &'a P,
    encoder: &'a E,
    profiles: &'a R,
    catalog: &'a RegistryCatalog,
    game_version: GameVersion,
    world: &'a Mutex<WorldState>,
    broadcaster: &'a B,
    entities: &'a D,
    player_store: &'a S,
    /// Qué suelta un bloque al romperse (tablas de botín). Sin él, cada bloque suelta su objeto.
    block_drops: Option<&'a dyn BlockDrops>,
    /// Dónde está el data pack del juego y con qué semilla se genera el terreno.
    data_root: PathBuf,
    seed: i64,
    /// Las tres dimensiones, si el servidor las tiene. Sin ellas (pruebas), solo hay
    /// el mundo de `world`.
    dimensions: Option<&'a Dimensions<B>>,
    /// La dimensión en la que está el jugador; `world` y `broadcaster` son los suyos.
    dimension: Dimension,
    /// Cama o ancla donde reaparece.
    respawn_point: Option<RespawnPoint>,
    /// Desde cuándo está dentro de un portal del Nether.
    portal_entered: Option<Instant>,
    /// Hasta cuándo no puede volver a cruzar.
    portal_cooldown_until: Option<Instant>,
    /// Ha salido del portal desde el último viaje (al llegar se aparece dentro de uno).
    left_portal: bool,
    entity_id: i32,
    uuid: Uuid,
    joined: bool,
    state: ProtocolState,
    status_requested: bool,
    login_stage: LoginStage,
    configuration_stage: ConfigurationStage,
    last_keep_alive: Instant,
    keep_alive_id: i64,
    /// Cuándo se mandó el keepalive que el cliente aún no ha contestado.
    keep_alive_pending: Option<Instant>,
    teleport_id: i32,
    awaiting_teleport: Option<PendingTeleport>,
    /// Radio de chunks efectivo: el de la distancia de vista del cliente, sin pasar del máximo.
    view_distance: i32,
    client_view_distance: Option<i32>,
    creative: bool,
    flying: bool,
    inventory: Inventory,
    inventory_state: i32,
    player_name: String,
    chat_rx: Option<Receiver<crate::ports::Outgoing>>,
    subscription: Option<u64>,
    loaded_chunks: HashSet<(i32, i32)>,
    /// Chunks de la ventana que aún no se han mandado, de dentro afuera.
    pending_chunks: Vec<(i32, i32)>,
    /// Cuándo salió el último lote. El siguiente espera un tic.
    chunk_batch_at: Option<Instant>,
    chunk_center: Option<(i32, i32)>,
    sent_x: f64,
    sent_y: f64,
    sent_z: f64,
    sent_yaw: f32,
    sent_pitch: f32,
    sent_on_ground: bool,
    tracking_epoch: u32,
    visible_players: HashMap<i32, PlayerSnapshot>,
    // `None` until Play has sent its initial position.
    next_player_tracking: Option<Instant>,
    vitals: Vitals,
    breath: Breath,
    vitals_at: Instant,
    last_player_save: Instant,
    /// Lo último que se guardó de este jugador, para no reescribir lo mismo.
    last_saved_player: Option<StoredPlayer>,
    fall_distance: f32,
    dead: bool,
    breaking: Option<(BlockCoord, Instant)>,
    /// Casilla de menú y momento en que empezó a comerse, si se está comiendo.
    using_item: Option<(Instant, i16)>,
    /// Compresión de paquetes activa: se activa al enviar set_compression en el login.
    compression: bool,
    /// Borde, protección del spawn y distancia de simulación (de `server.properties`).
    rules: WorldRules,
    /// Estado compartido del servidor multijugador (permisos, órdenes, marcadores...).
    hub: Option<&'a crate::application::hub::ServerHub>,
    /// Bus de plugins. Sin enchufar, no tiene oyentes.
    events: &'a dyn crate::ports::game_events::GameEvents,
    /// Lo propio de esta conexión en el servidor multijugador.
    server: crate::application::multiplayer::SessionExtras,
    /// Golpes, efectos, experiencia y objetos de uso (`combat.rs`).
    combat: CombatState,
    /// Recetas, encantamientos, logros y entidades de bloque compartidos (fase 6).
    gameplay: Option<&'a crate::application::gameplay::Gameplay>,
    /// Menú abierto, experiencia y progreso de este jugador (fase 6).
    phase6: Phase6,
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
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        transport: T,
        status_source: &'a P,
        encoder: &'a E,
        profiles: &'a R,
        catalog: &'a RegistryCatalog,
        game_version: GameVersion,
        world: &'a Mutex<WorldState>,
        broadcaster: &'a B,
        entities: &'a D,
        player_store: &'a S,
        data_root: PathBuf,
        seed: i64,
    ) -> Self {
        Self {
            transport,
            status_source,
            encoder,
            profiles,
            catalog,
            game_version,
            world,
            broadcaster,
            entities,
            player_store,
            block_drops: None,
            data_root,
            seed,
            dimensions: None,
            dimension: Dimension::Overworld,
            respawn_point: None,
            portal_entered: None,
            portal_cooldown_until: None,
            left_portal: true,
            entity_id: 0,
            uuid: Uuid::from_be_bytes([0; 16]),
            joined: false,
            state: ProtocolState::Handshake,
            status_requested: false,
            login_stage: LoginStage::Hello,
            configuration_stage: ConfigurationStage::AwaitingKnownPacks,
            last_keep_alive: Instant::now(),
            keep_alive_id: 0,
            keep_alive_pending: None,
            teleport_id: 0,
            awaiting_teleport: None,
            view_distance: MAX_VIEW_DISTANCE,
            client_view_distance: None,
            creative: true,
            flying: false,
            inventory: Inventory::default(),
            inventory_state: 0,
            player_name: String::new(),
            chat_rx: None,
            subscription: None,
            loaded_chunks: HashSet::new(),
            pending_chunks: Vec::new(),
            chunk_batch_at: None,
            chunk_center: None,
            sent_x: 0.0,
            sent_y: 0.0,
            sent_z: 0.0,
            sent_yaw: 0.0,
            sent_pitch: 0.0,
            sent_on_ground: true,
            tracking_epoch: 0,
            visible_players: HashMap::new(),
            next_player_tracking: None,
            vitals: Vitals::FULL,
            breath: Breath::FRESH,
            vitals_at: Instant::now(),
            last_player_save: Instant::now(),
            last_saved_player: None,
            fall_distance: 0.0,
            dead: false,
            breaking: None,
            using_item: None,
            compression: false,
            rules: WorldRules::default(),
            hub: None,
            events: &crate::ports::game_events::NO_GAME_EVENTS,
            server: crate::application::multiplayer::SessionExtras::default(),
            combat: CombatState::new(),
            gameplay: None,
            phase6: Phase6::new(),
        }
    }

    /// Usa estas reglas del mundo (borde, protección del spawn, simulación).
    pub fn with_world_rules(mut self, rules: WorldRules) -> Self {
        self.rules = rules;
        self
    }

    /// Enchufa el bus de plugins. Sin oyentes las llamadas no construyen el evento.
    pub fn with_events(mut self, events: &'a dyn crate::ports::game_events::GameEvents) -> Self {
        self.events = events;
        self
    }

    /// Usa estas tablas de botín al romper bloques en supervivencia.
    pub fn with_block_drops(mut self, block_drops: &'a dyn BlockDrops) -> Self {
        self.block_drops = Some(block_drops);
        self
    }

    pub fn run(&mut self) -> Result<(), SessionError> {
        let result = self.run_inner();
        self.leave();
        result
    }

    fn run_inner(&mut self) -> Result<(), SessionError> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            match self.transport.read(&mut chunk)? {
                Received::Closed => return Ok(()),
                Received::Idle => {}
                Received::Bytes(read) => {
                    buffer.extend_from_slice(&chunk[..read]);
                    while let Some((payload, consumed)) = self.next_frame(&buffer)? {
                        buffer.drain(..consumed);
                        match packet::decode_serverbound(self.state, &payload)? {
                            Decoded::Packet(received) => {
                                if !self.handle(received)? {
                                    return Ok(());
                                }
                            }
                            Decoded::Unknown { .. } => {}
                        }
                    }
                }
            }
            // Revisar después de leer respuestas pendientes y antes de simular el mundo.
            self.keep_alive_if_due()?;
            self.flush_outgoing()?;
            self.tick_survival()?;
            self.tick_eating()?;
            self.tick_phase6()?;
            self.resend_pending_teleport()?;
            self.stream_chunks()?;
            self.track_players_if_due()?;
            self.tick_portal()?;
        }
    }

    fn flush_outgoing(&mut self) -> Result<(), SessionError> {
        self.poll_orders()?;
        let mut pending = Vec::new();
        let mut dropped = false;
        if let Some(receiver) = &self.chat_rx {
            loop {
                match receiver.try_recv() {
                    Ok(bytes) => pending.push(bytes),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        dropped = true;
                        break;
                    }
                }
            }
        }
        for outgoing in pending {
            // Cambios de bloque o de luz de un chunk que este cliente no tiene: no le
            // sirven (si lo carga después, le llega ya al día con el propio chunk).
            if outgoing
                .chunk
                .is_some_and(|chunk| !self.loaded_chunks.contains(&chunk))
            {
                continue;
            }
            if self.compression {
                // La versión comprimida se calcula una vez y la comparten todas las sesiones.
                let compressed = outgoing.compressed_with(|framed| {
                    frame::decode(framed)
                        .ok()
                        .flatten()
                        .map(|(payload, _)| frame::encode_compressed(&payload))
                        .unwrap_or_default()
                });
                self.transport.write_all(&compressed)?;
            } else {
                self.transport.write_all(outgoing.frame())?;
            }
        }
        if dropped {
            // El difusor nos retiró por tener la cola llena: el cliente no da abasto.
            return Err(SessionError::Io(io::Error::new(
                io::ErrorKind::TimedOut,
                "el cliente no lee lo que se le envía",
            )));
        }
        Ok(())
    }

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
                } else if action == 1 {
                    self.send_stats()?;
                }
                Ok(true)
            }
            ServerboundPacket::SetCarriedItem { slot } => {
                if let Ok(index) = usize::try_from(slot) {
                    if self.inventory.set_selected(index) {
                        self.using_item = None;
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
                self.flying = flying;
                if flying {
                    self.fall_distance = 0.0;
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

// La sesión se parte por tema. Cada archivo es otro `impl` del mismo módulo,
// así los campos siguen siendo privados y el protocolo no cambia.
include!("events.rs");
include!("join.rs");
include!("chunks.rs");
include!("inventory.rs");
include!("multiplayer.rs");
include!("motion.rs");
include!("player_tracking.rs");
include!("blocks.rs");
include!("drops.rs");
include!("creatures.rs");
include!("survival.rs");
include!("combat.rs");
include!("net.rs");
include!("travel.rs");
include!("decoration.rs");
include!("world_reactions.rs");
include!("containers.rs");
include!("progression.rs");
