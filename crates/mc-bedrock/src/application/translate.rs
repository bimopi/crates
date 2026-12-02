//! Traducción de un paquete a cada lado del puente.
//!
//! - `to_bedrock`: un paquete Java ya decodificado (id + cuerpo) hacia lotes Bedrock.
//! - `to_java`: un paquete Bedrock hacia uno o varios marcos Java sin comprimir.
//!
//! `PlayState` guarda la fase, la compresión Java, la identidad y posición del jugador, la
//! tabla de bloques y los paquetes que hay que esperar antes de mandar chunks.

use std::collections::BTreeMap;

use mc_network::adapters::offline_profiles::OfflineProfiles;
use mc_network::application::codec::frame;
use mc_network::application::codec::packet::decode_clientbound_id;
use mc_network::application::codec::position;
use mc_network::application::codec::reader::Reader;
use mc_network::domain::flat_world::BIOME_REGISTRY;
use mc_network::domain::game_version::GAME_VERSION_NAME;
use mc_network::domain::inventory::{
    HOTBAR_MENU_START, HOTBAR_SIZE, MENU_SLOTS, OFFHAND_MENU_SLOT,
};
use mc_network::domain::{BlockCoord, ClientboundPacket, ItemStack};
use mc_network::ports::ProfileResolver;
use mc_protocol_java::application::wire::{skip_network_nbt, Reader as JavaReader};

use crate::domain::biomes::BiomeMap;
use crate::domain::blocks::BlockMap;

use super::bytes::{put_string, put_var_u32};
use super::chests::{self, OpenChest};
use super::game::GamePacket;
use super::play::{self, StartInfo};
use super::remote_players::RemotePlayers;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Login,
    Configuration,
    Play,
}

/// Hasta dónde llegó el apretón de resource packs con el cliente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PackStage {
    /// Aún no salió `ResourcePacksInfo`.
    Idle,
    /// Esperando la respuesta del cliente a la oferta (sin packs que bajar).
    AwaitingDownload,
    /// Ya salió `ResourcePackStack`. Esperando que el cliente la confirme.
    AwaitingStack,
    /// El cliente confirmó la pila. Ya se puede mandar `StartGame`.
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateError {
    /// Un paquete Bedrock que la tabla no traduce todavía. El puente lo cuenta y sigue.
    Unsupported {
        id: u32,
    },
    Malformed,
}

/// Datos del servidor que el cliente 2225 necesita en `StartGame`.
#[derive(Debug, Clone)]
pub struct PlayConfig {
    pub seed: i64,
    pub level_name: String,
    pub difficulty: i32,
    pub view_distance: i32,
}

/// Estado del jugador a los dos lados del puente.
pub struct PlayState {
    pub phase: Phase,
    /// Compresión Java activa (la enciende `LoginCompression`).
    pub compression: bool,
    pub entity_id: i64,
    pub position: (f64, f64, f64),
    pub rotation: (f32, f32),
    pub time: i64,
    pub started: bool,
    spawn_announced: bool,
    spawn_chunk_queued: bool,
    local_initialized: bool,
    /// Ya llegó `PlayerPosition`: hay dónde aparecer.
    position_known: bool,
    pack_stage: PackStage,
    /// Paquetes Bedrock que hay que escribir porque los pidió un paquete del cliente
    /// (la pila de packs, o el mundo cuando el cliente termina esa pila).
    pub outbound: Vec<GamePacket>,
    /// Avisos para el registro (un paquete que el cliente rechazó, por ejemplo).
    pub notes: Vec<String>,
    pub client_info_sent: bool,
    pub sequence: i32,
    /// Modo Java: 0 supervivencia, 1 creativo, 2 aventura, 3 espectador.
    /// El `StartGame` de Bedrock no hereda el creativo que anuncia el login.
    game_mode: i32,
    pub(super) menu: [ItemStack; MENU_SLOTS],
    pub(super) inventory_known: bool,
    held_slot: i32,
    health: Option<f32>,
    /// Pila del cursor. Bedrock la mueve con `ItemStackRequest`; Java, con el clic.
    pub(super) carried: ItemStack,
    /// Cofre, barril o cofre doble abierto. La posición llega en el `BlockEvent` de la tapa.
    pub(super) open_chest: Option<OpenChest>,
    /// Siguiente id de pila que anuncia `ItemStackResponse` cuando el cliente no trae uno.
    pub(super) next_net_id: i32,
    /// Último bloque que el teléfono usó. Ahí está el cofre: el `BlockEvent` de la tapa
    /// no vuelve a quien la abrió.
    pub(super) last_block: Option<(i32, i32, i32)>,
    pending_chunks: Vec<((i32, i32), GamePacket)>,
    /// Paquetes Bedrock fuera de la tabla: id -> veces, para contarlos al desconectar.
    pub ignored: BTreeMap<u32, u32>,
    pub map: &'static BlockMap,
    /// Biomas del servidor, leídos del `RegistryData` de la configuración.
    pub biomes: BiomeMap,
    config: PlayConfig,
    remote_players: RemotePlayers,
}

impl PlayState {
    pub fn new(config: PlayConfig) -> Self {
        Self {
            phase: Phase::Login,
            compression: false,
            entity_id: 0,
            position: (0.0, 64.0, 0.0),
            rotation: (0.0, 0.0),
            time: 0,
            started: false,
            spawn_announced: false,
            spawn_chunk_queued: false,
            local_initialized: false,
            position_known: false,
            pack_stage: PackStage::Idle,
            outbound: Vec::new(),
            notes: Vec::new(),
            client_info_sent: false,
            sequence: 0,
            game_mode: 0,
            menu: [ItemStack::empty(); MENU_SLOTS],
            inventory_known: false,
            held_slot: 0,
            health: None,
            carried: ItemStack::empty(),
            open_chest: None,
            next_net_id: 1,
            last_block: None,
            pending_chunks: Vec::new(),
            ignored: BTreeMap::new(),
            map: BlockMap::shared(),
            biomes: BiomeMap::default(),
            config,
            remote_players: RemotePlayers::default(),
        }
    }

    /// `StartGame` cuando ya hay posición y el cliente confirmó la pila de packs.
    ///
    /// Antes van las estructuras y las formas de bloque: sin `JigsawStructureData`
    /// el cliente 26.x cierra al llegar `StartGame`. Después van los chunks que
    /// se guardaron y el `PlayStatus` de aparición.
    fn release_spawn(&mut self) -> Vec<GamePacket> {
        if self.started || self.pack_stage != PackStage::Ready || !self.position_known {
            return Vec::new();
        }
        self.started = true;
        let (x, y, z) = self.position;
        let (yaw, pitch) = self.rotation;
        let spawn = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let info = StartInfo {
            entity_id: self.entity_id,
            game_mode: play::bedrock_game_mode(self.game_mode),
            x,
            y,
            z,
            yaw,
            pitch,
            seed: self.config.seed,
            level_name: self.config.level_name.clone(),
            difficulty: self.config.difficulty,
            spawn,
            time: self.time,
            view_distance: self.config.view_distance,
        };
        let radius = self.config.view_distance.clamp(2, 32) as u32 * 16;
        self.notes.push(format!(
            "Bedrock: StartGame en {spawn:?}, radio {radius} bloques, {} chunks en cola",
            self.pending_chunks.len()
        ));
        let mut out = vec![
            play::jigsaw_structure_data(),
            play::voxel_shapes(),
            play::start_game(&info),
            play::item_registry(),
            play::network_chunk_publisher_update(spawn, radius),
        ];
        // El inventario y la vida solo si ya llegaron: si no, el último paquete de esta
        // salida sigue siendo el radio de chunks (la prueba del apretón de packs lo exige).
        out.extend(self.inventory_packets());
        if let Some(health) = self.health {
            out.push(play::set_health(health.round() as i32));
        }
        out.push(play::chunk_radius_updated(self.config.view_distance));
        let center = self.spawn_chunk();
        let queued: Vec<_> = self
            .pending_chunks
            .iter()
            .map(|(coord, _)| *coord)
            .collect();
        self.spawn_chunk_queued = queued.contains(&center);
        if !self.spawn_chunk_queued {
            self.notes.push(format!(
                "Bedrock: esperando chunk {center:?}; en cola: {queued:?}"
            ));
        }
        for (chunk, packet) in self.pending_chunks.drain(..) {
            out.push(packet);
            self.remote_players.chunk_sent(chunk, &mut out);
        }
        self.announce_spawn(&mut out);
        out
    }

    fn spawn_chunk(&self) -> (i32, i32) {
        let (x, _, z) = self.position;
        (
            (x.floor() as i32).div_euclid(16),
            (z.floor() as i32).div_euclid(16),
        )
    }

    fn announce_spawn(&mut self, out: &mut Vec<GamePacket>) {
        if self.spawn_chunk_queued && !self.spawn_announced {
            self.spawn_announced = true;
            self.notes
                .push("Bedrock: chunk de aparición encolado; enviando PlayerSpawn".to_owned());
            out.push(play::player_spawn());
            if self.local_initialized {
                self.remote_players.start(out);
            }
        }
    }

