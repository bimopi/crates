use crate::domain::dimensions::Dimension;
use crate::domain::{ClientIntent, ClientboundPacket, KnownPack, ProtocolState, ServerboundPacket};

use super::super::{error::CodecError, item, position, reader::Reader};

const MAX_HOST_LENGTH: usize = 255;
const MAX_PLAYER_NAME_LENGTH: usize = 16;
const MAX_IDENTIFIER_LENGTH: usize = 32767;
const MAX_KNOWN_PACKS: usize = 64;
const MAX_CHAT_LENGTH: usize = 256;

#[derive(Debug, PartialEq)]
pub enum Decoded {
    Packet(ServerboundPacket),
    Unknown { id: i32 },
}

pub fn decode_serverbound(state: ProtocolState, payload: &[u8]) -> Result<Decoded, CodecError> {
    let mut reader = Reader::new(payload);
    let id = reader.read_varint()?;
    let packet = match (state, id) {
        (ProtocolState::Handshake, 0x00) => {
            let protocol_version = reader.read_varint()?;
            let host_name = reader.read_string(MAX_HOST_LENGTH)?;
            let port = reader.read_u16()?;
            let intent_id = reader.read_varint()?;
            let intent =
                ClientIntent::from_id(intent_id).ok_or(CodecError::UnknownIntent(intent_id))?;
            ServerboundPacket::Intention {
                protocol_version,
                host_name,
                port,
                intent,
            }
        }
        (ProtocolState::Status, 0x00) => ServerboundPacket::StatusRequest,
        (ProtocolState::Status, 0x01) => ServerboundPacket::PingRequest {
            time: reader.read_i64()?,
        },
        (ProtocolState::Login, 0x00) => {
            let name = reader.read_string(MAX_PLAYER_NAME_LENGTH)?;
            let profile_id = reader.read_uuid()?;
            ServerboundPacket::LoginHello { name, profile_id }
        }
        (ProtocolState::Login, 0x03) => ServerboundPacket::LoginAcknowledged,
        (ProtocolState::Configuration, 0x03) => ServerboundPacket::ConfigFinish,
        (ProtocolState::Configuration, 0x07) => {
            let count = reader.read_varint()?;
            let count =
                usize::try_from(count).map_err(|_| CodecError::InvalidStringLength(count))?;
            if count > MAX_KNOWN_PACKS {
                return Err(CodecError::TooManyKnownPacks(count));
            }
            let mut packs = Vec::with_capacity(count);
            for _ in 0..count {
                packs.push(KnownPack {
                    namespace: reader.read_string(MAX_IDENTIFIER_LENGTH)?,
                    id: reader.read_string(MAX_IDENTIFIER_LENGTH)?,
                    version: reader.read_string(MAX_IDENTIFIER_LENGTH)?,
                });
            }
            ServerboundPacket::ConfigSelectKnownPacks { packs }
        }
        (ProtocolState::Play, 0x0c) => ServerboundPacket::ClientCommand {
            action: reader.read_varint()?,
        },
        (ProtocolState::Play, 0x29) => {
            let action = reader.read_varint()?;
            let position = position::unpack(reader.read_i64()?);
            let _direction = reader.read_u8()?;
            let sequence = reader.read_varint()?;
            ServerboundPacket::PlayerAction {
                action,
                position,
                sequence,
            }
        }
        (ProtocolState::Play, 0x42) => {
            let _hand = reader.read_varint()?;
            let position = position::unpack(reader.read_i64()?);
            let direction = reader.read_varint()?;
            let _click_x = reader.read_f32()?;
            let hit_y = reader.read_f32()?;
            let _click_z = reader.read_f32()?;
            let _inside = reader.read_u8()?;
            let _world_border = reader.read_u8()?;
            let sequence = reader.read_varint()?;
            ServerboundPacket::UseItemOn {
                position,
                direction,
                hit_y,
                sequence,
            }
        }
        (ProtocolState::Configuration, 0x00) | (ProtocolState::Play, 0x0e) => {
            // Idioma (texto) y luego la distancia de vista como byte sin signo.
            let _language = reader.read_string(16)?;
            ServerboundPacket::ClientInformation {
                view_distance: i32::from(reader.read_u8()?),
            }
        }
        (ProtocolState::Play, 0x00) => ServerboundPacket::AcceptTeleportation {
            id: reader.read_varint()?,
        },
        (ProtocolState::Play, 0x43) => {
            let hand = reader.read_varint()?;
            let sequence = reader.read_varint()?;
            let yaw = reader.read_f32()?;
            let pitch = reader.read_f32()?;
            ServerboundPacket::UseItem {
                hand,
                yaw,
                pitch,
                sequence,
            }
        }
        (ProtocolState::Play, 0x09) => ServerboundPacket::Chat {
            message: reader.read_string(MAX_CHAT_LENGTH)?,
        },
        (ProtocolState::Play, 0x07) => ServerboundPacket::ChatCommand {
            command: reader.read_string(MAX_CHAT_LENGTH)?,
        },
        // `ServerboundChatCommandSignedPacket`: el cliente lo usa si el comando lleva
        // argumentos firmables (`/msg`, `/say`). Sin claves en modo offline, solo
        // cuenta la línea; la marca de tiempo, la sal y las firmas se ignoran.
        (ProtocolState::Play, 0x08) => ServerboundPacket::ChatCommand {
            command: reader.read_string(MAX_CHAT_LENGTH)?,
        },
        (ProtocolState::Play, 0x28) => ServerboundPacket::PlayerAbilities {
            flying: reader.read_u8()? & 0x02 != 0,
        },
        (ProtocolState::Play, 0x1e) => {
            let position = (reader.read_f64()?, reader.read_f64()?, reader.read_f64()?);
            let on_ground = reader.read_u8()? & 1 != 0;
            ServerboundPacket::MovePlayer {
                position: Some(position),
                rotation: None,
                on_ground,
            }
        }
        (ProtocolState::Play, 0x1f) => {
            let position = (reader.read_f64()?, reader.read_f64()?, reader.read_f64()?);
            let rotation = (reader.read_f32()?, reader.read_f32()?);
            let on_ground = reader.read_u8()? & 1 != 0;
            ServerboundPacket::MovePlayer {
                position: Some(position),
                rotation: Some(rotation),
                on_ground,
            }
        }
        (ProtocolState::Play, 0x20) => {
            let rotation = (reader.read_f32()?, reader.read_f32()?);
            let on_ground = reader.read_u8()? & 1 != 0;
            ServerboundPacket::MovePlayer {
                position: None,
                rotation: Some(rotation),
                on_ground,
            }
        }
        (ProtocolState::Play, 0x21) => {
            let on_ground = reader.read_u8()? & 1 != 0;
            ServerboundPacket::MovePlayer {
                position: None,
                rotation: None,
                on_ground,
            }
        }
        (ProtocolState::Play, 0x36) => ServerboundPacket::SetCarriedItem {
            slot: reader.read_i16()?,
        },
        (ProtocolState::Play, 0x39) => ServerboundPacket::SetCreativeSlot {
            slot: reader.read_i16()?,
            item: item::read(&mut reader)?,
        },
        (ProtocolState::Play, 0x11) => ServerboundPacket::ContainerButtonClick {
            container_id: reader.read_varint()?,
            button_id: reader.read_varint()?,
        },
        (ProtocolState::Play, 0x12) => ServerboundPacket::ContainerClick {
            container_id: reader.read_varint()?,
            state_id: reader.read_varint()?,
            slot: reader.read_i16()?,
            button: reader.read_i8()?,
            click_type: reader.read_varint()?,
        },
        (ProtocolState::Play, 0x13) => ServerboundPacket::ContainerClose {
            container_id: reader.read_varint()?,
        },
        // `ServerboundKeepAlivePacket` en el juego de 26.3.
        (ProtocolState::Play, 0x1C) => ServerboundPacket::KeepAlive {
            id: reader.read_i64()?,
        },
        (ProtocolState::Play, combat_id) if super::combat::is_combat(combat_id) => {
            match super::combat::decode(combat_id, &mut reader) {
                Some(action) => ServerboundPacket::Combat(action?),
                None => return Ok(Decoded::Unknown { id }),
            }
        }
        (
            ProtocolState::Play,
            super::progression::SERVERBOUND_PLACE_RECIPE
            | super::progression::SERVERBOUND_RECIPE_BOOK_CHANGE_SETTINGS
            | super::progression::SERVERBOUND_RECIPE_BOOK_SEEN_RECIPE
            | super::progression::SERVERBOUND_RENAME_ITEM
            | super::progression::SERVERBOUND_SEEN_ADVANCEMENTS,
        ) => match super::progression::decode(id, &mut reader)? {
            Some(packet) => ServerboundPacket::Progression(packet),
            None => return Ok(Decoded::Unknown { id }),
        },
        (ProtocolState::Configuration | ProtocolState::Play, _) => {
            return Ok(match super::server::decode(state, id, &mut reader)? {
                Some(packet) => Decoded::Packet(ServerboundPacket::Server(packet)),
                None => Decoded::Unknown { id },
            })
        }
        _ => return Err(CodecError::UnknownPacket { state, id }),
    };
    Ok(Decoded::Packet(packet))
}

