use std::collections::HashSet;
use std::io;
use std::sync::mpsc::Receiver;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::domain::block_interaction::{self, Interaction};
use crate::domain::block_items;
use crate::domain::block_palette;
use crate::domain::command::{self, Command};
use crate::domain::direction::offset_for;
use crate::domain::flat_world::{
    chunk_coord, chunks_around, BIOME_REGISTRY, BLOCK_STATE_AIR, DIMENSION_TYPE_REGISTRY,
    FLOOR_TOP_Y, MAX_VIEW_DISTANCE, OVERWORLD_DIMENSION_TYPE, PLAINS_BIOME,
};
use crate::domain::food_items;
use crate::domain::game_version::{GAME_VERSION_NAME, PROTOCOL_VERSION};
use crate::domain::inventory::{self, ContainerInput, Inventory};
use crate::domain::light::{self, ChunkLight};
use crate::domain::redstone;
use crate::domain::survival::{self, Vitals};
use crate::domain::tnt;
use crate::domain::{
    is_valid_player_name, BlockCoord, ClientIntent, ClientboundPacket, ConfigurationStage,
    GroundDrop, ItemStack, KnownPack, LoginStage, PlayerInfoEntry, PlayerSnapshot, ProtocolState,
    RegistryCatalog, ServerboundPacket, Uuid, WorldState,
};
use crate::ports::transport::Received;
use crate::ports::{
    Broadcaster, JsonEncoder, PlayerRegistry, PlayerStore, ProfileResolver, StatusSource,
    StoredPlayer, StoredPosition, Transport,
};

use super::codec::packet::Decoded;
use super::codec::{entity, error::CodecError, frame, packet};
use crate::application::world_tick;

const VANILLA_FEATURE: &str = "minecraft:vanilla";
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(10);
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

fn difficulty_name(level: i32) -> &'static str {
    match level {
        0 => "pacífico",
        1 => "fácil",
        2 => "normal",
        _ => "difícil",
    }
}