    pub(super) fn inventory_packets(&self) -> Vec<GamePacket> {
        if !self.started || !self.inventory_known {
            return Vec::new();
        }
        let mut main = [ItemStack::empty(); HOTBAR_SIZE + (HOTBAR_MENU_START - 9)];
        for index in 0..HOTBAR_SIZE {
            main[index] = self.menu[HOTBAR_MENU_START + index];
        }
        for index in 9..HOTBAR_MENU_START {
            main[index] = self.menu[index];
        }
        // La armadura de Bedrock es cabeza, pecho, piernas, pies y una ranura vacía.
        let armor = [
            self.menu[5],
            self.menu[6],
            self.menu[7],
            self.menu[8],
            ItemStack::empty(),
        ];
        let mut out = vec![
            play::inventory_content(0, &main, self.map),
            play::inventory_content(120, &armor, self.map),
            play::inventory_content(119, &[self.menu[OFFHAND_MENU_SLOT]], self.map),
        ];
        out.extend(self.hotbar_packets());
        out
    }

    fn hotbar_packets(&self) -> Vec<GamePacket> {
        let slot = self.held_slot.clamp(0, (HOTBAR_SIZE - 1) as i32);
        let stack = self.menu[HOTBAR_MENU_START + slot as usize];
        let slot = slot as u8;
        vec![
            play::player_hotbar(u32::from(slot)),
            play::mob_equipment(self.entity_id as u64, stack, slot, slot, self.map),
        ]
    }

    fn store_menu(&mut self, slots: &[ItemStack]) -> Vec<GamePacket> {
        for (index, stack) in slots.iter().enumerate().take(MENU_SLOTS) {
            self.menu[index] = *stack;
        }
        self.inventory_known = true;
        self.inventory_packets()
    }

    fn store_menu_slot(&mut self, slot: i16, stack: ItemStack) -> Vec<GamePacket> {
        if let Ok(index) = usize::try_from(slot) {
            if index < MENU_SLOTS {
                self.menu[index] = stack;
                self.inventory_known = true;
            }
        }
        self.inventory_packets()
    }

    fn store_held(&mut self, slot: i32) -> Vec<GamePacket> {
        self.held_slot = slot.clamp(0, (HOTBAR_SIZE - 1) as i32);
        if self.started && self.inventory_known {
            self.hotbar_packets()
        } else {
            Vec::new()
        }
    }

    fn store_health(&mut self, health: f32) -> Vec<GamePacket> {
        self.health = Some(health);
        if self.started {
            vec![play::set_health(health.round() as i32)]
        } else {
            Vec::new()
        }
    }

    fn store_game_mode(&mut self, java_mode: i32) -> Vec<GamePacket> {
        self.game_mode = java_mode;
        if self.started {
            vec![play::set_player_game_type(play::bedrock_game_mode(
                java_mode,
            ))]
        } else {
            Vec::new()
        }
    }
}

/// Un paquete Java decodificado (id VarInt + cuerpo) hacia lotes Bedrock sin `0xFE`.
pub fn to_bedrock(
    java_id: i32,
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<GamePacket>, TranslateError> {
    match state.phase {
        Phase::Login => {
            // 0x03 LoginCompression enciende la compresión Java; 0x02 LoginFinished pasa a
            // configuración. Los demás no se reenvían.
            match java_id {
                0x03 => state.compression = true,
                0x02 => state.phase = Phase::Configuration,
                _ => {}
            }
            Ok(Vec::new())
        }
        Phase::Configuration => {
            // 0x03 FinishConfiguration: solo la oferta de packs. La pila y `StartGame`
            // esperan a las dos respuestas del cliente (ids 2 y 3 del paquete 8).
            if java_id == 0x03 {
                state.phase = Phase::Play;
                state.pack_stage = PackStage::AwaitingDownload;
                return Ok(vec![play::resource_packs_info()]);
            }
            // 0x07 RegistryData: los biomas, en el orden que luego usan los chunks.
            if java_id == 0x07 {
                biome_registry(body, state)?;
            }
            Ok(Vec::new())
        }
        Phase::Play => {
            if let Some(packets) = chests::from_java(java_id, body, state)? {
                return Ok(packets);
            }
            if java_id == 0x47 {
                return state.remote_players.info(body);
            }
            // SystemChat de nuestra sesión Java: componente NBT de texto plano.
            if java_id == 0x7c {
                let mut reader = Reader::new(body);
                let malformed = |_| TranslateError::Malformed;
                if reader.read_bytes(8).map_err(malformed)? != b"\x0a\x08\x00\x04text" {
                    return Err(TranslateError::Malformed);
                }
                let len = usize::from(reader.read_u16().map_err(malformed)?);
                let text = std::str::from_utf8(reader.read_bytes(len).map_err(malformed)?)
                    .map_err(|_| TranslateError::Malformed)?;
                return Ok(if state.started && !text.is_empty() {
                    vec![play::raw_text(text)]
                } else {
                    Vec::new()
                });
            }
            let packet = decode_clientbound_id(java_id, &mut Reader::new(body))
                .map_err(|_| TranslateError::Malformed)?;
            let Some(packet) = packet else {
                return Ok(Vec::new());
            };
            match packet {
                ClientboundPacket::PlayLogin { entity_id, .. } => {
                    // `StartGame` sale al llegar la posición: `PlayLogin` trae el id y la
                    // posición de `PlayerPosition` llega justo después.
                    state.entity_id = i64::from(entity_id);
                    Ok(Vec::new())
                }
                ClientboundPacket::PlayerPosition {
                    x,
                    y,
                    z,
                    yaw,
                    pitch,
                    ..
                } => {
                    let same_position = state.position_known && state.position == (x, y, z);
                    let unchanged = same_position && state.rotation == (yaw, pitch);
                    state.position = (x, y, z);
                    state.rotation = (yaw, pitch);
                    state.position_known = true;
                    if state.started {
                        if unchanged {
                            return Ok(Vec::new());
                        }
                        Ok(vec![play::move_player(
                            state.entity_id,
                            (x, y, z),
                            (yaw, pitch, yaw),
                            if same_position { 3 } else { 2 }, // rotación o teletransporte
                            true,
                        )])
                    } else {
                        Ok(state.release_spawn())
                    }
                }
                ClientboundPacket::LevelChunkWithLight {
                    x,
                    z,
                    biomes,
                    block_states,
                    ..
                } => {
                    let biome = state.biomes.bedrock_id(biomes[0]);
                    let packet = play::level_chunk(x, z, &block_states, biome, state.map);
                    if state.started {
                        state.spawn_chunk_queued |= (x, z) == state.spawn_chunk();
                        let mut out = vec![packet];
                        state.remote_players.chunk_sent((x, z), &mut out);
                        state.announce_spawn(&mut out);
                        Ok(out)
                    } else {
                        state.pending_chunks.push(((x, z), packet));
                        Ok(Vec::new())
                    }
                }
                ClientboundPacket::ForgetLevelChunk { x, z } => {
                    state.pending_chunks.retain(|(chunk, _)| *chunk != (x, z));
                    Ok(state.remote_players.forget_chunk((x, z)))
                }
                ClientboundPacket::BlockUpdate {
                    position,
                    state: block,
                } => {
                    let runtime = crate::domain::blocks::runtime_id(block, state.map);
                    Ok(vec![play::update_block(
                        (position.x, position.y, position.z),
                        runtime,
                    )])
                }
                ClientboundPacket::SetChunkCacheCenter { x, z } if state.started => {
                    let y = state.position.1.floor() as i32;
                    let radius = state.config.view_distance.clamp(2, 32) as u32 * 16;
                    Ok(vec![play::network_chunk_publisher_update(
                        (x * 16 + 8, y, z * 16 + 8),
                        radius,
                    )])
                }
                ClientboundPacket::SetTime { total_ticks } => {
                    state.time = total_ticks;
                    if state.started {
                        Ok(vec![play::set_time(total_ticks)])
                    } else {
                        Ok(Vec::new())
                    }
                }
                ClientboundPacket::SetContainerContent { slots, .. } => {
                    Ok(state.store_menu(&slots))
                }
                ClientboundPacket::SetContainerSlot { slot, item, .. } => {
                    Ok(state.store_menu_slot(slot, item))
                }
                ClientboundPacket::SetHeldSlot { slot } => Ok(state.store_held(slot)),
                ClientboundPacket::SetHealth { health, .. } => Ok(state.store_health(health)),
                ClientboundPacket::GameEvent { event, param } if event == 3 => {
                    Ok(state.store_game_mode(param as i32))
                }
                other => Ok(state.remote_players.update(other, state.entity_id)),
            }
        }
    }
}

/// Un paquete Bedrock (id de 10 bits + cuerpo) hacia uno o varios marcos Java sin comprimir.
pub fn to_java(packet: &GamePacket, state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    let payload = match packet.id {
        play::ids::PLAYER_AUTH_INPUT => player_auth_input(&packet.body, state),
        play::ids::PLAYER_ACTION => player_action(&packet.body, state),
        play::ids::INVENTORY_TRANSACTION => inventory_transaction(&packet.body, state),
        play::ids::MOB_EQUIPMENT => mob_equipment(&packet.body, state),
        play::ids::ITEM_STACK_REQUEST => chests::item_stack_request(&packet.body, state),
        play::ids::CONTAINER_CLOSE => chests::container_close(&packet.body, state),
        play::ids::TEXT => text(&packet.body),
        play::ids::COMMAND_REQUEST => command_request(&packet.body),
        play::ids::REQUEST_CHUNK_RADIUS => request_chunk_radius(&packet.body, state),
        play::ids::RESOURCE_PACK_CLIENT_RESPONSE => {
            resource_pack_response(&packet.body, state)?;
            Ok(Vec::new())
        }
        play::ids::CLIENT_CACHE_STATUS | play::ids::LOADING_SCREEN => Ok(Vec::new()),
        // InteractUpdate solo informa qué actor está mirando el cliente; no es un clic.
        play::ids::INTERACT if packet.body.first() == Some(&4) => Ok(Vec::new()),
        play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED => {
            let id = read_var_u64(&mut Reader::new(&packet.body))?;
            if state.started && id == state.entity_id as u64 && !state.local_initialized {
                state.local_initialized = true;
                state
                    .notes
                    .push("Bedrock: el cliente confirmó la inicialización local".to_owned());
                if state.spawn_announced {
                    state.remote_players.start(&mut state.outbound);
                }
            }
            Ok(Vec::new())
        }
        play::ids::PACKET_VIOLATION_WARNING => {
            state.notes.push(packet_violation(&packet.body));
            Ok(Vec::new())
        }
        _ => return Err(TranslateError::Unsupported { id: packet.id }),
    }?;
    Ok(payload
        .into_iter()
        .map(|payload| frame::encode(&payload))
        .collect())
}

/// `PlayerAuthInput` -> `MovePlayer` con posición, rotación y `on_ground`.
fn player_auth_input(body: &[u8], state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    if body.len() < 20 {
        return Err(TranslateError::Malformed);
    }
    // En Bedrock la rotación es `Vec2 { x: pitch, y: yaw }`.
    let pitch = f32_le(body, 0)?;
    let yaw = f32_le(body, 4)?;
    let x = f64::from(f32_le(body, 8)?);
    let y = f64::from(f32_le(body, 12)?) - play::PLAYER_POSITION_OFFSET;
    let z = f64::from(f32_le(body, 16)?);
    if !(x.is_finite() && y.is_finite() && z.is_finite() && yaw.is_finite() && pitch.is_finite()) {
        return Err(TranslateError::Malformed);
    }
    if state.spawn_announced {
        state.position = (x, y, z);
        state.rotation = (yaw, pitch);
    }
    Ok(vec![move_player_frame(x, y, z, yaw, pitch, true)])
}

/// `PlayerAction` -> `PlayerAction`: romper empieza, cancela o para.
fn player_action(body: &[u8], state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let _runtime = read_var_u64(&mut reader)?;
    let action = read_zigzag(&mut reader)?;
    let x = read_zigzag(&mut reader)?;
    let y = read_zigzag(&mut reader)?;
    let z = read_zigzag(&mut reader)?;
    let _result = (
        read_zigzag(&mut reader)?,
        read_zigzag(&mut reader)?,
        read_zigzag(&mut reader)?,
    );
    let _face = read_zigzag(&mut reader)?;
    // Bedrock `PlayerActionType` (con signo): 1 empezar, 2 cancelar, 3 parar, 14 romper en
    // creativo. Java 26.3: 0 empezar, 2 cancelar, 3 parar. Los de progreso (19, 27, 28) no
    // hacen falta: la sesión mide el tiempo desde el 0 y rompe al parar.
    let java_action = match action {
        1 | 14 => 0,
        2 => 2,
        3 => 3,
        19 | 27 | 28 => return Ok(Vec::new()),
        _ => {
            return Err(TranslateError::Unsupported {
                id: play::ids::PLAYER_ACTION,
            })
        }
    };
    state.sequence = state.sequence.wrapping_add(1);
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x29); // ServerboundPlayerActionPacket
    put_var_u32(&mut payload, java_action);
    payload.extend_from_slice(&position::pack(BlockCoord::new(x, y, z)).to_be_bytes());
    payload.push(0); // dirección abajo
    put_var_u32(&mut payload, state.sequence as u32);
    Ok(vec![payload])
}