/// Deshace `encode_clientbound` para los paquetes de juego que traduce el puente Bedrock.
/// Los ids que no traduce devuelven `None` en vez de fallar: la sesión manda mucho más.
/// El estado asumido es `Play`; los de configuración los reconoce el puente por id.
pub fn decode_clientbound(payload: &[u8]) -> Result<Option<ClientboundPacket>, CodecError> {
    let mut reader = Reader::new(payload);
    let id = reader.read_varint()?;
    decode_clientbound_id(id, &mut reader)
}

/// Igual que `decode_clientbound`, con el id ya leído (el puente Bedrock separa id y cuerpo).
pub fn decode_clientbound_id(
    id: i32,
    reader: &mut Reader<'_>,
) -> Result<Option<ClientboundPacket>, CodecError> {
    use super::super::entity::{unpack_degrees, PLAYER_ENTITY_TYPE};

    let packet = match id {
        // `AddEntity`. Un jugador sigue siendo `AddPlayerEntity`; el resto conserva el tipo.
        0x01 => {
            let entity_id = reader.read_varint()?;
            let uuid = reader.read_uuid()?;
            let entity_type = reader.read_varint()?;
            let (x, y, z) = (reader.read_f64()?, reader.read_f64()?, reader.read_f64()?);
            let velocity = reader.read_u8()?; // LpVec3: cero ocupa un solo byte
            if velocity != 0 {
                reader.skip(5)?;
                if velocity & 4 != 0 {
                    reader.read_varint()?;
                }
            }
            let pitch = unpack_degrees(reader.read_u8()?);
            let yaw = unpack_degrees(reader.read_u8()?);
            reader.skip(1)?; // cabeza; el servidor anuncia su rotación por separado
            let data = reader.read_varint()?;
            if entity_type == PLAYER_ENTITY_TYPE {
                ClientboundPacket::AddPlayerEntity {
                    entity_id,
                    uuid,
                    x,
                    y,
                    z,
                    yaw,
                    pitch,
                }
            } else {
                ClientboundPacket::AddEntity {
                    entity_id,
                    uuid,
                    entity_type,
                    x,
                    y,
                    z,
                    data,
                }
            }
        }
        // `BlockUpdate`
        0x08 => {
            let position = position::unpack(reader.read_i64()?);
            let state = reader.read_varint()?;
            ClientboundPacket::BlockUpdate { position, state }
        }
        0x26 => {
            let packed = reader.read_i64()?;
            ClientboundPacket::ForgetLevelChunk {
                x: packed as i32,
                z: (packed >> 32) as i32,
            }
        }
        // `LevelChunkWithLight`: el cuerpo es el de `write_chunk`, entero.
        0x2e => {
            let chunk = super::super::chunk::read_chunk(reader.rest())?;
            ClientboundPacket::LevelChunkWithLight {
                x: chunk.x,
                z: chunk.z,
                biomes: chunk.biomes,
                block_states: chunk.block_states,
                light: chunk.light,
            }
        }
        // `PlayLogin`: solo el id de entidad; el resto lo completa el puente.
        0x32 => {
            let entity_id = reader.read_i32()?;
            ClientboundPacket::PlayLogin {
                entity_id,
                dimension_type_id: 0,
                view_radius: 10,
                dimension: Dimension::Overworld,
            }
        }
        // El servidor emite deltas lineales (sin pasos de interpolación).
        0x36 | 0x37 => {
            let entity_id = reader.read_varint()?;
            let properties = reader.read_varint()?;
            if properties >> 1 != 0 {
                return Ok(None);
            }
            let on_ground = properties & 1 != 0;
            let delta = (reader.read_i16()?, reader.read_i16()?, reader.read_i16()?);
            if id == 0x36 {
                ClientboundPacket::MoveEntityPos {
                    entity_id,
                    delta,
                    on_ground,
                }
            } else {
                ClientboundPacket::MoveEntityPosRot {
                    entity_id,
                    delta,
                    on_ground,
                    yaw: unpack_degrees(reader.read_u8()?),
                    pitch: unpack_degrees(reader.read_u8()?),
                }
            }
        }
        0x39 => ClientboundPacket::MoveEntityRot {
            entity_id: reader.read_varint()?,
            on_ground: reader.read_bool()?,
            yaw: unpack_degrees(reader.read_u8()?),
            pitch: unpack_degrees(reader.read_u8()?),
        },
        0x23 => {
            let entity_id = reader.read_varint()?;
            if reader.read_varint()? != 0 {
                // PositionPath lineal
                return Ok(None);
            }
            ClientboundPacket::SyncEntityPosition {
                entity_id,
                x: reader.read_f64()?,
                y: reader.read_f64()?,
                z: reader.read_f64()?,
                yaw: reader.read_f32()?,
                pitch: reader.read_f32()?,
                on_ground: reader.read_bool()?,
            }
        }
        0x46 => {
            let count = reader.read_varint()?;
            let mut uuids = Vec::new();
            for _ in 0..count {
                uuids.push(reader.read_uuid()?);
            }
            ClientboundPacket::PlayerInfoRemove { uuids }
        }
        // `PlayerPosition`
        0x49 => {
            let teleport_id = reader.read_varint()?;
            let x = reader.read_f64()?;
            let y = reader.read_f64()?;
            let z = reader.read_f64()?;
            reader.skip(24)?; // deltas de velocidad
            let yaw = reader.read_f32()?;
            let pitch = reader.read_f32()?;
            ClientboundPacket::PlayerPosition {
                teleport_id,
                x,
                y,
                z,
                yaw,
                pitch,
            }
        }
        // `RemoveEntities`
        0x4e => {
            let count = reader.read_varint()?;
            let mut ids = Vec::new();
            for _ in 0..count.max(0) {
                ids.push(reader.read_varint()?);
            }
            ClientboundPacket::RemoveEntities { ids }
        }
        0x55 => ClientboundPacket::RotateHead {
            entity_id: reader.read_varint()?,
            yaw: unpack_degrees(reader.read_u8()?),
        },
        0x60 => ClientboundPacket::SetChunkCacheCenter {
            x: reader.read_varint()?,
            z: reader.read_varint()?,
        },
        // `SetContainerContent` de la ventana del jugador (id 0). Otra ventana no es su inventario.
        0x12 => {
            if reader.read_varint()? != 0 {
                return Ok(None);
            }
            let state_id = reader.read_varint()?;
            let count = reader.read_varint()?;
            if !(0..=128).contains(&count) {
                return Ok(None);
            }
            let mut slots = Vec::with_capacity(count as usize);
            for _ in 0..count {
                slots.push(item::read(reader)?);
            }
            let _carried = item::read(reader)?;
            ClientboundPacket::SetContainerContent { state_id, slots }
        }
        // `SetContainerSlot` de la misma ventana.
        0x14 => {
            if reader.read_varint()? != 0 {
                return Ok(None);
            }
            let state_id = reader.read_varint()?;
            let slot = reader.read_i16()?;
            let item = item::read(reader)?;
            ClientboundPacket::SetContainerSlot {
                state_id,
                slot,
                item,
            }
        }
        // `GameEvent`: el modo real llega aquí (el login anuncia creativo y luego lo corrige).
        0x27 => ClientboundPacket::GameEvent {
            event: reader.read_u8()?,
            param: reader.read_f32()?,
        },
        // `SetItemEntity`: metadato 8, tipo 7, objeto, fin.
        0x65 => {
            let entity_id = reader.read_varint()?;
            if reader.read_u8()? != 8 || reader.read_varint()? != 7 {
                return Ok(None);
            }
            let item = item::read(reader)?;
            if reader.read_u8()? != 0xff {
                return Ok(None);
            }
            ClientboundPacket::SetItemEntity { entity_id, item }
        }
        // `SetHeldSlot`
        0x6b => ClientboundPacket::SetHeldSlot {
            slot: reader.read_varint()?,
        },
        // `SetPlayerInventory`
        0x6e => {
            let slot = reader.read_varint()?;
            let item = item::read(reader)?;
            ClientboundPacket::SetPlayerInventory { slot, item }
        }
        // `SetHealth`
        0x6a => {
            let health = reader.read_f32()?;
            let food = reader.read_varint()?;
            let saturation = reader.read_f32()?;
            ClientboundPacket::SetHealth {
                health,
                food,
                saturation,
            }
        }
        // `SetTime`
        0x73 => {
            let total_ticks = reader.read_i64()?;
            ClientboundPacket::SetTime { total_ticks }
        }
        _ => return Ok(None),
    };
    Ok(Some(packet))
}
