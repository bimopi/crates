use crate::domain::{ClientIntent, KnownPack, ProtocolState, ServerboundPacket};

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