/// `InventoryTransaction` de colocar un bloque -> `UseItemOn` con posición, cara y `hit_y`.
///
/// El orden de campos sale del esquema público (valentine_gen de `work/axolotl-upstream`,
/// protocolo 1.26.51, misma tanda de paquetes): `legacy_request_id`, la lista opcional de
/// slots, el discriminante y, para `ItemUseInventoryTransaction`, las acciones, el tipo de
/// acción, la posición de bloque, la cara, la ranura, la mano, el objeto, las posiciones y
/// el bloque destino. Solo se traduce el clic sobre bloque (`action_type` 0): el resto
/// (soltar, usar sobre entidad) se cuenta como no soportado.
fn inventory_transaction(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<Vec<u8>>, TranslateError> {
    let unsupported = || TranslateError::Unsupported {
        id: play::ids::INVENTORY_TRANSACTION,
    };
    let mut reader = Reader::new(body);
    let _legacy_request_id = read_zigzag(&mut reader)?;
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        let count = read_var_u64(&mut reader)? as usize;
        for _ in 0..count {
            skip_legacy_set_slot(&mut reader)?;
        }
    }
    // 2 = usar sobre un bloque. 3 = usar sobre un actor (el golpe).
    match read_var_u64(&mut reader)? {
        2 => {}
        3 => return use_on_actor(&mut reader),
        _ => return Err(unsupported()),
    }
    let actions = read_var_u64(&mut reader)? as usize;
    for _ in 0..actions {
        skip_inventory_action(&mut reader)?;
    }
    let action_type = read_var_u64(&mut reader)?;
    let _trigger_type = read_var_u64(&mut reader)?;
    let x = read_zigzag(&mut reader)?;
    let y = read_zigzag(&mut reader)?;
    let z = read_zigzag(&mut reader)?;
    let face = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let _slot = read_zigzag(&mut reader)?;
    let _hand = read_var_u64(&mut reader)?;
    skip_item(&mut reader)?;
    let _from_position = read_vec3(&mut reader)?;
    let click_position = read_vec3(&mut reader)?;
    if action_type != 0 || face > 5 {
        return Err(unsupported());
    }
    state.last_block = Some((x, y, z));
    // `hit_y` de Java es la altura del clic dentro del bloque clicado (0..1).
    let hit_y = (click_position.1 - y as f32).clamp(0.0, 1.0);
    state.sequence = state.sequence.wrapping_add(1);
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x42); // ServerboundUseItemOnPacket
    put_var_u32(&mut payload, 0); // mano principal
    payload.extend_from_slice(&position::pack(BlockCoord::new(x, y, z)).to_be_bytes());
    put_var_u32(&mut payload, u32::from(face));
    payload.extend_from_slice(&0.5f32.to_be_bytes()); // click_x
    payload.extend_from_slice(&hit_y.to_be_bytes());
    payload.extend_from_slice(&0.5f32.to_be_bytes()); // click_z
    payload.push(1); // dentro del bloque
    payload.push(0); // sin borde del mundo
    put_var_u32(&mut payload, state.sequence as u32);
    Ok(vec![payload])
}

/// `ItemUseOnActor` con acción Attack (1) -> `ServerboundAttackPacket`.
/// El runtime id es el mismo id de entidad que anunció `AddActor`.
fn use_on_actor(reader: &mut Reader<'_>) -> Result<Vec<Vec<u8>>, TranslateError> {
    let actions = read_var_u64(reader)? as usize;
    for _ in 0..actions {
        skip_inventory_action(reader)?;
    }
    let runtime = read_var_u64(reader)?;
    let action = read_zigzag(reader)?;
    if action != 1 {
        return Err(TranslateError::Unsupported {
            id: play::ids::INVENTORY_TRANSACTION,
        });
    }
    let entity_id = i32::try_from(runtime).map_err(|_| TranslateError::Malformed)?;
    let mut payload = Vec::new();
    mc_network::application::codec::varint::write(&mut payload, 0x01);
    mc_network::application::codec::varint::write(&mut payload, entity_id);
    Ok(vec![payload])
}

/// `InventorySource` (tipo, contenedor y banderas opcionales) + ranura + dos objetos.
fn skip_inventory_action(reader: &mut Reader<'_>) -> Result<(), TranslateError> {
    let _source_type = read_var_u64(reader)?;
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        reader.skip(1).map_err(|_| TranslateError::Malformed)?; // container id (i8)
    }
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        read_var_u64(reader)?; // bit flags (enum)
    }
    let _slot = read_var_u64(reader)?;
    skip_item(reader)?;
    skip_item(reader)?;
    Ok(())
}

/// `MobEquipment` de la ventana 0 elige la ranura de la barra. En creativo, además,
/// deja ese objeto en la mano Java: sin pila, colocar no hace nada.
fn mob_equipment(body: &[u8], state: &mut PlayState) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let _runtime = read_var_u64(&mut reader)?;
    let (network_id, count) = read_item_id(&mut reader)?;
    let slot = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let selected = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let container = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    if container != 0 {
        return Err(TranslateError::Unsupported {
            id: play::ids::MOB_EQUIPMENT,
        });
    }
    let selected = i16::from(selected.min(8));
    let mut frames = Vec::new();
    if state.game_mode == 1 && count > 0 {
        if let Some(java_id) = crate::domain::items::java_id(network_id) {
            let stack = ItemStack::new(java_id, i32::from(count));
            let mut creative = Vec::new();
            put_var_u32(&mut creative, 0x39);
            creative.extend_from_slice(&(HOTBAR_MENU_START as i16 + selected).to_be_bytes());
            mc_network::application::codec::item::write(&mut creative, stack);
            frames.push(creative);
        }
    }
    let mut carried = Vec::new();
    put_var_u32(&mut carried, 0x36);
    carried.extend_from_slice(&selected.to_be_bytes());
    frames.push(carried);
    let _slot = slot;
    Ok(frames)
}

