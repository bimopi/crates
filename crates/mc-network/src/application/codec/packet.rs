use crate::domain::flat_world::DIMENSION_KEY;
use crate::domain::{ClientIntent, ClientboundPacket, KnownPack, ProtocolState, ServerboundPacket};
use crate::ports::JsonEncoder;

use super::{
    chunk, entity, error::CodecError, item, nbt, position, reader::Reader, varint, writer,
};

const MAX_HOST_LENGTH: usize = 255;
const MAX_PLAYER_NAME_LENGTH: usize = 16;
const MAX_IDENTIFIER_LENGTH: usize = 32767;
const MAX_KNOWN_PACKS: usize = 64;
const MAX_CHAT_LENGTH: usize = 256;
const OVERWORLD_CLOCK_ID: i32 = 0;
const MAX_PLAYERS: i32 = 20;
const GAME_TYPE_CREATIVE: i32 = 1;
const SEA_LEVEL: i32 = 63;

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
            let _sequence = reader.read_varint()?;
            let _yaw = reader.read_f32()?;
            let _pitch = reader.read_f32()?;
            ServerboundPacket::UseItem { hand }
        }
        (ProtocolState::Play, 0x09) => ServerboundPacket::Chat {
            message: reader.read_string(MAX_CHAT_LENGTH)?,
        },
        (ProtocolState::Play, 0x07) => ServerboundPacket::ChatCommand {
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
        (ProtocolState::Configuration | ProtocolState::Play, _) => {
            return Ok(Decoded::Unknown { id })
        }
        _ => return Err(CodecError::UnknownPacket { state, id }),
    };
    Ok(Decoded::Packet(packet))
}

fn write_linear_delta(out: &mut Vec<u8>, delta: (i16, i16, i16), on_ground: bool) {
    varint::write(out, i32::from(on_ground));
    entity::write_i16(out, delta.0);
    entity::write_i16(out, delta.1);
    entity::write_i16(out, delta.2);
}