#[derive(Debug)]
pub enum SessionError {
    Io(io::Error),
    Codec(CodecError),
    MissingRegistryEntry { registry: String, entry: String },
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
    world: &'a Mutex<WorldState>,
    broadcaster: &'a B,
    entities: &'a D,
    player_store: &'a S,
    entity_id: i32,
    uuid: Uuid,
    joined: bool,
    state: ProtocolState,
    status_requested: bool,
    login_stage: LoginStage,
    configuration_stage: ConfigurationStage,
    last_keep_alive: Instant,
    keep_alive_id: i64,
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
    chat_rx: Option<Receiver<Vec<u8>>>,
    subscription: Option<u64>,
    loaded_chunks: HashSet<(i32, i32)>,
    chunk_center: Option<(i32, i32)>,
    sent_x: f64,
    sent_y: f64,
    sent_z: f64,
    sent_yaw: f32,
    sent_pitch: f32,
    sent_on_ground: bool,
    sent_ready: bool,
    vitals: Vitals,
    vitals_at: Instant,
    last_player_save: Instant,
    fall_distance: f32,
    dead: bool,
    breaking: Option<(BlockCoord, Instant)>,
    /// Casilla de menú y momento en que empezó a comerse, si se está comiendo.
    using_item: Option<(Instant, i16)>,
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
        world: &'a Mutex<WorldState>,
        broadcaster: &'a B,
        entities: &'a D,
        player_store: &'a S,
    ) -> Self {
        Self {
            transport,
            status_source,
            encoder,
            profiles,
            catalog,
            world,
            broadcaster,
            entities,
            player_store,
            entity_id: 0,
            uuid: Uuid::from_be_bytes([0; 16]),
            joined: false,
            state: ProtocolState::Handshake,
            status_requested: false,
            login_stage: LoginStage::Hello,
            configuration_stage: ConfigurationStage::AwaitingKnownPacks,
            last_keep_alive: Instant::now(),
            keep_alive_id: 0,
            teleport_id: 0,
            awaiting_teleport: None,
            view_distance: MAX_VIEW_DISTANCE,
            client_view_distance: None,
            creative: true,
            flying: false,
            inventory: Inventory::starting(),
            inventory_state: 0,
            player_name: String::new(),
            chat_rx: None,
            subscription: None,
            loaded_chunks: HashSet::new(),
            chunk_center: None,
            sent_x: 0.0,
            sent_y: 0.0,
            sent_z: 0.0,
            sent_yaw: 0.0,
            sent_pitch: 0.0,
            sent_on_ground: true,
            sent_ready: false,
            vitals: Vitals::FULL,
            vitals_at: Instant::now(),
            last_player_save: Instant::now(),
            fall_distance: 0.0,
            dead: false,
            breaking: None,
            using_item: None,
        }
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
                Received::Idle => {
                    self.flush_outgoing()?;
                    self.tick_survival()?;
                    self.tick_eating()?;
                    self.resend_pending_teleport()?;
                    self.keep_alive_if_due()?;
                }
                Received::Bytes(read) => {
                    buffer.extend_from_slice(&chunk[..read]);
                    while let Some((payload, consumed)) = frame::decode(&buffer)? {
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
                    self.flush_outgoing()?;
                    self.tick_survival()?;
                    self.tick_eating()?;
                    self.resend_pending_teleport()?;
                    self.keep_alive_if_due()?;
                }
            }
        }
    }

    fn flush_outgoing(&mut self) -> Result<(), SessionError> {
        let mut pending = Vec::new();
        if let Some(receiver) = &self.chat_rx {
            while let Ok(bytes) = receiver.try_recv() {
                pending.push(bytes);
            }
        }
        for bytes in pending {
            self.transport.write_all(&bytes)?;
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
                if protocol_version != PROTOCOL_VERSION {
                    let reason =
                        format!("Versión incompatible: el servidor usa {GAME_VERSION_NAME}");
                    self.send(&ClientboundPacket::LoginDisconnect { reason })?;
                    return Ok(false);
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
                let status = self.status_source.current_status();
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
                let session_id = self.profiles.new_session_id();
                self.uuid = profile.id;
                self.player_name = name;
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
                self.send(&ClientboundPacket::EnabledFeatures {
                    features: vec![VANILLA_FEATURE.to_owned()],
                })?;
                self.send(&ClientboundPacket::SelectKnownPacks {
                    packs: vec![KnownPack::vanilla_core()],
                })?;
                Ok(true)
            }
            ServerboundPacket::ConfigSelectKnownPacks { packs } => {
                if self.configuration_stage != ConfigurationStage::AwaitingKnownPacks {
                    return Ok(false);
                }
                if packs != vec![KnownPack::vanilla_core()] {
                    let reason =
                        format!("Tu cliente necesita el paquete vanilla {GAME_VERSION_NAME}");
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
            ServerboundPacket::UseItem { hand } => {
                self.use_item(hand)?;
                Ok(true)
            }
            ServerboundPacket::ClientCommand { action } => {
                if action == 0 && self.dead {
                    self.dead = false;
                    self.vitals = Vitals::FULL;
                    self.fall_distance = 0.0;
                    self.send_health()?;
                    self.teleport(0.5, f64::from(FLOOR_TOP_Y + 1), 0.5)?;
                }
                Ok(true)
            }
            ServerboundPacket::SetCarriedItem { slot } => {
                if let Ok(index) = usize::try_from(slot) {
                    if self.inventory.set_selected(index) {
                        self.using_item = None;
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
                self.handle_container_click(container_id, state_id, slot, button, click_type)?;
                Ok(true)
            }
            ServerboundPacket::ContainerButtonClick { .. } => Ok(true),
            ServerboundPacket::ContainerClose { .. } => Ok(true),
            ServerboundPacket::Chat { message } => {
                let text = format!("<{}> {}", self.player_name, message);
                println!("[chat] {text}");
                self.broadcast_system(text)?;
                Ok(true)
            }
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
                    if let Some((yaw, pitch)) = rotation {
                        self.entities.update_rotation(self.entity_id, yaw, pitch);
                    }
                    self.broadcast_motion(None, rotation, on_ground)?;
                    return Ok(true);
                }
                let previous = self.feet();
                if let Some((x, y, z)) = position {
                    if let Some(previous) = previous {
                        if !self.accept_position(previous, (x, y, z)) {
                            if let Some((yaw, pitch)) = rotation {
                                self.entities.update_rotation(self.entity_id, yaw, pitch);
                            }
                            let (yaw, pitch) = self.look_angles();
                            self.correct_position(previous.0, previous.1, previous.2, yaw, pitch)?;
                            self.broadcast_motion(None, rotation, on_ground)?;
                            return Ok(true);
                        }
                    }
                    self.entities.update_position(self.entity_id, x, y, z);
                    self.ensure_chunks(x, z)?;
                    if let Some(previous) = previous {
                        self.exhaust_from_move(previous, (x, y, z))?;
                        self.note_fall(previous, (x, y, z))?;
                    }
                    if !self.dead {
                        self.collect_drops(x, y, z)?;
                    }
                }
                if let Some((yaw, pitch)) = rotation {
                    self.entities.update_rotation(self.entity_id, yaw, pitch);
                }
                self.broadcast_motion(position, rotation, on_ground)?;
                Ok(true)
            }
        }
    }

    /// Posición de aparición del jugador guardado, o el punto por defecto. Recibe
    /// el jugador ya cargado para no volver a leer el almacén.
    fn spawn_position(player: Option<&StoredPlayer>) -> (f64, f64, f64, f32, f32) {
        player
            .map(|player| player.position)
            .map(|position| (position.x, position.y, position.z, position.yaw, position.pitch))
            .unwrap_or((0.5, f64::from(FLOOR_TOP_Y + 1), 0.5, 0.0, 0.0))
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
        self.player_store.save(&self.player_name, self.stored_player());
    }

    fn stored_player(&self) -> StoredPlayer {
        let position = self
            .entities
            .snapshot()
            .into_iter()
            .find(|player| player.entity_id == self.entity_id)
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
        let items = self
            .inventory
            .menu_slots()
            .into_iter()
            .enumerate()
            .filter(|(_, stack)| !stack.is_empty())
            .map(|(slot, stack)| (slot, stack.item_id, stack.count))
            .collect();
        StoredPlayer {
            position,
            mode: if self.creative { 1 } else { 0 },
            health: self.vitals.health,
            food: self.vitals.food,
            saturation: self.vitals.saturation,
            exhaustion: self.vitals.exhaustion,
            items,
        }
    }

    fn info_entry(&self) -> PlayerInfoEntry {
        PlayerInfoEntry {
            uuid: self.uuid,
            name: self.player_name.clone(),
            game_mode: if self.creative { 1 } else { 0 },
        }
    }

    /// Radio pedido por el cliente, acotado a 2..=`MAX_VIEW_DISTANCE` (10, como vanilla).
    fn wanted_view_distance(&self) -> i32 {
        self.client_view_distance
            .unwrap_or(MAX_VIEW_DISTANCE)
            .clamp(2, MAX_VIEW_DISTANCE)
    }

    /// Aplica el radio del cliente. Si ya está dentro, reajusta los chunks al instante.
    fn apply_view_distance(&mut self) -> Result<(), SessionError> {
        let wanted = self.wanted_view_distance();
        if wanted == self.view_distance {
            return Ok(());
        }
        self.view_distance = wanted;
        if self.joined {
            self.send(&ClientboundPacket::SetChunkCacheRadius { radius: wanted })?;
            if let Some((x, _, z)) = self.feet() {
                self.chunk_center = None;
                self.ensure_chunks(x, z)?;
            }
        }
        Ok(())
    }

    fn ensure_chunks(&mut self, x: f64, z: f64) -> Result<(), SessionError> {
        let center = (chunk_coord(x), chunk_coord(z));
        if self.chunk_center == Some(center) {
            return Ok(());
        }
        let desired = chunks_around(center.0, center.1, self.view_distance);
        let desired_set: HashSet<(i32, i32)> = desired.iter().copied().collect();
        let entered: Vec<(i32, i32)> = desired
            .into_iter()
            .filter(|chunk| !self.loaded_chunks.contains(chunk))
            .collect();
        let left: Vec<(i32, i32)> = self
            .loaded_chunks
            .iter()
            .copied()
            .filter(|chunk| !desired_set.contains(chunk))
            .collect();

        self.send(&ClientboundPacket::SetChunkCacheCenter {
            x: center.0,
            z: center.1,
        })?;
        if !entered.is_empty() {
            let batch_size = entered.len() as i32;
            let biome_id = self.registry_index(BIOME_REGISTRY, PLAINS_BIOME)?;
            self.send(&ClientboundPacket::ChunkBatchStart)?;
            for (chunk_x, chunk_z) in entered {
                let block_states = self
                    .world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .chunk_block_states(chunk_x, chunk_z);
                let light = self.chunk_light(chunk_x, chunk_z);
                self.send(&ClientboundPacket::LevelChunkWithLight {
                    x: chunk_x,
                    z: chunk_z,
                    biome_id,
                    block_states,
                    light,
                })?;
                self.loaded_chunks.insert((chunk_x, chunk_z));
            }
            self.send(&ClientboundPacket::ChunkBatchFinished { batch_size })?;
        }
        for (chunk_x, chunk_z) in left {
            self.send(&ClientboundPacket::ForgetLevelChunk {
                x: chunk_x,
                z: chunk_z,
            })?;
            self.loaded_chunks.remove(&(chunk_x, chunk_z));
        }
        self.chunk_center = Some(center);
        Ok(())
    }

    /// Objeto de la mano, o `None` si la casilla está vacía.
    fn held_item(&self) -> Option<i32> {
        let held = self.inventory.held();
        if held.is_empty() {
            None
        } else {
            Some(held.item_id)
        }
    }

    fn next_inventory_state(&mut self) -> i32 {
        self.inventory_state = self.inventory_state.wrapping_add(1);
        self.inventory_state
    }

    fn send_inventory(&mut self) -> Result<(), SessionError> {
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerContent {
            state_id,
            slots: self.inventory.menu_slots(),
        })?;
        self.send(&ClientboundPacket::SetHeldSlot {
            slot: self.inventory.selected() as i32,
        })?;
        self.send(&ClientboundPacket::SetCursorItem {
            item: self.inventory.carried(),
        })
    }

    /// Casilla de menú `SetCreativeSlot` de vanilla: `1..=45`, pila vacía o `count <= 64`.
    /// `slot < 0` tira la pila a los pies del jugador.
    fn handle_creative_slot(&mut self, slot: i16, item: ItemStack) -> Result<(), SessionError> {
        if !item.is_empty() && item.count > inventory::MAX_STACK {
            return Ok(());
        }
        if slot < 0 {
            if !item.is_empty() {
                if let Some(position) = self.feet_block() {
                    self.spawn_drop(position, item)?;
                }
            }
            return Ok(());
        }
        let menu_slot = slot as usize;
        if !(1..=45).contains(&menu_slot) {
            return Ok(());
        }
        self.inventory.set_slot(menu_slot, item);
        self.using_item = None;
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot,
            item,
        })?;
        self.sync_equipment()
    }

    /// Clic del menú del jugador (contenedor 0). Reenvía lo que cambió o resincroniza
    /// entero si el cliente manda un `state_id` viejo, y suelta las pilas tiradas.
    fn handle_container_click(
        &mut self,
        container_id: i32,
        state_id: i32,
        slot: i16,
        button: i8,
        click_type: i32,
    ) -> Result<(), SessionError> {
        if container_id != 0 || self.dead {
            return Ok(());
        }
        let input = ContainerInput::from_id(click_type);
        let outcome = self.inventory.click(slot, button, input, self.creative);
        if outcome.changed.is_empty()
            && outcome.dropped.is_empty()
            && !outcome.carried_changed
            && !outcome.held_changed
        {
            return Ok(());
        }
        self.using_item = None;
        if state_id != self.inventory_state {
            self.send_inventory()?;
        } else {
            let state_id = self.next_inventory_state();
            for menu_slot in &outcome.changed {
                let item = self.inventory.slot(*menu_slot);
                self.send(&ClientboundPacket::SetContainerSlot {
                    state_id,
                    slot: *menu_slot as i16,
                    item,
                })?;
            }
            if outcome.carried_changed {
                self.send(&ClientboundPacket::SetCursorItem {
                    item: self.inventory.carried(),
                })?;
            }
            if outcome.held_changed {
                self.send(&ClientboundPacket::SetHeldSlot {
                    slot: self.inventory.selected() as i32,
                })?;
            }
        }
        if let Some(position) = self.feet_block() {
            for stack in outcome.dropped {
                self.spawn_drop(position, stack)?;
            }
        }
        let touches_equipment = outcome
            .changed
            .iter()
            .any(|menu_slot| (5..=8).contains(menu_slot) || *menu_slot == 45);
        if outcome.held_changed || touches_equipment {
            self.sync_equipment()?;
        }
        Ok(())
    }

    fn feet_block(&self) -> Option<BlockCoord> {
        self.feet()
            .map(|(x, y, z)| BlockCoord::new(x as i32, y as i32, z as i32))
    }

    fn select_block(&mut self, block: &block_palette::PaletteBlock) -> Result<(), SessionError> {
        if let Some(index) = self.inventory.hotbar_index_of(block.item_id) {
            self.inventory.set_selected(index);
            self.send(&ClientboundPacket::SetHeldSlot { slot: index as i32 })?;
        } else {
            let stack = ItemStack::of(block.item_id);
            let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
            self.inventory.set_slot(menu_slot, stack);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item: stack,
            })?;
        }
        self.sync_equipment()?;
        self.message_local(&format!("Ahora colocas: {}", block.name))
    }

    fn send_abilities(&mut self) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::Abilities {
            invulnerable: self.creative,
            flying: self.flying,
            can_fly: self.creative,
            instabuild: self.creative,
        })
    }

    fn run_command(&mut self, line: &str) -> Result<(), SessionError> {
        match command::parse(line) {
            Command::Help => self.message_local(command::help_text()),
            Command::Spawn => self.teleport(0.5, f64::from(FLOOR_TOP_Y + 1), 0.5),
            Command::Teleport { x, y, z } => self.teleport(x, y, z),
            Command::GameMode { creative } => {
                self.creative = creative;
                self.flying = false;
                self.fall_distance = 0.0;
                if creative {
                    self.dead = false;
                    self.vitals = Vitals::FULL;
                }
                self.send(&ClientboundPacket::GameEvent {
                    event: 3,
                    param: if creative { 1.0 } else { 0.0 },
                })?;
                self.send_abilities()?;
                self.send_health()?;
                self.message_local(if creative {
                    "Modo creativo"
                } else {
                    "Modo supervivencia"
                })
            }
            Command::List => {
                let names: Vec<String> = self
                    .entities
                    .snapshot()
                    .into_iter()
                    .map(|player| player.name)
                    .collect();
                self.message_local(&format!(
                    "Jugadores ({}): {}",
                    names.len(),
                    names.join(", ")
                ))
            }
            Command::Say { message } => {
                let text = format!("[{}] {}", self.player_name, message);
                self.broadcast_system(text)
            }
            Command::Me { action } => {
                let text = format!("* {} {}", self.player_name, action);
                self.broadcast_system(text)
            }
            Command::Weather { rain, thunder } => {
                let weather = if thunder { 2 } else if rain { 1 } else { 0 };
                self.world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_weather(weather);
                for packet in world_tick::weather_packets(weather) {
                    self.broadcast_packet(&packet)?;
                }
                self.broadcast_system(format!(
                    "Clima: {}",
                    if thunder {
                        "tormenta"
                    } else if rain {
                        "lluvia"
                    } else {
                        "despejado"
                    }
                ))
            }
            Command::Difficulty { level } => {
                self.world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_difficulty(level);
                self.send(&ClientboundPacket::ChangeDifficulty {
                    level,
                    locked: false,
                })?;
                self.message_local(&format!("Dificultad: {}", difficulty_name(level)))
            }
            Command::Time { ticks } => {
                self.world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .set_time(ticks);
                self.broadcast_packet(&ClientboundPacket::SetTime { total_ticks: ticks })?;
                self.message_local(&format!("Hora fijada en {ticks} ticks"))
            }
            Command::Block { name } => match block_palette::by_name(&name) {
                Some(block) => self.select_block(block),
                None => {
                    let options = block_palette::names().join(", ");
                    self.message_local(&format!("Bloque desconocido. Opciones: {options}"))
                }
            },
            Command::Unknown => self.message_local("Comando desconocido. Usa /help"),
        }
    }

    /// Guarda la equipación en el registro y la anuncia a los demás con los seis
    /// ordinales de `EquipmentSlot`: 0 mano, 1 mano secundaria, 2 pies, 3 piernas,
    /// 4 pecho y 5 cabeza.
    fn sync_equipment(&mut self) -> Result<(), SessionError> {
        let held = self.inventory.held();
        let offhand = self.inventory.offhand();
        let armor = [
            self.inventory.armor(0),
            self.inventory.armor(1),
            self.inventory.armor(2),
            self.inventory.armor(3),
        ];
        self.entities.update_held(self.entity_id, held);
        self.entities.update_equipment(self.entity_id, offhand, armor);
        if self.sent_ready {
            self.broadcast_except(&ClientboundPacket::SetEquipment {
                entity_id: self.entity_id,
                slots: vec![
                    (0, held),
                    (1, offhand),
                    (2, armor[0]),
                    (3, armor[1]),
                    (4, armor[2]),
                    (5, armor[3]),
                ],
            })?;
        }
        Ok(())
    }

    fn broadcast_except(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        self.broadcaster.broadcast_except(
            self.subscription.unwrap_or(u64::MAX),
            frame::encode(&payload),
        );
        Ok(())
    }

    fn broadcast_motion(
        &mut self,
        position: Option<(f64, f64, f64)>,
        rotation: Option<(f32, f32)>,
        on_ground: bool,
    ) -> Result<(), SessionError> {
        if !self.sent_ready {
            return Ok(());
        }
        let entity_id = self.entity_id;
        let mut yaw = self.sent_yaw;
        let mut pitch = self.sent_pitch;
        let mut yaw_changed = false;
        let mut rot_changed = false;
        if let Some((next_yaw, next_pitch)) = rotation {
            yaw_changed = entity::pack_degrees(next_yaw) != entity::pack_degrees(yaw);
            rot_changed =
                yaw_changed || entity::pack_degrees(next_pitch) != entity::pack_degrees(pitch);
            if rot_changed {
                yaw = next_yaw;
                pitch = next_pitch;
            }
        }
        let ground_changed = on_ground != self.sent_on_ground;

        if let Some((x, y, z)) = position {
            match entity::try_linear_delta((self.sent_x, self.sent_y, self.sent_z), (x, y, z)) {
                Some((0, 0, 0)) => {
                    if rot_changed || ground_changed {
                        self.send_look(entity_id, yaw, pitch, on_ground, yaw_changed)?;
                    }
                }
                Some(delta) => {
                    if rot_changed {
                        self.broadcast_except(&ClientboundPacket::MoveEntityPosRot {
                            entity_id,
                            delta,
                            yaw,
                            pitch,
                            on_ground,
                        })?;
                        if yaw_changed {
                            self.broadcast_except(&ClientboundPacket::RotateHead {
                                entity_id,
                                yaw,
                            })?;
                        }
                    } else {
                        self.broadcast_except(&ClientboundPacket::MoveEntityPos {
                            entity_id,
                            delta,
                            on_ground,
                        })?;
                    }
                    self.sent_x = x;
                    self.sent_y = y;
                    self.sent_z = z;
                    self.remember_look(yaw, pitch, on_ground, rot_changed);
                }
                None => {
                    self.broadcast_except(&ClientboundPacket::SyncEntityPosition {
                        entity_id,
                        x,
                        y,
                        z,
                        yaw,
                        pitch,
                        on_ground,
                    })?;
                    if yaw_changed {
                        self.broadcast_except(&ClientboundPacket::RotateHead { entity_id, yaw })?;
                    }
                    self.sent_x = x;
                    self.sent_y = y;
                    self.sent_z = z;
                    self.remember_look(yaw, pitch, on_ground, true);
                }
            }
        } else if rot_changed || ground_changed {
            self.send_look(entity_id, yaw, pitch, on_ground, yaw_changed)?;
        }
        Ok(())
    }

    fn send_look(
        &mut self,
        entity_id: i32,
        yaw: f32,
        pitch: f32,
        on_ground: bool,
        yaw_changed: bool,
    ) -> Result<(), SessionError> {
        self.broadcast_except(&ClientboundPacket::MoveEntityRot {
            entity_id,
            yaw,
            pitch,
            on_ground,
        })?;
        if yaw_changed {
            self.broadcast_except(&ClientboundPacket::RotateHead { entity_id, yaw })?;
        }
        self.remember_look(yaw, pitch, on_ground, true);
        Ok(())
    }

    fn remember_look(&mut self, yaw: f32, pitch: f32, on_ground: bool, rotation_sent: bool) {
        if rotation_sent {
            self.sent_yaw = yaw;
            self.sent_pitch = pitch;
        }
        self.sent_on_ground = on_ground;
    }

    fn teleport(&mut self, x: f64, y: f64, z: f64) -> Result<(), SessionError> {
        self.fall_distance = 0.0;
        self.ensure_chunks(x, z)?;
        self.send_position(x, y, z, self.sent_yaw, self.sent_pitch)?;
        self.entities.update_position(self.entity_id, x, y, z);
        self.sent_x = x;
        self.sent_y = y;
        self.sent_z = z;
        if self.sent_ready {
            self.broadcast_except(&ClientboundPacket::SyncEntityPosition {
                entity_id: self.entity_id,
                x,
                y,
                z,
                yaw: self.sent_yaw,
                pitch: self.sent_pitch,
                on_ground: self.sent_on_ground,
            })?;
        }
        self.message_local(&format!("Teletransportado a {x:.1} {y:.1} {z:.1}"))
    }

    fn message_local(&mut self, text: &str) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::SystemChat {
            text: text.to_owned(),
        })
    }

    fn broadcast_system(&mut self, text: String) -> Result<(), SessionError> {
        let payload =
            packet::encode_clientbound(&ClientboundPacket::SystemChat { text }, self.encoder)?;
        self.broadcaster.broadcast(frame::encode(&payload));
        Ok(())
    }

    fn broadcast_packet(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        self.broadcaster.broadcast(frame::encode(&payload));
        Ok(())
    }

    fn change_block(&mut self, position: BlockCoord, state: i32) -> Result<bool, SessionError> {
        let changed = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_block_state(position, state);
        if changed {
            println!(
                "[mundo] {} cambió el bloque {},{},{} a estado {}",
                self.player_name, position.x, position.y, position.z, state
            );
            let payload = packet::encode_clientbound(
                &ClientboundPacket::BlockUpdate { position, state },
                self.encoder,
            )?;
            self.broadcaster.broadcast(frame::encode(&payload));
            self.refresh_redstone(position)?;
            self.ignite_nearby_tnt(&[position])?;
            self.update_light(position)?;
        }
        Ok(changed)
    }

    /// Recalcula la energía de la redstone alrededor de `position` y avisa de los cambios.
    fn refresh_redstone(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let changes = redstone::refresh(position, |near| self.block_state(near));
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
            self.broadcast_light(chunk_x, chunk_z)?;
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
        self.broadcast_packet(&tnt::add_entity_packet(entity_id, position))
    }

    fn block_state(&self, position: BlockCoord) -> i32 {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .block_state(position)
    }

    /// Calcula la luz de cielo y de bloque de un chunk desde el mundo actual.
    fn chunk_light(&self, chunk_x: i32, chunk_z: i32) -> ChunkLight {
        // Un chunk sin ediciones es plano y ya está bien con la luz por defecto;
        // calcularla sólo donde hay cambios evita 441 cálculos al entrar.
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        if world.chunk_is_edited(chunk_x, chunk_z) {
            light::compute(chunk_x, chunk_z, |p| world.block_state(p))
        } else {
            light::default_light()
        }
    }

    /// Recalcula y anuncia la luz del chunk que contiene `position`.
    fn update_light(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let chunk_x = chunk_coord(f64::from(position.x));
        let chunk_z = chunk_coord(f64::from(position.z));
        self.broadcast_light(chunk_x, chunk_z)
    }

    /// Calcula la luz de un chunk y la manda a todos los clientes.
    fn broadcast_light(&mut self, chunk_x: i32, chunk_z: i32) -> Result<(), SessionError> {
        let light = self.chunk_light(chunk_x, chunk_z);
        self.broadcast_packet(&ClientboundPacket::LightUpdate {
            x: chunk_x,
            z: chunk_z,
            light,
        })
    }

    fn difficulty(&self) -> i32 {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .difficulty()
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
                return Ok(());
            }
            PLAYER_ACTION_SWAP_ITEM_WITH_OFFHAND => return self.swap_offhand(),
            _ => {}
        }
        if self.creative {
            if action == 0 || action == BLOCK_ACTION_STOP_DESTROY {
                self.break_block(position)?;
            }
            return Ok(());
        }
        match action {
            0 => {
                if survival::break_time(self.block_state(position), self.held_item()).is_some() {
                    self.breaking = Some((position, Instant::now()));
                } else {
                    self.breaking = None;
                    self.resend_block(position)?;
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
                let held_item = self.held_item();
                let ready = self.breaking.is_some_and(|(started, at)| {
                    started == position
                        && survival::break_time(state, held_item)
                            .is_some_and(|time| at.elapsed() >= time)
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

    fn handle_place(
        &mut self,
        position: BlockCoord,
        direction: i32,
        hit_y: f32,
    ) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let Some(offset) = offset_for(direction) else {
            return Ok(());
        };
        // Como vanilla: un bloque interactivo se usa en vez de colocar el de la mano.
        match block_interaction::interaction(self.block_state(position)) {
            Interaction::Toggle(state) => {
                self.change_block(position, state)?;
                return Ok(());
            }
            Interaction::Blocked => return self.resend_block(position),
            Interaction::Place => {}
        }
        let held = self.inventory.held();
        let placement = if held.is_empty() {
            None
        } else {
            crate::domain::block_placement::placeable(held.item_id)
                .map(|placeable| placeable.state_for(direction, hit_y, self.sent_yaw))
                .or_else(|| block_items::state_for_item(held.item_id))
        };
        let Some(state) = placement else {
            // El objeto de la mano no coloca bloques: si es comida, empezamos a comer.
            return self.start_eating(inventory::HOTBAR_MENU_START + self.inventory.selected());
        };
        if !self.creative && self.inventory.held().is_empty() {
            return Ok(());
        }
        let target = position.offset(offset);
        if self.placement_blocked(target) {
            return self.resend_block(target);
        }
        if self.change_block(target, state)? && !self.creative {
            self.consume_held()?;
        }
        Ok(())
    }

    fn break_block(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let state = self.block_state(position);
        let held_item = self.held_item();
        if !self.creative && survival::break_time(state, held_item).is_none() {
            return self.resend_block(position);
        }
        if self.change_block(position, BLOCK_STATE_AIR)? && !self.creative {
            if let Some(item_id) = survival::dropped_item(state, held_item) {
                self.spawn_drop(position, ItemStack::one(item_id))?;
                self.note_exhaustion(0.005)?;
            }
        }
        Ok(())
    }

    fn resend_block(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let state = self.block_state(position);
        self.send(&ClientboundPacket::BlockUpdate { position, state })
    }

    /// Usar el objeto de la mano: comer si es comida.
    fn use_item(&mut self, hand: i32) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        let menu_slot = if hand == 1 {
            inventory::OFFHAND_MENU_SLOT
        } else {
            inventory::HOTBAR_MENU_START + self.inventory.selected()
        };
        self.start_eating(menu_slot)
    }

    /// Empieza a comer la comida de `menu_slot`, si la hay y si se puede comer.
    fn start_eating(&mut self, menu_slot: usize) -> Result<(), SessionError> {
        let stack = self.inventory.slot(menu_slot);
        let Some(food) = food_items::food(stack.item_id) else {
            return Ok(());
        };
        if !survival::can_eat(&self.vitals, food.always_edible) {
            return Ok(());
        }
        self.using_item = Some((Instant::now(), menu_slot as i16));
        Ok(())
    }

    /// Termina de comer cuando pasa `EAT_DURATION`: aplica la comida, gasta un
    /// objeto de la casilla y avisa de la salud y la hambre.
    fn tick_eating(&mut self) -> Result<(), SessionError> {
        if self.dead {
            self.using_item = None;
            return Ok(());
        }
        let Some((started, menu_slot)) = self.using_item else {
            return Ok(());
        };
        if started.elapsed() < survival::EAT_DURATION {
            return Ok(());
        }
        self.using_item = None;
        let menu_slot = menu_slot as usize;
        let stack = self.inventory.slot(menu_slot);
        let Some(food) = food_items::food(stack.item_id) else {
            return Ok(());
        };
        survival::eat(&mut self.vitals, food.nutrition, food.saturation_modifier);
        self.consume_slot(menu_slot)?;
        self.send_health()
    }

    fn consume_held(&mut self) -> Result<(), SessionError> {
        let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        self.consume_slot(menu_slot)
    }

    /// Gasta un objeto de `menu_slot` y reenvía la casilla.
    fn consume_slot(&mut self, menu_slot: usize) -> Result<(), SessionError> {
        let stack = self.inventory.slot(menu_slot);
        if stack.is_empty() {
            return Ok(());
        }
        let item = if stack.count <= 1 {
            ItemStack::empty()
        } else {
            ItemStack {
                count: stack.count - 1,
                item_id: stack.item_id,
            }
        };
        self.inventory.set_slot(menu_slot, item);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: menu_slot as i16,
            item,
        })?;
        self.sync_equipment()
    }

    /// Tira la pila de la mano entera (`whole`) o solo un objeto, desde la
    /// casilla de la barra rápida seleccionada.
    fn drop_held(&mut self, whole: bool) -> Result<(), SessionError> {
        let menu_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        let stack = self.inventory.slot(menu_slot);
        if stack.is_empty() {
            return Ok(());
        }
        let Some(position) = self.feet_block() else {
            return Ok(());
        };
        let amount = if whole { stack.count } else { 1 };
        self.spawn_drop(
            position,
            ItemStack {
                count: amount,
                item_id: stack.item_id,
            },
        )?;
        let remaining = stack.count - amount;
        let item = if remaining <= 0 {
            ItemStack::empty()
        } else {
            ItemStack {
                count: remaining,
                item_id: stack.item_id,
            }
        };
        if item.is_empty() {
            // Como vanilla: si la pila usada se vacía, se deja de comer.
            self.using_item = None;
        }
        self.inventory.set_slot(menu_slot, item);
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: menu_slot as i16,
            item,
        })?;
        self.sync_equipment()
    }

    /// Intercambia la casilla seleccionada de la barra rápida con la mano secundaria.
    fn swap_offhand(&mut self) -> Result<(), SessionError> {
        let hotbar_slot = inventory::HOTBAR_MENU_START + self.inventory.selected();
        let main = self.inventory.slot(hotbar_slot);
        let offhand = self.inventory.slot(inventory::OFFHAND_MENU_SLOT);
        self.inventory.set_slot(hotbar_slot, offhand);
        self.inventory.set_slot(inventory::OFFHAND_MENU_SLOT, main);
        self.using_item = None;
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: hotbar_slot as i16,
            item: offhand,
        })?;
        let state_id = self.next_inventory_state();
        self.send(&ClientboundPacket::SetContainerSlot {
            state_id,
            slot: inventory::OFFHAND_MENU_SLOT as i16,
            item: main,
        })?;
        self.sync_equipment()
    }

    fn give_item(&mut self, stack: ItemStack) -> Result<bool, SessionError> {
        if stack.is_empty() {
            return Ok(true);
        }
        let outcome = self.inventory.give(stack);
        for menu_slot in outcome.changed {
            let item = self.inventory.slot(menu_slot);
            let state_id = self.next_inventory_state();
            self.send(&ClientboundPacket::SetContainerSlot {
                state_id,
                slot: menu_slot as i16,
                item,
            })?;
        }
        if outcome.held_changed {
            self.sync_equipment()?;
        }
        Ok(outcome.stored)
    }

    fn spawn_drop(&mut self, position: BlockCoord, stack: ItemStack) -> Result<(), SessionError> {
        let entity_id = self.entities.allocate_entity_id();
        let drop = GroundDrop::new(
            entity_id,
            Uuid::from_u128(0xD000_0000_0000_0000 | u128::from(entity_id as u32)),
            f64::from(position.x) + 0.5,
            f64::from(position.y) + 0.5,
            f64::from(position.z) + 0.5,
            stack,
        );
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .spawn_drop(drop);
        self.broadcast_drop(drop)?;
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reveal_drop(drop.entity_id);
        Ok(())
    }

    fn broadcast_drop(&mut self, drop: GroundDrop) -> Result<(), SessionError> {
        self.broadcast_packet(&ClientboundPacket::AddEntity {
            entity_id: drop.entity_id,
            uuid: drop.uuid,
            entity_type: survival::ITEM_ENTITY_TYPE,
            x: drop.x,
            y: drop.y,
            z: drop.z,
        })?;
        self.broadcast_packet(&ClientboundPacket::SetItemEntity {
            entity_id: drop.entity_id,
            item: drop.stack,
        })
    }

    fn send_existing_drops(&mut self) -> Result<(), SessionError> {
        let drops = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drops()
            .to_vec();
        for drop in drops {
            self.send(&ClientboundPacket::AddEntity {
                entity_id: drop.entity_id,
                uuid: drop.uuid,
                entity_type: survival::ITEM_ENTITY_TYPE,
                x: drop.x,
                y: drop.y,
                z: drop.z,
            })?;
            self.send(&ClientboundPacket::SetItemEntity {
                entity_id: drop.entity_id,
                item: drop.stack,
            })?;
        }
        Ok(())
    }

    fn collect_drops(&mut self, x: f64, y: f64, z: f64) -> Result<(), SessionError> {
        let near = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drops_near(x, y, z);
        for drop in near {
            if !self.give_item(drop.stack)? {
                continue;
            }
            self.world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove_drop(drop.entity_id);
            self.broadcast_packet(&ClientboundPacket::TakeItem {
                item_id: drop.entity_id,
                player_id: self.entity_id,
                amount: drop.stack.count,
            })?;
            self.broadcast_packet(&ClientboundPacket::RemoveEntities {
                ids: vec![drop.entity_id],
            })?;
        }
        Ok(())
    }

    fn exhaust_from_move(
        &mut self,
        from: (f64, f64, f64),
        to: (f64, f64, f64),
    ) -> Result<(), SessionError> {
        if self.creative || self.flying {
            return Ok(());
        }
        let horizontal = (to.0 - from.0).hypot(to.2 - from.2).min(1.0);
        let mut amount = if horizontal > 0.23 {
            horizontal * 0.1
        } else {
            0.0
        };
        let rise = to.1 - from.1;
        if (0.25..1.25).contains(&rise) {
            amount += if horizontal > 0.23 { 0.2 } else { 0.05 };
        }
        self.note_exhaustion(amount as f32)
    }

    fn note_fall(
        &mut self,
        from: (f64, f64, f64),
        to: (f64, f64, f64),
    ) -> Result<(), SessionError> {
        if self.creative || self.flying || self.dead {
            self.fall_distance = 0.0;
            return Ok(());
        }
        let supported = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .supports_body(to.0, to.1, to.2);
        let descended = (from.1 - to.1) as f32;
        let (distance, damage) = survival::step_fall(self.fall_distance, descended, supported);
        self.fall_distance = distance;
        if damage > 0.0 {
            self.apply_damage(damage, format!("{} cayó desde muy alto", self.player_name))?;
        }
        Ok(())
    }

    fn apply_void(&mut self, ticks: i32) -> Result<(), SessionError> {
        let Some((_, y, _)) = self.feet() else {
            return Ok(());
        };
        if !survival::in_void(y) {
            return Ok(());
        }
        self.apply_damage(
            survival::VOID_DAMAGE_PER_TICK * ticks as f32,
            format!("{} cayó al vacío", self.player_name),
        )
    }

    fn apply_damage(&mut self, amount: f32, message: String) -> Result<(), SessionError> {
        if self.dead || amount <= 0.0 {
            return Ok(());
        }
        self.vitals.health = (self.vitals.health - amount).max(0.0);
        if self.vitals.health <= 0.0 {
            self.die_with(message)
        } else {
            self.send_health()
        }
    }

    fn note_exhaustion(&mut self, amount: f32) -> Result<(), SessionError> {
        if self.creative || amount <= 0.0 {
            return Ok(());
        }
        let difficulty = self.difficulty();
        let before = (self.vitals.health, self.vitals.food, self.vitals.saturation);
        survival::add_exhaustion(&mut self.vitals, amount, difficulty);
        if (self.vitals.health, self.vitals.food, self.vitals.saturation) != before {
            self.send_health()?;
        }
        if self.vitals.health <= 0.0 {
            self.die()?;
        }
        Ok(())
    }

    fn tick_survival(&mut self) -> Result<(), SessionError> {
        if !self.joined {
            return Ok(());
        }
        self.autosave_player();
        let elapsed = self.vitals_at.elapsed();
        self.vitals_at = Instant::now();
        let ticks = i32::try_from(elapsed.as_millis() / 50)
            .unwrap_or(40)
            .min(40);
        if ticks > 0 && !self.dead && !self.creative {
            let difficulty = self.difficulty();
            let before = (self.vitals.health, self.vitals.food, self.vitals.saturation);
            survival::tick_vitals(&mut self.vitals, ticks, difficulty);
            if self.vitals.health <= 0.0 {
                self.die()?;
            } else if (self.vitals.health, self.vitals.food, self.vitals.saturation) != before {
                self.send_health()?;
            }
        }
        if ticks > 0 && !self.dead {
            self.apply_void(ticks)?;
        }
        if self.dead {
            return Ok(());
        }
        if let Some((x, y, z)) = self.feet() {
            self.collect_drops(x, y, z)?;
        }
        Ok(())
    }

    fn feet(&self) -> Option<(f64, f64, f64)> {
        self.entities
            .snapshot()
            .into_iter()
            .find(|player| player.entity_id == self.entity_id)
            .map(|player| (player.x, player.y, player.z))
    }

    fn accept_position(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> bool {
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        if world.blocks_body(from.0, from.1, from.2) {
            return true;
        }
        world.passage_clear(from, to)
    }

    fn placement_blocked(&self, target: BlockCoord) -> bool {
        let Some((x, y, z)) = self.feet() else {
            return false;
        };
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .placement_hits_body(x, y, z, target)
    }

    fn correct_position(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    ) -> Result<(), SessionError> {
        self.send_position(x, y, z, yaw, pitch)
    }

    /// Ángulos actuales del jugador según el registro de entidades.
    fn look_angles(&self) -> (f32, f32) {
        self.entities
            .snapshot()
            .into_iter()
            .find(|player| player.entity_id == self.entity_id)
            .map(|player| (player.yaw, player.pitch))
            .unwrap_or((self.sent_yaw, self.sent_pitch))
    }

    /// Manda una posición absoluta con su rotación y espera la confirmación del cliente.
    fn send_position(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    ) -> Result<(), SessionError> {
        self.teleport_id += 1;
        let pending = PendingTeleport {
            id: self.teleport_id,
            x,
            y,
            z,
            yaw,
            pitch,
            sent_at: Instant::now(),
        };
        self.awaiting_teleport = Some(pending);
        self.send_pending(pending)
    }

    fn send_pending(&mut self, pending: PendingTeleport) -> Result<(), SessionError> {
        println!(
            "[teletransporte] {} id {} a {:.2} {:.2} {:.2}",
            self.player_name, pending.id, pending.x, pending.y, pending.z
        );
        self.send(&ClientboundPacket::PlayerPosition {
            teleport_id: pending.id,
            x: pending.x,
            y: pending.y,
            z: pending.z,
            yaw: pending.yaw,
            pitch: pending.pitch,
        })
    }

    /// Si el cliente no ha confirmado la corrección en un segundo, se reenvía.
    fn resend_pending_teleport(&mut self) -> Result<(), SessionError> {
        let Some(pending) = self.awaiting_teleport else {
            return Ok(());
        };
        if pending.sent_at.elapsed() < TELEPORT_RESEND_INTERVAL {
            return Ok(());
        }
        let pending = PendingTeleport {
            sent_at: Instant::now(),
            ..pending
        };
        self.awaiting_teleport = Some(pending);
        self.send_pending(pending)
    }

    fn die(&mut self) -> Result<(), SessionError> {
        self.die_with(format!("{} murió", self.player_name))
    }

    fn die_with(&mut self, text: String) -> Result<(), SessionError> {
        if self.dead {
            return Ok(());
        }
        self.drop_inventory()?;
        self.dead = true;
        self.using_item = None;
        self.vitals.health = 0.0;
        self.fall_distance = 0.0;
        self.send_health()?;
        self.broadcast_system(text)
    }

    /// Al morir cae todo: armadura, inventario principal, barra rápida y mano
    /// secundaria (casillas de menú 5..=45). El cursor no se toca.
    fn drop_inventory(&mut self) -> Result<(), SessionError> {
        let Some(position) = self.feet_block() else {
            return Ok(());
        };
        let mut dropped = false;
        for menu_slot in 5..=45 {
            let stack = self.inventory.slot(menu_slot);
            if stack.is_empty() {
                continue;
            }
            self.inventory.set_slot(menu_slot, ItemStack::empty());
            self.spawn_drop(position, stack)?;
            dropped = true;
        }
        if dropped {
            self.send_inventory()?;
            self.sync_equipment()?;
        }
        Ok(())
    }

    fn send_health(&mut self) -> Result<(), SessionError> {
        let (health, food, saturation) = if self.creative && !self.dead {
            (
                Vitals::FULL.health,
                Vitals::FULL.food,
                Vitals::FULL.saturation,
            )
        } else {
            (self.vitals.health, self.vitals.food, self.vitals.saturation)
        };
        self.send(&ClientboundPacket::SetHealth {
            health,
            food,
            saturation,
        })
    }

    fn leave(&mut self) {
        if let Some(id) = self.subscription.take() {
            self.broadcaster.unregister(id);
        }
        self.chat_rx = None;
        if self.joined {
            self.joined = false;
            self.player_store
                .save(&self.player_name, self.stored_player());
            self.entities.remove(self.entity_id);
            if let Ok(payload) = packet::encode_clientbound(
                &ClientboundPacket::PlayerInfoRemove {
                    uuids: vec![self.uuid],
                },
                self.encoder,
            ) {
                self.broadcaster.broadcast(frame::encode(&payload));
            }
            if let Ok(payload) = packet::encode_clientbound(
                &ClientboundPacket::RemoveEntities {
                    ids: vec![self.entity_id],
                },
                self.encoder,
            ) {
                self.broadcaster.broadcast(frame::encode(&payload));
            }
        }
        if !self.player_name.is_empty() {
            let text = format!("{} salió del juego", self.player_name);
            let _ = self.broadcast_system(text);
        }
    }

    fn send_join_world(&mut self) -> Result<(), SessionError> {
        println!("[jugador] {} entra al mundo", self.player_name);
        let (id, receiver) = self.broadcaster.register();
        self.subscription = Some(id);
        self.chat_rx = Some(receiver);
        self.entity_id = self.entities.allocate_entity_id();
        self.joined = true;
        let dimension_type_id =
            self.registry_index(DIMENSION_TYPE_REGISTRY, OVERWORLD_DIMENSION_TYPE)?;
        self.send(&ClientboundPacket::PlayLogin {
            entity_id: self.entity_id,
            dimension_type_id,
            view_radius: MAX_VIEW_DISTANCE,
        })?;
        self.send(&ClientboundPacket::GameEvent {
            event: GAME_EVENT_LOAD_CHUNKS,
            param: 0.0,
        })?;
        // Restaura el estado guardado antes de anunciar habilidades, inventario y
        // salud. Sin jugador guardado se quedan los valores por defecto.
        let stored = self.player_store.load(&self.player_name);
        if let Some(player) = &stored {
            self.creative = player.mode == 1;
            self.vitals = Vitals {
                health: player.health,
                food: player.food,
                saturation: player.saturation,
                exhaustion: player.exhaustion,
                timer: 0,
            };
            for (slot, item_id, count) in &player.items {
                self.inventory.set_slot(
                    *slot,
                    ItemStack {
                        count: *count,
                        item_id: *item_id,
                    },
                );
            }
        }
        self.send_abilities()?;
        self.send_inventory()?;
        self.send_health()?;
        let time = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .time();
        self.send(&ClientboundPacket::SetTime { total_ticks: time })?;
        let weather = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .weather();
        for packet in world_tick::weather_packets(weather) {
            self.send(&packet)?;
        }
        let (spawn_x, spawn_y, spawn_z, spawn_yaw, spawn_pitch) =
            Self::spawn_position(stored.as_ref());
        self.view_distance = self.wanted_view_distance();
        self.send(&ClientboundPacket::SetChunkCacheRadius {
            radius: self.view_distance,
        })?;
        self.ensure_chunks(spawn_x, spawn_z)?;
        self.send_existing_drops()?;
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
            held: self.inventory.held(),
            offhand: self.inventory.offhand(),
            armor: [
                self.inventory.armor(0),
                self.inventory.armor(1),
                self.inventory.armor(2),
                self.inventory.armor(3),
            ],
        });
        self.send(&ClientboundPacket::PlayerInfoAdd {
            entries: vec![self.info_entry()],
        })?;
        if !others.is_empty() {
            let entries = others
                .iter()
                .map(|player| PlayerInfoEntry {
                    uuid: player.uuid,
                    name: player.name.clone(),
                    game_mode: 1,
                })
                .collect();
            self.send(&ClientboundPacket::PlayerInfoAdd { entries })?;
            for player in &others {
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
        }
        let subscription = self.subscription.unwrap_or(u64::MAX);
        let info = packet::encode_clientbound(
            &ClientboundPacket::PlayerInfoAdd {
                entries: vec![self.info_entry()],
            },
            self.encoder,
        )?;
        self.broadcaster
            .broadcast_except(subscription, frame::encode(&info));
        let entity = packet::encode_clientbound(
            &ClientboundPacket::AddPlayerEntity {
                entity_id: self.entity_id,
                uuid: self.uuid,
                x: spawn_x,
                y: spawn_y,
                z: spawn_z,
                yaw: spawn_yaw,
                pitch: spawn_pitch,
            },
            self.encoder,
        )?;
        self.broadcaster
            .broadcast_except(subscription, frame::encode(&entity));
        self.sent_x = spawn_x;
        self.sent_y = spawn_y;
        self.sent_z = spawn_z;
        self.sent_yaw = spawn_yaw;
        self.sent_pitch = spawn_pitch;
        self.sent_on_ground = true;
        self.sent_ready = true;
        self.sync_equipment()?;
        let text = format!("{} se unió al juego", self.player_name);
        self.broadcast_system(text)?;
        Ok(())
    }

    fn registry_index(&self, registry: &str, entry: &str) -> Result<i32, SessionError> {
        self.catalog
            .registries
            .iter()
            .find(|candidate| candidate.key == registry)
            .and_then(|candidate| candidate.entry_ids.iter().position(|id| id == entry))
            .map(|index| index as i32)
            .ok_or_else(|| SessionError::MissingRegistryEntry {
                registry: registry.to_owned(),
                entry: entry.to_owned(),
            })
    }

    fn keep_alive_if_due(&mut self) -> Result<(), SessionError> {
        if self.state != ProtocolState::Play || self.last_keep_alive.elapsed() < KEEP_ALIVE_INTERVAL
        {
            return Ok(());
        }
        self.keep_alive_id += 1;
        self.last_keep_alive = Instant::now();
        self.send(&ClientboundPacket::KeepAlive {
            id: self.keep_alive_id,
        })
    }

    fn send(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        self.transport.write_all(&frame::encode(&payload))?;
        Ok(())
    }
}