/// Id y cantidad de un descriptor de objeto; el resto se salta igual que `skip_item`.
fn read_item_id(reader: &mut Reader<'_>) -> Result<(i16, u16), TranslateError> {
    let id_bytes = reader
        .read_bytes(2)
        .map_err(|_| TranslateError::Malformed)?;
    let count_bytes = reader
        .read_bytes(2)
        .map_err(|_| TranslateError::Malformed)?;
    let id = i16::from_le_bytes([id_bytes[0], id_bytes[1]]);
    let count = u16::from_le_bytes([count_bytes[0], count_bytes[1]]);
    read_var_u64(reader)?;
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        read_var_u64(reader)?;
    }
    read_var_u64(reader)?;
    let length = read_var_u64(reader)? as usize;
    reader.skip(length).map_err(|_| TranslateError::Malformed)?;
    Ok((id, count))
}

/// `NetworkItemStackDescriptorSerializedData`: id, pila, daño, id de red opcional,
/// bloque y los datos serializados (longitud VarInt y bytes).
fn skip_item(reader: &mut Reader<'_>) -> Result<(), TranslateError> {
    reader.skip(4).map_err(|_| TranslateError::Malformed)?; // id i16 + pila u16
    read_var_u64(reader)?; // aux_value
    if reader.read_u8().map_err(|_| TranslateError::Malformed)? != 0 {
        read_var_u64(reader)?; // net_id (ZigZag32)
    }
    read_var_u64(reader)?; // block_runtime_id
    let length = read_var_u64(reader)? as usize;
    reader.skip(length).map_err(|_| TranslateError::Malformed)?;
    Ok(())
}

/// `LegacySetSlot`: contenedor y la lista de ranuras como bloque de bytes con longitud.
fn skip_legacy_set_slot(reader: &mut Reader<'_>) -> Result<(), TranslateError> {
    let _container = read_var_u64(reader)?;
    let length = read_var_u64(reader)? as usize;
    reader.skip(length).map_err(|_| TranslateError::Malformed)?;
    Ok(())
}

fn read_vec3(reader: &mut Reader<'_>) -> Result<(f32, f32, f32), TranslateError> {
    Ok((
        read_f32_le(reader)?,
        read_f32_le(reader)?,
        read_f32_le(reader)?,
    ))
}

/// Un `f32` de Bedrock (little-endian); el `Reader` de Java es big-endian.
fn read_f32_le(reader: &mut Reader<'_>) -> Result<f32, TranslateError> {
    let bytes = reader
        .read_bytes(4)
        .map_err(|_| TranslateError::Malformed)?;
    Ok(f32::from_le_bytes(bytes.try_into().unwrap()))
}

/// `Text` de chat -> `Chat`.
fn text(body: &[u8]) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let _localize = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    // `TextData` es una unión: 0 solo mensaje, 1 autor y mensaje, 2 mensaje y parámetros.
    let variant = read_var_u64(&mut reader)?;
    let _message_type = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
    let message = match variant {
        0 => reader
            .read_string(65_536)
            .map_err(|_| TranslateError::Malformed)?,
        1 => {
            reader
                .read_string(256)
                .map_err(|_| TranslateError::Malformed)?;
            reader
                .read_string(65_536)
                .map_err(|_| TranslateError::Malformed)?
        }
        2 => reader
            .read_string(65_536)
            .map_err(|_| TranslateError::Malformed)?,
        _ => {
            return Err(TranslateError::Unsupported {
                id: play::ids::TEXT,
            })
        }
    };
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x09); // ServerboundChatPacket
    put_string(&mut payload, &message);
    Ok(vec![payload])
}

/// `CommandRequest` -> `ChatCommand` sin la barra.
fn command_request(body: &[u8]) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let command = reader
        .read_string(1000)
        .map_err(|_| TranslateError::Malformed)?;
    let command = command.strip_prefix('/').unwrap_or(&command).to_owned();
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x07); // ServerboundChatCommandPacket
    put_string(&mut payload, &command);
    Ok(vec![payload])
}

/// `ResourcePackClientResponse`: 2 (o cancelar, no hay packs) manda la pila;
/// 3, con la pila ya mandada, suelta `StartGame` si la posición ya llegó.
fn resource_pack_response(body: &[u8], state: &mut PlayState) -> Result<(), TranslateError> {
    let mut reader = Reader::new(body);
    let status = read_var_u64(&mut reader)?;
    match (state.pack_stage, status) {
        (PackStage::AwaitingDownload, 0 | 2) => {
            state.pack_stage = PackStage::AwaitingStack;
            state.outbound.push(play::resource_pack_stack());
        }
        (PackStage::AwaitingStack, 3) => {
            state.pack_stage = PackStage::Ready;
            let spawn = state.release_spawn();
            state.outbound.extend(spawn);
        }
        _ => {}
    }
    Ok(())
}

/// `RegistryData` de la configuración: solo el registro de biomas. Guarda su orden, que es
/// el que usan los ids de bioma de los chunks.
fn biome_registry(body: &[u8], state: &mut PlayState) -> Result<(), TranslateError> {
    let mut reader = JavaReader::new(body);
    let registry = reader.string().map_err(|_| TranslateError::Malformed)?;
    if registry != BIOME_REGISTRY {
        return Ok(());
    }
    let count = reader.length().map_err(|_| TranslateError::Malformed)?;
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        names.push(reader.string().map_err(|_| TranslateError::Malformed)?);
        if reader.bool().map_err(|_| TranslateError::Malformed)? {
            skip_network_nbt(&mut reader).map_err(|_| TranslateError::Malformed)?;
        }
    }
    state.biomes = BiomeMap::from_registry(&names);
    for name in state.biomes.unknown() {
        state
            .notes
            .push(format!("traducción: bioma sin id de Bedrock: {name}"));
    }
    Ok(())
}

/// `PacketViolationWarning`: tipo, gravedad, id del paquete y el texto.
fn packet_violation(body: &[u8]) -> String {
    let mut reader = Reader::new(body);
    let kind = read_zigzag(&mut reader).unwrap_or(-1);
    let severity = read_zigzag(&mut reader).unwrap_or(-1);
    let packet_id = read_zigzag(&mut reader).unwrap_or(-1);
    let context = reader
        .read_string(4096)
        .unwrap_or_else(|_| "(sin texto)".to_owned());
    format!(
        "traducción: el cliente rechazó el paquete {packet_id} (tipo {kind}, gravedad {severity}): {context}"
    )
}

/// `RequestChunkRadius` -> `ClientInformation` una sola vez, y el radio que el cliente pidió.
fn request_chunk_radius(
    body: &[u8],
    state: &mut PlayState,
) -> Result<Vec<Vec<u8>>, TranslateError> {
    let mut reader = Reader::new(body);
    let radius = read_zigzag(&mut reader)?;
    let radius = radius.clamp(2, state.config.view_distance.clamp(2, 32));
    state.outbound.push(play::chunk_radius_updated(radius));
    if state.client_info_sent {
        return Ok(Vec::new());
    }
    state.client_info_sent = true;
    let distance = radius as u8;
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x0e); // ServerboundClientInformationPacket (Play)
    put_string(&mut payload, "en_us");
    payload.push(distance);
    Ok(vec![payload])
}

/// Los seis paquetes del login Java inventado, como cuerpos (id + datos) en orden. El
/// puente los enmarca; los dos primeros van sin comprimir y el resto comprimidos.
pub fn login_payloads(name: &str, view_distance: i32) -> Vec<Vec<u8>> {
    let profile = OfflineProfiles.offline_profile(name);
    let mut payloads = Vec::new();

    // 1. Intention: protocolo 777, intención de jugar.
    let mut intention = Vec::new();
    put_var_u32(&mut intention, 0x00);
    put_var_u32(
        &mut intention,
        mc_network::domain::game_version::PROTOCOL_VERSION as u32,
    );
    put_string(&mut intention, "Crate");
    intention.extend_from_slice(&19132u16.to_be_bytes());
    put_var_u32(&mut intention, 2); // login
    payloads.push(intention);

    // 2. LoginHello con el nombre y un UUID estable (el del modo offline de vanilla).
    let mut hello = Vec::new();
    put_var_u32(&mut hello, 0x00);
    put_string(&mut hello, name);
    hello.extend_from_slice(&profile.id.to_be_bytes());
    payloads.push(hello);

    // 3. LoginAcknowledged.
    let mut acknowledged = Vec::new();
    put_var_u32(&mut acknowledged, 0x03);
    payloads.push(acknowledged);

    // 4. ConfigSelectKnownPacks con el pack vanilla core que acepta la sesión.
    let mut packs = Vec::new();
    put_var_u32(&mut packs, 0x07);
    put_var_u32(&mut packs, 1);
    put_string(&mut packs, "minecraft");
    put_string(&mut packs, "core");
    put_string(&mut packs, GAME_VERSION_NAME);
    payloads.push(packs);

    // 5. ConfigFinish.
    let mut finish = Vec::new();
    put_var_u32(&mut finish, 0x03);
    payloads.push(finish);

    // 6. ClientInformation con la distancia de visión del cliente.
    let mut info = Vec::new();
    put_var_u32(&mut info, 0x0e);
    put_string(&mut info, "en_us");
    info.push(view_distance.clamp(2, 32) as u8);
    payloads.push(info);

    payloads
}

/// Cuerpo de `ServerboundMovePlayerPacket` con posición, rotación y `on_ground`.
fn move_player_frame(x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool) -> Vec<u8> {
    let mut payload = Vec::new();
    put_var_u32(&mut payload, 0x1f); // posición + rotación
    payload.extend_from_slice(&x.to_be_bytes());
    payload.extend_from_slice(&y.to_be_bytes());
    payload.extend_from_slice(&z.to_be_bytes());
    payload.extend_from_slice(&yaw.to_be_bytes());
    payload.extend_from_slice(&pitch.to_be_bytes());
    payload.push(u8::from(on_ground));
    payload
}