pub fn encode_clientbound<E: JsonEncoder>(
    packet: &ClientboundPacket,
    encoder: &E,
) -> Result<Vec<u8>, CodecError> {
    let mut out = Vec::new();
    match packet {
        ClientboundPacket::StatusResponse(status) => {
            varint::write(&mut out, 0x00);
            writer::write_string(&mut out, &encoder.status(status));
        }
        ClientboundPacket::PongResponse { time } => {
            varint::write(&mut out, 0x01);
            out.extend_from_slice(&time.to_be_bytes());
        }
        ClientboundPacket::LoginDisconnect { reason } => {
            varint::write(&mut out, 0x00);
            writer::write_string(&mut out, &encoder.text_component(reason));
        }
        ClientboundPacket::LoginFinished {
            profile,
            session_id,
        } => {
            varint::write(&mut out, 0x02);
            writer::write_uuid(&mut out, profile.id);
            writer::write_string(&mut out, &profile.name);
            varint::write(&mut out, 0);
            writer::write_uuid(&mut out, *session_id);
        }
        ClientboundPacket::EnabledFeatures { features } => {
            varint::write(&mut out, 0x0d);
            varint::write(&mut out, features.len() as i32);
            for feature in features {
                writer::write_string(&mut out, feature);
            }
        }
        ClientboundPacket::SelectKnownPacks { packs } => {
            varint::write(&mut out, 0x0f);
            varint::write(&mut out, packs.len() as i32);
            for pack in packs {
                writer::write_string(&mut out, &pack.namespace);
                writer::write_string(&mut out, &pack.id);
                writer::write_string(&mut out, &pack.version);
            }
        }
        ClientboundPacket::RegistryData {
            registry,
            entry_ids,
        } => {
            varint::write(&mut out, 0x07);
            writer::write_string(&mut out, registry);
            varint::write(&mut out, entry_ids.len() as i32);
            for id in entry_ids {
                writer::write_string(&mut out, id);
                out.push(0);
            }
        }
        ClientboundPacket::UpdateTags { registries } => {
            varint::write(&mut out, 0x0e);
            varint::write(&mut out, registries.len() as i32);
            for registry in registries {
                writer::write_string(&mut out, &registry.key);
                varint::write(&mut out, registry.tags.len() as i32);
                for tag in &registry.tags {
                    writer::write_string(&mut out, &tag.name);
                    varint::write(&mut out, tag.ids.len() as i32);
                    for id in &tag.ids {
                        varint::write(&mut out, *id);
                    }
                }
            }
        }
        ClientboundPacket::FinishConfiguration => {
            varint::write(&mut out, 0x03);
        }
        ClientboundPacket::ConfigurationDisconnect { reason } => {
            varint::write(&mut out, 0x02);
            out.extend_from_slice(&nbt::text_compound(reason));
        }
        ClientboundPacket::PlayDisconnect { reason } => {
            varint::write(&mut out, 0x20);
            out.extend_from_slice(&nbt::text_compound(reason));
        }
        ClientboundPacket::PlayLogin {
            entity_id,
            dimension_type_id,
            view_radius,
        } => {
            varint::write(&mut out, 0x32);
            out.extend_from_slice(&entity_id.to_be_bytes());
            out.push(0);
            varint::write(&mut out, 1);
            writer::write_string(&mut out, DIMENSION_KEY);
            varint::write(&mut out, MAX_PLAYERS);
            varint::write(&mut out, *view_radius);
            varint::write(&mut out, *view_radius);
            out.push(0);
            out.push(1);
            out.push(0);
            varint::write(&mut out, *dimension_type_id);
            writer::write_string(&mut out, DIMENSION_KEY);
            out.extend_from_slice(&0i64.to_be_bytes());
            varint::write(&mut out, GAME_TYPE_CREATIVE);
            varint::write(&mut out, 0);
            out.push(0);
            out.push(0);
            out.push(0);
            varint::write(&mut out, 0);
            varint::write(&mut out, SEA_LEVEL);
            out.push(0);
            out.push(0);
        }
        ClientboundPacket::GameEvent { event, param } => {
            varint::write(&mut out, 0x27);
            out.push(*event);
            out.extend_from_slice(&param.to_be_bytes());
        }
        ClientboundPacket::ChunkBatchStart => {
            varint::write(&mut out, 0x0c);
        }
        ClientboundPacket::ChunkBatchFinished { batch_size } => {
            varint::write(&mut out, 0x0b);
            varint::write(&mut out, *batch_size);
        }
        ClientboundPacket::LevelChunkWithLight {
            x,
            z,
            biome_id,
            block_states,
            light,
        } => {
            varint::write(&mut out, 0x2e);
            chunk::write_chunk(&mut out, *x, *z, *biome_id, block_states, light)?;
        }
        ClientboundPacket::LightUpdate { x, z, light } => {
            varint::write(&mut out, 0x31);
            varint::write(&mut out, *x);
            varint::write(&mut out, *z);
            chunk::write_light(&mut out, light);
        }
        ClientboundPacket::SetChunkCacheCenter { x, z } => {
            varint::write(&mut out, 0x60);
            varint::write(&mut out, *x);
            varint::write(&mut out, *z);
        }
        ClientboundPacket::ForgetLevelChunk { x, z } => {
            varint::write(&mut out, 0x26);
            let packed = (*x as u32 as u64) | ((*z as u32 as u64) << 32);
            out.extend_from_slice(&packed.to_be_bytes());
        }
        ClientboundPacket::PlayerPosition {
            teleport_id,
            x,
            y,
            z,
            yaw,
            pitch,
        } => {
            // Posición y rotación absolutas (flags 0): la cámara no se resetea.
            varint::write(&mut out, 0x49);
            varint::write(&mut out, *teleport_id);
            out.extend_from_slice(&x.to_be_bytes());
            out.extend_from_slice(&y.to_be_bytes());
            out.extend_from_slice(&z.to_be_bytes());
            out.extend_from_slice(&0f64.to_be_bytes());
            out.extend_from_slice(&0f64.to_be_bytes());
            out.extend_from_slice(&0f64.to_be_bytes());
            out.extend_from_slice(&yaw.to_be_bytes());
            out.extend_from_slice(&pitch.to_be_bytes());
            out.extend_from_slice(&0i32.to_be_bytes());
        }
        ClientboundPacket::KeepAlive { id } => {
            varint::write(&mut out, 0x2d);
            out.extend_from_slice(&id.to_be_bytes());
        }
        ClientboundPacket::BlockUpdate {
            position: block,
            state,
        } => {
            varint::write(&mut out, 0x08);
            out.extend_from_slice(&position::pack(*block).to_be_bytes());
            varint::write(&mut out, *state);
        }
        ClientboundPacket::BlockChangedAck { sequence } => {
            varint::write(&mut out, 0x04);
            varint::write(&mut out, *sequence);
        }
        ClientboundPacket::SystemChat { text } => {
            varint::write(&mut out, 0x7c);
            out.extend_from_slice(&nbt::text_compound(text));
            out.push(0);
        }
        ClientboundPacket::Abilities {
            invulnerable,
            flying,
            can_fly,
            instabuild,
        } => {
            varint::write(&mut out, 0x41);
            let mut flags = 0u8;
            if *invulnerable {
                flags |= 0x01;
            }
            if *flying {
                flags |= 0x02;
            }
            if *can_fly {
                flags |= 0x04;
            }
            if *instabuild {
                flags |= 0x08;
            }
            out.push(flags);
            out.extend_from_slice(&0.05f32.to_be_bytes());
            out.extend_from_slice(&0.1f32.to_be_bytes());
        }
        ClientboundPacket::PlayerInfoAdd { entries } => {
            varint::write(&mut out, 0x47);
            out.push(0x1d);
            varint::write(&mut out, entries.len() as i32);
            for entry in entries {
                writer::write_uuid(&mut out, entry.uuid);
                writer::write_string(&mut out, &entry.name);
                varint::write(&mut out, 0);
                varint::write(&mut out, entry.game_mode);
                out.push(1);
                varint::write(&mut out, 0);
            }
        }
        ClientboundPacket::PlayerInfoRemove { uuids } => {
            varint::write(&mut out, 0x46);
            varint::write(&mut out, uuids.len() as i32);
            for uuid in uuids {
                writer::write_uuid(&mut out, *uuid);
            }
        }
        ClientboundPacket::AddPlayerEntity {
            entity_id,
            uuid,
            x,
            y,
            z,
            yaw,
            pitch,
        } => {
            varint::write(&mut out, 0x01);
            varint::write(&mut out, *entity_id);
            writer::write_uuid(&mut out, *uuid);
            varint::write(&mut out, 159);
            entity::write_f64(&mut out, *x);
            entity::write_f64(&mut out, *y);
            entity::write_f64(&mut out, *z);
            out.push(0);
            out.push(entity::pack_degrees(*pitch));
            out.push(entity::pack_degrees(*yaw));
            out.push(entity::pack_degrees(*yaw));
            varint::write(&mut out, 0);
        }
        ClientboundPacket::RemoveEntities { ids } => {
            varint::write(&mut out, 0x4e);
            varint::write(&mut out, ids.len() as i32);
            for id in ids {
                varint::write(&mut out, *id);
            }
        }
        ClientboundPacket::TeleportEntity {
            entity_id,
            x,
            y,
            z,
            yaw,
            pitch,
        } => {
            varint::write(&mut out, 0x80);
            varint::write(&mut out, *entity_id);
            for value in [*x, *y, *z, 0.0, 0.0, 0.0] {
                entity::write_f64(&mut out, value);
            }
            entity::write_f32(&mut out, *yaw);
            entity::write_f32(&mut out, *pitch);
            out.extend_from_slice(&0i32.to_be_bytes());
            out.push(1);
        }
        ClientboundPacket::MoveEntityPos {
            entity_id,
            delta,
            on_ground,
        } => {
            varint::write(&mut out, 0x36);
            varint::write(&mut out, *entity_id);
            write_linear_delta(&mut out, *delta, *on_ground);
        }
        ClientboundPacket::MoveEntityPosRot {
            entity_id,
            delta,
            yaw,
            pitch,
            on_ground,
        } => {
            varint::write(&mut out, 0x37);
            varint::write(&mut out, *entity_id);
            write_linear_delta(&mut out, *delta, *on_ground);
            out.push(entity::pack_degrees(*yaw));
            out.push(entity::pack_degrees(*pitch));
        }
        ClientboundPacket::MoveEntityRot {
            entity_id,
            yaw,
            pitch,
            on_ground,
        } => {
            varint::write(&mut out, 0x39);
            varint::write(&mut out, *entity_id);
            out.push(u8::from(*on_ground));
            out.push(entity::pack_degrees(*yaw));
            out.push(entity::pack_degrees(*pitch));
        }
        ClientboundPacket::RotateHead { entity_id, yaw } => {
            varint::write(&mut out, 0x55);
            varint::write(&mut out, *entity_id);
            out.push(entity::pack_degrees(*yaw));
        }
        ClientboundPacket::SyncEntityPosition {
            entity_id,
            x,
            y,
            z,
            yaw,
            pitch,
            on_ground,
        } => {
            varint::write(&mut out, 0x23);
            varint::write(&mut out, *entity_id);
            varint::write(&mut out, 0);
            entity::write_f64(&mut out, *x);
            entity::write_f64(&mut out, *y);
            entity::write_f64(&mut out, *z);
            entity::write_f32(&mut out, *yaw);
            entity::write_f32(&mut out, *pitch);
            out.push(u8::from(*on_ground));
        }
        ClientboundPacket::SetEquipment { entity_id, slots } => {
            varint::write(&mut out, 0x68);
            varint::write(&mut out, *entity_id);
            for (index, (ordinal, stack)) in slots.iter().enumerate() {
                out.push(if index + 1 == slots.len() {
                    *ordinal
                } else {
                    *ordinal | 0x80
                });
                item::write(&mut out, *stack);
            }
        }
        ClientboundPacket::SetHealth {
            health,
            food,
            saturation,
        } => {
            varint::write(&mut out, 0x6a);
            entity::write_f32(&mut out, *health);
            varint::write(&mut out, *food);
            entity::write_f32(&mut out, *saturation);
        }
        ClientboundPacket::AddEntity {
            entity_id,
            uuid,
            entity_type,
            x,
            y,
            z,
        } => {
            varint::write(&mut out, 0x01);
            varint::write(&mut out, *entity_id);
            writer::write_uuid(&mut out, *uuid);
            varint::write(&mut out, *entity_type);
            entity::write_f64(&mut out, *x);
            entity::write_f64(&mut out, *y);
            entity::write_f64(&mut out, *z);
            out.push(0);
            out.push(0);
            out.push(0);
            out.push(0);
            varint::write(&mut out, 0);
        }
        ClientboundPacket::SetItemEntity {
            entity_id,
            item: stack,
        } => {
            varint::write(&mut out, 0x65);
            varint::write(&mut out, *entity_id);
            out.push(8);
            varint::write(&mut out, 7);
            item::write(&mut out, *stack);
            out.push(0xff);
        }
        ClientboundPacket::TakeItem {
            item_id,
            player_id,
            amount,
        } => {
            varint::write(&mut out, 0x7f);
            varint::write(&mut out, *item_id);
            varint::write(&mut out, *player_id);
            varint::write(&mut out, *amount);
        }
        ClientboundPacket::ChangeDifficulty { level, locked } => {
            varint::write(&mut out, 0x0a);
            varint::write(&mut out, *level);
            out.push(u8::from(*locked));
        }
        ClientboundPacket::SetTime { total_ticks } => {
            varint::write(&mut out, 0x73);
            out.extend_from_slice(&total_ticks.to_be_bytes());
            varint::write(&mut out, 1);
            varint::write(&mut out, OVERWORLD_CLOCK_ID);
            varint::write_long(&mut out, *total_ticks);
            out.extend_from_slice(&0f32.to_be_bytes());
            out.extend_from_slice(&1f32.to_be_bytes());
        }
        ClientboundPacket::SetContainerContent { state_id, slots } => {
            varint::write(&mut out, 0x12);
            varint::write(&mut out, 0);
            varint::write(&mut out, *state_id);
            varint::write(&mut out, slots.len() as i32);
            for stack in slots {
                item::write(&mut out, *stack);
            }
            item::write(&mut out, crate::domain::ItemStack::empty());
        }
        ClientboundPacket::SetContainerSlot {
            state_id,
            slot,
            item: stack,
        } => {
            varint::write(&mut out, 0x14);
            varint::write(&mut out, 0);
            varint::write(&mut out, *state_id);
            out.extend_from_slice(&slot.to_be_bytes());
            item::write(&mut out, *stack);
        }
        ClientboundPacket::SetChunkCacheRadius { radius } => {
            varint::write(&mut out, 0x61);
            varint::write(&mut out, *radius);
        }
        ClientboundPacket::SetHeldSlot { slot } => {
            varint::write(&mut out, 0x6b);
            varint::write(&mut out, *slot);
        }
        ClientboundPacket::SetCursorItem { item } => {
            varint::write(&mut out, 0x62);
            item::write(&mut out, *item);
        }
        ClientboundPacket::SetPlayerInventory { slot, item } => {
            varint::write(&mut out, 0x6e);
            varint::write(&mut out, *slot);
            item::write(&mut out, *item);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        BlockCoord, ClientboundPacket, ItemStack, ProtocolState, ServerboundPacket,
    };
    use crate::ports::JsonEncoder;

    struct UnusedEncoder;

    impl JsonEncoder for UnusedEncoder {
        fn status(&self, _status: &crate::domain::ServerStatus) -> String {
            String::new()
        }

        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    #[test]
    fn held_slot_and_creative_slot_use_the_26_3_ids() {
        let encoded =
            encode_clientbound(&ClientboundPacket::SetHeldSlot { slot: 3 }, &UnusedEncoder)
                .unwrap();
        assert_eq!(encoded, vec![0x6b, 3]);

        let forget = encode_clientbound(
            &ClientboundPacket::ForgetLevelChunk { x: 1, z: -1 },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(
            forget,
            vec![0x26, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01]
        );

        let moved = encode_clientbound(
            &ClientboundPacket::MoveEntityPos {
                entity_id: 5,
                delta: (4096, 0, -16),
                on_ground: true,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(moved, vec![0x36, 5, 1, 0x10, 0x00, 0x00, 0x00, 0xff, 0xf0]);

        let turned = encode_clientbound(
            &ClientboundPacket::MoveEntityRot {
                entity_id: 5,
                yaw: 90.0,
                pitch: 0.0,
                on_ground: true,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(turned, vec![0x39, 5, 1, 64, 0]);

        let head = encode_clientbound(
            &ClientboundPacket::RotateHead {
                entity_id: 5,
                yaw: 90.0,
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(head, vec![0x55, 5, 64]);

        let equipped = encode_clientbound(
            &ClientboundPacket::SetEquipment {
                entity_id: 5,
                slots: vec![(0, ItemStack::of(2))],
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(equipped, vec![0x68, 5, 0, 64, 2, 0, 0]);

        let health = encode_clientbound(
            &ClientboundPacket::SetHealth {
                health: 20.0,
                food: 20,
                saturation: 5.0,
            },
            &UnusedEncoder,
        )
        .unwrap();
        let mut expected_health = vec![0x6a];
        expected_health.extend_from_slice(&20.0f32.to_be_bytes());
        expected_health.push(20);
        expected_health.extend_from_slice(&5.0f32.to_be_bytes());
        assert_eq!(health, expected_health);

        let shown = encode_clientbound(
            &ClientboundPacket::SetItemEntity {
                entity_id: 5,
                item: ItemStack::one(2),
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(shown, vec![0x65, 5, 8, 7, 1, 2, 0, 0, 0xff]);

        let decoded = decode_serverbound(ProtocolState::Play, &[0x36, 0x00, 0x04]).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::SetCarriedItem { slot: 4 })
        );

        let mut creative = vec![0x39, 0x00, 36];
        creative.extend_from_slice(&[64, 2, 0, 0]);
        let decoded = decode_serverbound(ProtocolState::Play, &creative).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::SetCreativeSlot {
                slot: 36,
                item: ItemStack::of(2),
            })
        );
    }

    #[test]
    fn container_click_decodes_its_five_fields() {
        let payload = [0x12, 0x00, 0x07, 0x00, 0x24, 0x00, 0x00];
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ContainerClick {
                container_id: 0,
                state_id: 7,
                slot: 36,
                button: 0,
                click_type: 0,
            })
        );
    }

    #[test]
    fn container_close_decodes_its_container_id() {
        let decoded = decode_serverbound(ProtocolState::Play, &[0x13, 0x00]).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ContainerClose { container_id: 0 })
        );
    }

    #[test]
    fn use_item_decodes_the_hand() {
        let payload = [0x43, 0x01, 0x07, 0, 0, 0, 0, 0, 0, 0, 0];
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::UseItem { hand: 1 })
        );

        let payload = [0x43, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0];
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::UseItem { hand: 0 })
        );
    }

    #[test]
    fn use_item_on_decodes_the_clicked_face_and_height() {
        let position = BlockCoord::new(1, 64, -2);
        let mut payload = vec![0x42, 0x00];
        payload.extend_from_slice(&position::pack(position).to_be_bytes());
        payload.push(0x01); // dirección: arriba
        payload.extend_from_slice(&0.25f32.to_be_bytes()); // clickX
        payload.extend_from_slice(&0.75f32.to_be_bytes()); // clickY -> hit_y
        payload.extend_from_slice(&0.5f32.to_be_bytes()); // clickZ
        payload.push(0x01); // inside
        payload.push(0x00); // world border
        payload.push(0x07); // secuencia
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::UseItemOn {
                position,
                direction: 1,
                hit_y: 0.75,
                sequence: 7,
            })
        );
    }

    #[test]
    fn client_information_decodes_the_view_distance() {
        // "es_es" (cadena con longitud 5) y distancia de vista 12.
        let payload = [0x0e, 0x05, b'e', b's', b'_', b'e', b's', 12];
        let decoded = decode_serverbound(ProtocolState::Play, &payload).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ClientInformation { view_distance: 12 })
        );
        let configuring = [0x00, 0x02, b'e', b'n', 8];
        let decoded = decode_serverbound(ProtocolState::Configuration, &configuring).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::ClientInformation { view_distance: 8 })
        );
    }

    #[test]
    fn chunk_cache_radius_uses_the_26_3_id() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetChunkCacheRadius { radius: 10 },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded, vec![0x61, 10]);
    }
    #[test]
    fn accept_teleportation_decodes_its_id() {
        let decoded = decode_serverbound(ProtocolState::Play, &[0x00, 0x07]).unwrap();
        assert_eq!(
            decoded,
            Decoded::Packet(ServerboundPacket::AcceptTeleportation { id: 7 })
        );
    }

    #[test]
    fn player_position_carries_the_current_rotation() {
        let encoded = encode_clientbound(
            &ClientboundPacket::PlayerPosition {
                teleport_id: 3,
                x: 0.5,
                y: 64.0,
                z: 0.5,
                yaw: 90.0,
                pitch: -15.0,
            },
            &UnusedEncoder,
        )
        .unwrap();
        // id, posición (3 f64), delta (3 f64), yaw y pitch (f32) y flags absolutos.
        assert_eq!(encoded[0], 0x49);
        let yaw_at = 1 + 1 + 24 + 24;
        assert_eq!(&encoded[yaw_at..yaw_at + 4], &90.0f32.to_be_bytes());
        assert_eq!(&encoded[yaw_at + 4..yaw_at + 8], &(-15.0f32).to_be_bytes());
        assert_eq!(&encoded[yaw_at + 8..], &0i32.to_be_bytes());
    }

    #[test]
    fn cursor_item_uses_the_26_3_id() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetCursorItem {
                item: ItemStack::of(2),
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded, vec![0x62, 64, 2, 0, 0]);
    }

    #[test]
    fn player_inventory_uses_the_26_3_id() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetPlayerInventory {
                slot: 40,
                item: ItemStack::one(2),
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded, vec![0x6e, 40, 1, 2, 0, 0]);
    }

    #[test]
    fn light_update_writes_the_four_masks_and_only_the_sky_data() {
        use crate::domain::light::{ChunkLight, LIGHT_SECTIONS};

        let light = ChunkLight {
            sky: vec![[0xff; 2048]; LIGHT_SECTIONS],
            block: vec![[0; 2048]; LIGHT_SECTIONS],
        };
        let encoded = encode_clientbound(
            &ClientboundPacket::LightUpdate { x: 0, z: 0, light },
            &UnusedEncoder,
        )
        .unwrap();
        // id 0x31, x y z en VarInt, y las cuatro máscaras: cielo lleno, bloque
        // vacío, cielo vacío vacío y bloque vacío con las 26 secciones.
        let prefix = [
            0x31, 0x00, 0x00, 0x04, 0xff, 0xff, 0xff, 0x03, 0x00, 0x00, 0x04, 0xff, 0xff, 0xff,
            0x03, 0x1a,
        ];
        assert_eq!(&encoded[..prefix.len()], &prefix);
        assert_eq!(encoded.len(), prefix.len() + LIGHT_SECTIONS * (2 + 2048) + 1);
        let mut at = prefix.len();
        for _ in 0..LIGHT_SECTIONS {
            // varint(2048) y los 2048 bytes de la sección de cielo.
            assert_eq!(&encoded[at..at + 2], &[0x80, 0x10]);
            assert!(encoded[at + 2..at + 2 + 2048].iter().all(|byte| *byte == 0xff));
            at += 2 + 2048;
        }
        // La lista de bloque va vacía.
        assert_eq!(encoded[at], 0x00);
    }

    #[test]
    fn equipment_slots_set_the_continuation_bit() {
        let encoded = encode_clientbound(
            &ClientboundPacket::SetEquipment {
                entity_id: 5,
                slots: vec![(0, ItemStack::of(2)), (1, ItemStack::one(3))],
            },
            &UnusedEncoder,
        )
        .unwrap();
        assert_eq!(encoded[2] & 0x80, 0x80);
        assert_eq!(encoded, vec![0x68, 5, 0x80, 64, 2, 0, 0, 1, 1, 3, 0, 0]);
    }
}
