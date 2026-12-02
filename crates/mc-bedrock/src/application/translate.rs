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
include!("translate/to_java_to_request_chunk_radius.rs");
include!("translate/login_payloads_to_read_zigzag.rs");