fn f32_le(body: &[u8], offset: usize) -> Result<f32, TranslateError> {
    let bytes = body
        .get(offset..offset + 4)
        .ok_or(TranslateError::Malformed)?;
    Ok(f32::from_le_bytes(bytes.try_into().unwrap()))
}

pub(super) fn read_var_u64(reader: &mut Reader<'_>) -> Result<u64, TranslateError> {
    let mut value = 0u64;
    for shift in 0..10 {
        let byte = reader.read_u8().map_err(|_| TranslateError::Malformed)?;
        value |= u64::from(byte & 0x7f) << (shift * 7);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(TranslateError::Malformed)
}

/// VarInt con signo (zigzag).
pub(super) fn read_zigzag(reader: &mut Reader<'_>) -> Result<i32, TranslateError> {
    let value = read_var_u64(reader)? as u32;
    Ok(((value >> 1) as i32) ^ -((value & 1) as i32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_network::application::codec::packet::encode_clientbound;
    use mc_network::domain::server_packets::{info_actions, PlayerInfoUpdate, ServerPacket};
    use mc_network::domain::Uuid;
    use mc_network::ports::JsonEncoder;

    struct Enc;

    impl JsonEncoder for Enc {
        fn status(&self, _: &mc_network::domain::ServerStatus) -> String {
            String::new()
        }

        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    fn translate_clientbound(state: &mut PlayState, packet: ClientboundPacket) -> Vec<GamePacket> {
        let payload = encode_clientbound(&packet, &Enc).unwrap();
        let (id, size) = mc_network::application::codec::varint::read(&payload)
            .unwrap()
            .unwrap();
        to_bedrock(id, &payload[size..], state).unwrap()
    }

    fn player_info(uuid: Uuid, name: &str) -> ClientboundPacket {
        ClientboundPacket::Server(ServerPacket::PlayerInfoUpdate {
            actions: info_actions::ADD_PLAYER
                | info_actions::UPDATE_GAME_MODE
                | info_actions::UPDATE_LISTED
                | info_actions::UPDATE_LATENCY,
            entries: vec![PlayerInfoUpdate {
                uuid,
                name: name.to_owned(),
                game_mode: 1,
                listed: true,
                latency: 8,
                display_name: None,
            }],
        })
    }

    fn player_entity(entity_id: i32, uuid: Uuid) -> ClientboundPacket {
        ClientboundPacket::AddPlayerEntity {
            entity_id,
            uuid,
            x: -1.25,
            y: 64.0,
            z: 2.0,
            yaw: 90.0,
            pitch: -45.0,
        }
    }

    fn send_chunk(state: &mut PlayState, x: i32, z: i32) -> Vec<GamePacket> {
        use mc_network::domain::light::ChunkLight;

        translate_clientbound(
            state,
            ClientboundPacket::LevelChunkWithLight {
                x,
                z,
                biomes: [1; 16],
                block_states: vec![0; 24 * 4096],
                light: ChunkLight {
                    sky: vec![[0; 2048]; 26],
                    block: vec![[0; 2048]; 26],
                },
            },
        )
    }

    #[test]
    fn al_entrar_bedrock_recibe_los_jugadores_existentes_despues_de_player_spawn() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        let uuid = Uuid::from_u128(0x01020304050607081112131415161718);
        assert!(translate_clientbound(&mut state, player_info(uuid, "Java")).is_empty());
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
        assert!(translate_clientbound(
            &mut state,
            ClientboundPacket::MoveEntityPos {
                entity_id: 7,
                delta: (-4096, 0, 0),
                on_ground: true,
            }
        )
        .is_empty());
        // Otro jugador entra y sale mientras el cliente todavía está cargando.
        let gone = Uuid::from_u128(8);
        translate_clientbound(&mut state, player_info(gone, "Gone"));
        translate_clientbound(&mut state, player_entity(8, gone));
        translate_clientbound(
            &mut state,
            ClientboundPacket::RemoveEntities { ids: vec![8] },
        );

        let mut out = Vec::new();
        state.remote_players.chunk_sent((-1, 0), &mut out);
        state.spawn_chunk_queued = true;
        state.announce_spawn(&mut out);
        assert_eq!(
            out.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAY_STATUS]
        );
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        let out = std::mem::take(&mut state.outbound);
        assert_eq!(
            out.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAYER_LIST, play::ids::ADD_PLAYER]
        );
        let wire_uuid = [8, 7, 6, 5, 4, 3, 2, 1, 24, 23, 22, 21, 20, 19, 18, 17];
        assert_eq!(&out[0].body[3..19], &wire_uuid);
        let add = &out[1].body;
        assert_eq!(&add[..16], &wire_uuid);
        assert_eq!(&add[16..23], b"\x04Java\x07\x00");
        assert_eq!(f32_le(add, 23).unwrap(), -2.25);
        assert_eq!(f32_le(add, 27).unwrap(), 64.0); // AddPlayer usa los pies
        assert_eq!(f32_le(add, 47).unwrap(), -45.0);
        assert_eq!(f32_le(add, 51).unwrap(), 90.0);
        assert_eq!(add[67], 2); // creativo en ZigZag
        assert_eq!(&add[add.len() - 4..], &(-1i32).to_le_bytes());
        assert_eq!(&out[0].body[28..32], &(-1i32).to_le_bytes());
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
    }

    #[test]
    fn un_java_que_entra_despues_se_mueve_y_desaparece_en_bedrock() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        state.spawn_chunk_queued = true;
        state.remote_players.chunk_sent((-1, 0), &mut Vec::new());
        state.announce_spawn(&mut Vec::new());
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        let uuid = Uuid::from_u128(7);
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
        let added = translate_clientbound(&mut state, player_info(uuid, "Java"));
        assert_eq!(
            added.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAYER_LIST, play::ids::ADD_PLAYER]
        );
        let movement = translate_clientbound(
            &mut state,
            ClientboundPacket::MoveEntityPosRot {
                entity_id: 7,
                delta: (4096, 0, 0),
                yaw: -90.0,
                pitch: 0.0,
                on_ground: false,
            },
        );
        assert_eq!(movement[0].id, play::ids::MOVE_PLAYER);
        let body = &movement[0].body;
        assert_eq!(body[0], 7);
        assert_eq!(f32_le(body, 1).unwrap(), -0.25);
        assert_eq!(
            f32_le(body, 5).unwrap(),
            (64.0 + play::PLAYER_POSITION_OFFSET) as f32
        );
        assert_eq!(f32_le(body, 17).unwrap(), -90.0);
        assert_eq!(&body[25..27], &[0, 0]); // movimiento normal, en el aire

        state.remote_players.chunk_sent((-43, -10), &mut Vec::new());
        let teleport = translate_clientbound(
            &mut state,
            ClientboundPacket::SyncEntityPosition {
                entity_id: 7,
                x: -681.0,
                y: 72.0,
                z: -145.0,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: true,
            },
        );
        assert_eq!(f32_le(&teleport[0].body, 1).unwrap(), -681.0);
        assert_eq!(teleport[0].body[25], 2);

        translate_clientbound(
            &mut state,
            ClientboundPacket::PlayerInfoRemove { uuids: vec![uuid] },
        );
        let removed = translate_clientbound(
            &mut state,
            ClientboundPacket::RemoveEntities { ids: vec![7, 8] },
        );
        assert_eq!(
            removed.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::REMOVE_ACTOR, play::ids::PLAYER_LIST]
        );
        assert_eq!(removed[0].body, [14]); // unique id 7 en ZigZag
        assert!(translate_clientbound(
            &mut state,
            ClientboundPacket::RemoveEntities { ids: vec![7] }
        )
        .is_empty());
    }

    #[test]
    fn solo_se_anuncia_un_jugador_cuando_bedrock_recibe_su_chunk() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        state.position = (28.0, 87.0, 36.0);
        let spawn = send_chunk(&mut state, 1, 2);
        assert_eq!(
            spawn.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::LEVEL_CHUNK, play::ids::PLAY_STATUS]
        );

        let uuid = Uuid::from_u128(7);
        translate_clientbound(&mut state, player_info(uuid, "Java"));
        assert!(translate_clientbound(&mut state, player_entity(7, uuid)).is_empty());
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        assert!(state.outbound.is_empty());

        let out = send_chunk(&mut state, -1, 0);
        assert_eq!(
            out.iter().map(|p| p.id).collect::<Vec<_>>(),
            [
                play::ids::LEVEL_CHUNK,
                play::ids::PLAYER_LIST,
                play::ids::ADD_PLAYER
            ]
        );
        let forgotten = translate_clientbound(
            &mut state,
            ClientboundPacket::ForgetLevelChunk { x: -1, z: 0 },
        );
        assert_eq!(
            forgotten.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::REMOVE_ACTOR, play::ids::PLAYER_LIST]
        );
        let moved = translate_clientbound(
            &mut state,
            ClientboundPacket::SyncEntityPosition {
                entity_id: 7,
                x: 28.0,
                y: 87.0,
                z: 37.0,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: true,
            },
        );
        assert_eq!(
            moved.iter().map(|p| p.id).collect::<Vec<_>>(),
            [play::ids::PLAYER_LIST, play::ids::ADD_PLAYER]
        );
    }

    #[test]
    fn el_radio_bedrock_se_recentra_cuando_cambia_el_chunk_de_java() {
        let mut state = state();
        state.started = true;
        state.position = (0.5, 83.0, 0.5);
        let out = translate_clientbound(
            &mut state,
            ClientboundPacket::SetChunkCacheCenter { x: -43, z: -10 },
        );
        assert_eq!(out[0].id, play::ids::NETWORK_CHUNK_PUBLISHER_UPDATE);
        let mut reader = Reader::new(&out[0].body);
        assert_eq!(read_zigzag(&mut reader).unwrap(), -680);
        assert_eq!(read_zigzag(&mut reader).unwrap(), 83);
        assert_eq!(read_zigzag(&mut reader).unwrap(), -152);
        assert_eq!(read_var_u64(&mut reader).unwrap(), 128);
    }

    #[test]
    fn el_chat_java_se_reenvia_a_bedrock() {
        let mut state = state();
        state.phase = Phase::Play;
        state.started = true;
        let packets = to_bedrock(
            0x7c,
            b"\x0a\x08\x00\x04text\x00\x04hola\x00\x00",
            &mut state,
        )
        .unwrap();
        assert_eq!(packets[0].id, play::ids::TEXT);
        assert_eq!(packets[0].body, b"\x00\x00\x00\x04hola\x00\x00\x00");
    }
    use mc_network::application::codec::packet::{decode_serverbound, Decoded};
    use mc_network::domain::{ProtocolState, ServerboundPacket};
    use mc_protocol_java::application::wire::{write_string, write_varint};

    fn state() -> PlayState {
        let mut state = PlayState::new(PlayConfig {
            seed: 1,
            level_name: "Crate".to_owned(),
            difficulty: 1,
            view_distance: 8,
        });
        state.phase = Phase::Play;
        state
    }

    fn game_packet(id: u32, body: Vec<u8>) -> GamePacket {
        GamePacket { id, body }
    }

    fn put_var(out: &mut Vec<u8>, value: i64) {
        let mut value = value as u64;
        loop {
            if value & !0x7f == 0 {
                out.push(value as u8);
                return;
            }
            out.push((value as u8 & 0x7f) | 0x80);
            value >>= 7;
        }
    }

    fn put_zig(out: &mut Vec<u8>, value: i32) {
        put_var(out, i64::from(((value << 1) ^ (value >> 31)) as u32));
    }

    fn put_string(out: &mut Vec<u8>, value: &str) {
        put_var(out, value.len() as i64);
        out.extend_from_slice(value.as_bytes());
    }

    #[test]
    fn player_action_de_romper_es_player_action_java() {
        let mut body = Vec::new();
        put_var(&mut body, 0); // runtime id
        put_zig(&mut body, 3); // StopDestroyBlock
        put_zig(&mut body, 4);
        put_zig(&mut body, 70);
        put_zig(&mut body, -2);
        put_zig(&mut body, 0);
        put_zig(&mut body, 0);
        put_zig(&mut body, 0); // result_pos
        put_zig(&mut body, 0); // face

        let mut state = state();
        let frames = to_java(&game_packet(play::ids::PLAYER_ACTION, body), &mut state).unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::PlayerAction {
                action, position, ..
            }) => {
                assert_eq!(action, 3);
                assert_eq!(position, BlockCoord::new(4, 70, -2));
            }
            other => panic!("se esperaba PlayerAction, llegó {other:?}"),
        }
    }

    #[test]
    fn el_registro_de_biomas_da_el_id_de_bedrock_de_cada_bioma() {
        let mut body = Vec::new();
        write_string(&mut body, BIOME_REGISTRY);
        write_varint(&mut body, 2);
        for name in ["minecraft:desert", "minecraft:plains"] {
            write_string(&mut body, name);
            body.push(0); // sin datos: los conoce el cliente
        }
        let mut state = state();
        state.phase = Phase::Configuration;
        to_bedrock(0x07, &body, &mut state).unwrap();
        assert_eq!(state.biomes.bedrock_id(0), 2);
        assert_eq!(state.biomes.bedrock_id(1), 1);
        assert!(state.biomes.unknown().is_empty());
    }

    #[test]
    fn la_pantalla_de_carga_del_cliente_no_se_cuenta_como_ignorada() {
        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::LOADING_SCREEN, vec![0, 0]),
            &mut state,
        );
        assert_eq!(frames, Ok(Vec::new()));
    }

    #[test]
    fn text_de_chat_es_chat_java() {
        let mut body = Vec::new();
        body.push(0); // localize
        put_var(&mut body, 0); // TextData::MessageOnly
        body.push(1); // TextPacketType::Chat
        put_string(&mut body, "hola");

        let mut state = state();
        let frames = to_java(&game_packet(play::ids::TEXT, body), &mut state).unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::Chat { message }) => assert_eq!(message, "hola"),
            other => panic!("se esperaba Chat, llegó {other:?}"),
        }
    }

    #[test]
    fn player_auth_input_convierte_la_altura_a_los_pies() {
        let mut body = Vec::new();
        body.extend_from_slice(&(-12.0f32).to_le_bytes()); // pitch (Vec2.x)
        body.extend_from_slice(&90.0f32.to_le_bytes()); // yaw (Vec2.y)
        body.extend_from_slice(&1.5f32.to_le_bytes());
        body.extend_from_slice(&((64.0 + play::PLAYER_POSITION_OFFSET) as f32).to_le_bytes());
        body.extend_from_slice(&(-3.25f32).to_le_bytes());
        body.resize(64, 0); // el resto del paquete no hace falta para el movimiento
        let mut state = state();
        let frames = to_java(&game_packet(play::ids::PLAYER_AUTH_INPUT, body), &mut state).unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::MovePlayer {
                position: Some((x, y, z)),
                rotation: Some((yaw, pitch)),
                ..
            }) => {
                assert_eq!((x, z), (1.5, -3.25));
                assert!((y - 64.0).abs() < 1e-5);
                assert_eq!((yaw, pitch), (90.0, -12.0));
            }
            other => panic!("se esperaba MovePlayer, llegó {other:?}"),
        }
    }

    #[test]
    fn inventory_transaction_de_colocar_es_use_item_on() {
        fn var(out: &mut Vec<u8>, value: i64) {
            let mut value = value as u64;
            loop {
                if value & !0x7f == 0 {
                    out.push(value as u8);
                    return;
                }
                out.push((value as u8 & 0x7f) | 0x80);
                value >>= 7;
            }
        }
        fn zig(out: &mut Vec<u8>, value: i32) {
            var(out, i64::from(((value << 1) ^ (value >> 31)) as u32));
        }
        fn f32le(out: &mut Vec<u8>, value: f32) {
            out.extend_from_slice(&value.to_le_bytes());
        }

        let mut body = Vec::new();
        zig(&mut body, 0); // legacy_request_id
        body.push(0); // sin legacy set item slots
        var(&mut body, 2); // ItemUseInventoryTransaction
        var(&mut body, 0); // sin acciones
        var(&mut body, 0); // action_type: clic sobre bloque
        var(&mut body, 0); // trigger_type
        zig(&mut body, 4);
        zig(&mut body, 70);
        zig(&mut body, -2);
        body.push(1); // cara: arriba
        zig(&mut body, 0); // ranura
        var(&mut body, 0); // mano principal
        body.extend_from_slice(&[0, 0, 0, 0]); // id i16 + pila u16
        var(&mut body, 0); // aux
        body.push(0); // sin net id
        var(&mut body, 0); // block runtime id
        var(&mut body, 0); // sin datos de objeto
        for _ in 0..3 {
            f32le(&mut body, 0.0); // from_position
        }
        f32le(&mut body, 4.5);
        f32le(&mut body, 70.9);
        f32le(&mut body, -1.5); // click_position
        var(&mut body, 0); // bloque destino
        var(&mut body, 0); // predicción
        var(&mut body, 0); // enfriamiento

        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::INVENTORY_TRANSACTION, body),
            &mut state,
        )
        .unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        match decoded {
            Decoded::Packet(ServerboundPacket::UseItemOn {
                position,
                direction,
                hit_y,
                ..
            }) => {
                assert_eq!(position, BlockCoord::new(4, 70, -2));
                assert_eq!(direction, 1);
                assert!((hit_y - 0.9).abs() < 1e-3, "hit_y = {hit_y}");
            }
            other => panic!("se esperaba UseItemOn, llegó {other:?}"),
        }
    }

    #[test]
    fn bloquear_una_piedra_usa_el_runtime_id_de_la_tabla() {
        use mc_network::application::codec::packet::encode_clientbound;
        struct Enc;
        impl mc_network::ports::JsonEncoder for Enc {
            fn status(&self, _: &mc_network::domain::ServerStatus) -> String {
                String::new()
            }
            fn text_component(&self, text: &str) -> String {
                text.to_owned()
            }
        }
        let stone = BlockMap::shared().stone_java();
        let packet = ClientboundPacket::BlockUpdate {
            position: BlockCoord::new(4, 70, -2),
            state: stone,
        };
        let payload = encode_clientbound(&packet, &Enc).unwrap();
        let id = payload[0] as i32;
        let mut state = state();
        let packets = to_bedrock(id, &payload[1..], &mut state).unwrap();
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].id, play::ids::UPDATE_BLOCK);
        let expected = BlockMap::shared().runtime_id(stone);
        let mut body = &packets[0].body[..];
        // posición: 3 varints con signo, y luego el runtime id.
        for _ in 0..3 {
            let (_, used) = mc_network::application::codec::varint::read(body)
                .unwrap()
                .unwrap();
            body = &body[used..];
        }
        let (runtime, _) = mc_network::application::codec::varint::read(body)
            .unwrap()
            .unwrap();
        assert_eq!(runtime as u32, expected);
    }

    #[test]
    fn la_oferta_de_packs_anuncia_la_version_0_0_0() {
        let info = play::resource_packs_info();
        // 4 banderas, 16 bytes de uuid, luego la cadena.
        assert_eq!(&info.body[20..26], &[5, b'0', b'.', b'0', b'.', b'0']);
    }

    #[test]
    fn start_game_espera_la_confirmacion_de_la_pila() {
        use mc_network::application::codec::packet::encode_clientbound;
        struct Enc;
        impl mc_network::ports::JsonEncoder for Enc {
            fn status(&self, _: &mc_network::domain::ServerStatus) -> String {
                String::new()
            }
            fn text_component(&self, text: &str) -> String {
                text.to_owned()
            }
        }

        let mut state = PlayState::new(PlayConfig {
            seed: 1,
            level_name: "Crate".to_owned(),
            difficulty: 1,
            view_distance: 8,
        });
        state.phase = Phase::Configuration;
        let offer = to_bedrock(0x03, &[], &mut state).unwrap();
        assert_eq!(offer.len(), 1);
        assert_eq!(offer[0].id, play::ids::RESOURCE_PACKS_INFO);

        let position = ClientboundPacket::PlayerPosition {
            teleport_id: 1,
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 0.0,
            pitch: 0.0,
        };
        let payload = encode_clientbound(&position, &Enc).unwrap();
        let id = payload[0] as i32;
        let early = to_bedrock(id, &payload[1..], &mut state).unwrap();
        assert!(early.is_empty(), "StartGame no sale antes de la pila");
        assert!(!state.started);

        let mut finished = Vec::new();
        put_var(&mut finished, 2);
        put_string(&mut finished, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, finished),
            &mut state,
        )
        .unwrap();
        assert_eq!(state.outbound.len(), 1);
        assert_eq!(state.outbound[0].id, play::ids::RESOURCE_PACK_STACK);
        state.outbound.clear();

        let mut stack_done = Vec::new();
        put_var(&mut stack_done, 3);
        put_string(&mut stack_done, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, stack_done),
            &mut state,
        )
        .unwrap();
        let ids: Vec<u32> = state.outbound.iter().map(|packet| packet.id).collect();
        let jigsaw = ids
            .iter()
            .position(|id| *id == play::ids::JIGSAW_STRUCTURE_DATA)
            .expect("jigsaw");
        let start = ids
            .iter()
            .position(|id| *id == play::ids::START_GAME)
            .expect("start game");
        assert!(jigsaw < start);
        assert_eq!(ids[start + 1], play::ids::ITEM_REGISTRY);
        assert_eq!(*ids.last().unwrap(), play::ids::CHUNK_RADIUS_UPDATED);
        assert!(!state.spawn_announced);
        assert!(state.started);
    }

    #[test]
    fn el_aviso_de_violacion_nombra_el_paquete_y_no_se_cuenta_como_ignorado() {
        let mut body = Vec::new();
        put_zig(&mut body, 0);
        put_zig(&mut body, 2);
        put_zig(&mut body, 11);
        put_string(&mut body, "StartGame");
        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::PACKET_VIOLATION_WARNING, body),
            &mut state,
        )
        .unwrap();
        assert!(frames.is_empty());
        assert!(state.ignored.is_empty());
        assert!(state.notes[0].contains("paquete 11"));
        assert!(state.notes[0].contains("StartGame"));
    }

    #[test]
    fn la_piedra_de_la_barra_java_llega_con_el_id_de_bedrock() {
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let pick = item_registry::item_id("wooden_pickaxe").unwrap();
        let network = crate::domain::items::network_id(stone).unwrap();
        let pick_network = crate::domain::items::network_id(pick).unwrap();
        let mut slots = vec![ItemStack::empty(); 46];
        slots[36] = ItemStack::one(stone);
        slots[37] = ItemStack::one(pick);
        let mut state = state();
        state.started = true;
        let packets = translate_clientbound(
            &mut state,
            ClientboundPacket::SetContainerContent { state_id: 1, slots },
        );
        let inventory = packets
            .iter()
            .find(|packet| packet.id == play::ids::INVENTORY_CONTENT && packet.body[0] == 0)
            .expect("ventana 0");
        assert_eq!(
            packets
                .iter()
                .filter(|packet| packet.id == play::ids::PLAYER_HOTBAR)
                .count(),
            1
        );
        assert_eq!(
            packets
                .iter()
                .filter(|packet| packet.id == play::ids::MOB_EQUIPMENT)
                .count(),
            1
        );
        let mut body = &inventory.body[..];
        assert_eq!(take_var(&mut body), 0);
        assert_eq!(take_var(&mut body), 36);
        let id = i16::from_le_bytes([body[0], body[1]]);
        assert_eq!(id, network);
        skip_descriptor(&mut body);
        let pick_id = i16::from_le_bytes([body[0], body[1]]);
        assert_eq!(pick_id, pick_network);
        assert_ne!(i32::from(pick_id), pick);
        // La piedra ya se saltó. Quedan el pico y 34 casillas vacías, y luego el nombre.
        for _ in 0..35 {
            skip_descriptor(&mut body);
        }
        assert_eq!(&body[..2], &[0, 0]);
    }

    #[test]
    fn la_vida_java_sale_como_zigzag() {
        let mut state = state();
        state.started = true;
        let packets = translate_clientbound(
            &mut state,
            ClientboundPacket::SetHealth {
                health: 20.0,
                food: 20,
                saturation: 5.0,
            },
        );
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].id, play::ids::SET_HEALTH);
        assert_eq!(packets[0].body, [40]); // zigzag de 20
    }

    #[test]
    fn el_modo_de_supervivencia_entra_en_start_game() {
        let mut state = PlayState::new(PlayConfig {
            seed: 1,
            level_name: "Crate".to_owned(),
            difficulty: 1,
            view_distance: 8,
        });
        state.phase = Phase::Configuration;
        to_bedrock(0x03, &[], &mut state).unwrap();
        let mode = translate_clientbound(
            &mut state,
            ClientboundPacket::GameEvent {
                event: 3,
                param: 0.0,
            },
        );
        assert!(mode.is_empty());
        let position = ClientboundPacket::PlayerPosition {
            teleport_id: 1,
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 0.0,
            pitch: 0.0,
        };
        assert!(translate_clientbound(&mut state, position).is_empty());
        let mut finished = Vec::new();
        put_var(&mut finished, 2);
        put_string(&mut finished, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, finished),
            &mut state,
        )
        .unwrap();
        state.outbound.clear();
        let mut stack_done = Vec::new();
        put_var(&mut stack_done, 3);
        put_string(&mut stack_done, "");
        to_java(
            &game_packet(play::ids::RESOURCE_PACK_CLIENT_RESPONSE, stack_done),
            &mut state,
        )
        .unwrap();
        let start = state
            .outbound
            .iter()
            .find(|packet| packet.id == play::ids::START_GAME)
            .expect("start game");
        // unique id 0, runtime 0, modo supervivencia (zigzag 0). Creativo sería 2.
        assert_eq!(&start.body[..3], &[0, 0, 0]);
    }

    #[test]
    fn un_zombie_en_su_chunk_sale_como_actor_y_no_como_jugador() {
        let mut state = state();
        state.entity_id = 1;
        state.started = true;
        state.spawn_chunk_queued = true;
        state.remote_players.chunk_sent((0, 0), &mut Vec::new());
        state.announce_spawn(&mut Vec::new());
        to_java(
            &game_packet(play::ids::SET_LOCAL_PLAYER_AS_INITIALIZED, vec![1]),
            &mut state,
        )
        .unwrap();
        state.outbound.clear();
        let spawned = translate_clientbound(
            &mut state,
            ClientboundPacket::AddEntity {
                entity_id: 9,
                uuid: Uuid::from_u128(9),
                entity_type: 154,
                x: 1.0,
                y: 64.0,
                z: 1.0,
                data: 0,
            },
        );
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].id, play::ids::ADD_ACTOR);
        assert!(spawned[0]
            .body
            .windows(b"minecraft:zombie".len())
            .any(|bytes| bytes == b"minecraft:zombie"));
        let moved = translate_clientbound(
            &mut state,
            ClientboundPacket::MoveEntityPos {
                entity_id: 9,
                delta: (4096, 0, 0),
                on_ground: true,
            },
        );
        assert_eq!(moved[0].id, play::ids::MOVE_ACTOR_ABSOLUTE);
        assert_ne!(moved[0].id, play::ids::MOVE_PLAYER);
    }

    #[test]
    fn un_golpe_sobre_un_actor_es_un_ataque_java() {
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::combat::packets::CombatAction;
        use mc_network::domain::{ProtocolState, ServerboundPacket};

        let mut body = Vec::new();
        put_zig(&mut body, 0); // legacy request
        body.push(0); // sin ranuras viejas
        put_var(&mut body, 3); // usar sobre un actor
        put_var(&mut body, 0); // sin acciones de inventario
        put_var(&mut body, 9); // runtime del zombie
        put_zig(&mut body, 1); // atacar
        let frames = to_java(
            &game_packet(play::ids::INVENTORY_TRANSACTION, body),
            &mut state(),
        )
        .unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
            Decoded::Packet(ServerboundPacket::Combat(CombatAction::Attack { entity_id: 9 })) => {}
            other => panic!("se esperaba el golpe al 9, llegó {other:?}"),
        }
    }

    #[test]
    fn elegir_la_ranura_3_cambia_la_mano_java() {
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::{ProtocolState, ServerboundPacket};
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let network = crate::domain::items::network_id(stone).unwrap();
        let mut body = Vec::new();
        put_var(&mut body, 1);
        body.extend_from_slice(&network.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        body.extend_from_slice(&[0, 0, 0, 0]); // aux, sin id de red, runtime, sin datos
        body.extend_from_slice(&[3, 3, 0]); // ranura, seleccionada, ventana
        let mut state = state();
        let frames = to_java(
            &game_packet(play::ids::MOB_EQUIPMENT, body.clone()),
            &mut state,
        )
        .unwrap();
        assert_eq!(frames.len(), 1);
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
            Decoded::Packet(ServerboundPacket::SetCarriedItem { slot: 3 }) => {}
            other => panic!("se esperaba la ranura 3, llegó {other:?}"),
        }

        state.game_mode = 1;
        let frames = to_java(&game_packet(play::ids::MOB_EQUIPMENT, body), &mut state).unwrap();
        assert_eq!(frames.len(), 2);
        let (creative, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &creative).unwrap() {
            Decoded::Packet(ServerboundPacket::SetCreativeSlot { slot: 39, item }) => {
                assert_eq!(item.item_id, stone);
                assert_eq!(item.count, 1);
            }
            other => panic!("se esperaba el objeto creativo en la ranura 39, llegó {other:?}"),
        }
    }

    fn take_var(body: &mut &[u8]) -> u64 {
        let mut value = 0u64;
        for shift in 0..10 {
            let byte = body[0];
            *body = &body[1..];
            value |= u64::from(byte & 0x7f) << (shift * 7);
            if byte & 0x80 == 0 {
                return value;
            }
        }
        panic!("varint");
    }

    fn skip_descriptor(body: &mut &[u8]) {
        *body = &body[4..]; // id y cantidad
        take_var(body); // aux
        let present = body[0];
        *body = &body[1..];
        if present != 0 {
            take_var(body);
        }
        take_var(body); // runtime
        let len = take_var(body) as usize;
        *body = &body[len..];
    }

    fn java_var(out: &mut Vec<u8>, value: i32) {
        mc_network::application::codec::varint::write(out, value);
    }

    /// `OpenScreen` de cofre, su contenido y el `BlockEvent` de la tapa.
    fn abre_el_cofre(
        state: &mut PlayState,
        chest: ItemStack,
        hotbar: ItemStack,
    ) -> Vec<GamePacket> {
        use mc_network::application::codec::item;
        use mc_network::application::codec::packet::progression::translatable_nbt;
        use mc_network::application::codec::position;
        use mc_network::domain::BlockCoord;

        let mut open = Vec::new();
        java_var(&mut open, 1);
        java_var(&mut open, 2);
        open.extend(translatable_nbt("container.chest"));
        to_bedrock(0x3c, &open, state).unwrap();

        let mut slots = vec![ItemStack::empty(); 63];
        slots[0] = chest;
        slots[54] = hotbar;
        let mut content = Vec::new();
        java_var(&mut content, 1);
        java_var(&mut content, 4);
        java_var(&mut content, slots.len() as i32);
        for stack in &slots {
            item::write(&mut content, *stack);
        }
        item::write(&mut content, ItemStack::empty());
        to_bedrock(0x12, &content, state).unwrap();

        let mut event = position::pack(BlockCoord::new(4, 64, 5))
            .to_be_bytes()
            .to_vec();
        event.push(1);
        event.push(1);
        event.push(0);
        to_bedrock(0x07, &event, state).unwrap()
    }

    #[test]
    fn el_telefono_abre_el_cofre_con_la_piedra_que_ya_tiene() {
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let network = crate::domain::items::network_id(stone).unwrap();
        let mut state = state();
        state.started = true;
        let packets = abre_el_cofre(&mut state, ItemStack::one(stone), ItemStack::empty());
        let open = packets
            .iter()
            .find(|packet| packet.id == play::ids::CONTAINER_OPEN)
            .expect("abre");
        assert_eq!(open.body[0], 1);
        assert_eq!(open.body[1], 0);
        assert_eq!(*open.body.last().unwrap(), 1); // actor −1
        let content = packets
            .iter()
            .find(|packet| packet.id == play::ids::INVENTORY_CONTENT && packet.body[0] == 1)
            .expect("contenido");
        let mut body = &content.body[..];
        assert_eq!(take_var(&mut body), 1);
        assert_eq!(take_var(&mut body), 27);
        let id = i16::from_le_bytes([body[0], body[1]]);
        assert_eq!(id, network);
    }

    #[test]
    fn el_uso_del_bloque_abre_el_cofre_sin_esperar_la_tapa() {
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let mut state = state();
        state.started = true;
        state.last_block = Some((4, 64, 5));
        let mut open = Vec::new();
        java_var(&mut open, 1);
        java_var(&mut open, 2);
        open.extend(
            mc_network::application::codec::packet::progression::translatable_nbt(
                "container.chest",
            ),
        );
        to_bedrock(0x3c, &open, &mut state).unwrap();
        let mut slots = vec![ItemStack::empty(); 63];
        slots[0] = ItemStack::one(stone);
        let mut content = Vec::new();
        java_var(&mut content, 1);
        java_var(&mut content, 4);
        java_var(&mut content, slots.len() as i32);
        for stack in &slots {
            mc_network::application::codec::item::write(&mut content, *stack);
        }
        mc_network::application::codec::item::write(&mut content, ItemStack::empty());
        let packets = to_bedrock(0x12, &content, &mut state).unwrap();
        assert!(packets
            .iter()
            .any(|packet| packet.id == play::ids::CONTAINER_OPEN && packet.body[0] == 1));
    }

    #[test]
    fn una_mesa_de_trabajo_no_abre_la_ventana_del_cofre() {
        use mc_network::application::codec::packet::progression::translatable_nbt;

        let mut state = state();
        state.started = true;
        let mut open = Vec::new();
        java_var(&mut open, 1);
        java_var(&mut open, 12);
        open.extend(translatable_nbt("container.crafting"));
        let packets = to_bedrock(0x3c, &open, &mut state).unwrap();
        assert!(packets
            .iter()
            .all(|packet| packet.id != play::ids::CONTAINER_OPEN));
    }

    #[test]
    fn mover_la_barra_al_cofre_es_un_clic_java_y_el_telefono_recibe_la_pila() {
        use mc_network::application::codec::frame;
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::{ProtocolState, ServerboundPacket};
        use mc_registry::domain::item_registry;

        let stone = item_registry::item_id("stone").unwrap();
        let mut state = state();
        state.started = true;
        abre_el_cofre(&mut state, ItemStack::empty(), ItemStack::new(stone, 2));

        let mut body = Vec::new();
        put_var(&mut body, 1);
        put_zig(&mut body, -5);
        put_var(&mut body, 1);
        put_var(&mut body, 0); // tomar
        body.push(0); // tipo interno
        body.push(1); // una unidad
        body.extend_from_slice(&[28, 0, 0, 0, 0, 0, 0]); // barra, ranura 0, id de red 0
        body.extend_from_slice(&[7, 0, 3, 0, 0, 0, 0]); // cofre, ranura 3
        put_var(&mut body, 0);
        put_zig(&mut body, 0);
        let frames = to_java(
            &game_packet(play::ids::ITEM_STACK_REQUEST, body),
            &mut state,
        )
        .unwrap();
        assert_eq!(frames.len(), 3);
        let slots: Vec<i16> = frames
            .iter()
            .map(|frame| {
                let (payload, _) = frame::decode(frame).unwrap().unwrap();
                match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
                    Decoded::Packet(ServerboundPacket::ContainerClick {
                        container_id: 1,
                        state_id: 4,
                        slot,
                        button,
                        click_type: 0,
                    }) => {
                        let _ = button;
                        slot
                    }
                    other => panic!("se esperaba un clic del cofre, llegó {other:?}"),
                }
            })
            .collect();
        assert_eq!(slots, vec![54, 3, 54]);
        let response = state
            .outbound
            .iter()
            .find(|packet| packet.id == play::ids::ITEM_STACK_RESPONSE)
            .expect("respuesta");
        assert_eq!(response.body[1], 0);
        assert!(
            response.body.windows(2).any(|pair| pair == [3, 1]),
            "la ranura 3 queda con una unidad"
        );
        assert_eq!(state.menu[36].count, 1);
        assert_eq!(state.open_chest.as_ref().unwrap().slots[3].item_id, stone);
        assert_eq!(state.open_chest.as_ref().unwrap().slots[3].count, 1);
    }

    #[test]
    fn cerrar_el_cofre_avisa_a_java_y_contesta_con_tipo_menos_nueve() {
        use mc_network::application::codec::frame;
        use mc_network::application::codec::packet::{decode_serverbound, Decoded};
        use mc_network::domain::{ProtocolState, ServerboundPacket};

        let mut state = state();
        state.started = true;
        abre_el_cofre(&mut state, ItemStack::empty(), ItemStack::empty());
        let frames = to_java(
            &game_packet(play::ids::CONTAINER_CLOSE, vec![1, 0, 0]),
            &mut state,
        )
        .unwrap();
        let (payload, _) = frame::decode(&frames[0]).unwrap().unwrap();
        match decode_serverbound(ProtocolState::Play, &payload).unwrap() {
            Decoded::Packet(ServerboundPacket::ContainerClose { container_id: 1 }) => {}
            other => panic!("se esperaba cerrar el cofre 1, llegó {other:?}"),
        }
        let close = state.outbound.last().expect("respuesta");
        assert_eq!(close.id, play::ids::CONTAINER_CLOSE);
        assert_eq!(close.body, vec![1, 247, 0]);
        assert!(state.open_chest.is_none());
    }
}
