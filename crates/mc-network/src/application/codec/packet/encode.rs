use crate::domain::dimensions::Dimension;
use crate::domain::ClientboundPacket;
use crate::ports::JsonEncoder;

use super::super::{chunk, entity, error::CodecError, item, nbt, position, varint, writer};

const OVERWORLD_CLOCK_ID: i32 = 0;
const MAX_PLAYERS: i32 = 20;
const GAME_TYPE_CREATIVE: i32 = 1;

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
        ClientboundPacket::Combat(combat) => super::combat::encode(combat, &mut out)?,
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
        ClientboundPacket::LoginCompression { threshold } => {
            varint::write(&mut out, 0x03);
            varint::write(&mut out, *threshold);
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
            dimension,
        } => {
            varint::write(&mut out, 0x32);
            out.extend_from_slice(&entity_id.to_be_bytes());
            out.push(0);
            // Todos los niveles del servidor, como `ClientboundLoginPacket.levels`.
            varint::write(&mut out, Dimension::ALL.len() as i32);
            for level in Dimension::ALL {
                writer::write_string(&mut out, level.key());
            }
            varint::write(&mut out, MAX_PLAYERS);
            varint::write(&mut out, *view_radius);
            varint::write(&mut out, *view_radius);
            out.push(0);
            out.push(1);
            out.push(0);
            write_spawn_info(&mut out, *dimension_type_id, *dimension, GAME_TYPE_CREATIVE);
            // `onlineMode` y `enforcesSecureChat`.
            out.push(0);
            out.push(0);
        }
        ClientboundPacket::Respawn {
            dimension_type_id,
            dimension,
            game_mode,
            data_to_keep,
        } => {
            varint::write(&mut out, 0x54);
            write_spawn_info(&mut out, *dimension_type_id, *dimension, *game_mode);
            out.push(*data_to_keep);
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
            biomes,
            block_states,
            light,
        } => {
            varint::write(&mut out, 0x2e);
            chunk::write_chunk(&mut out, *x, *z, biomes, block_states, light)?;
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
            varint::write(&mut out, entity::PLAYER_ENTITY_TYPE);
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
            data,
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
            varint::write(&mut out, *data);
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
        ClientboundPacket::SetSimulationDistance { distance } => {
            varint::write(&mut out, 0x71);
            varint::write(&mut out, *distance);
        }
        ClientboundPacket::InitializeBorder {
            center_x,
            center_z,
            size,
            absolute_max_size,
            warning_blocks,
            warning_time,
        } => {
            varint::write(&mut out, 0x2c);
            out.extend_from_slice(&center_x.to_be_bytes());
            out.extend_from_slice(&center_z.to_be_bytes());
            // Tamaño viejo y nuevo iguales, sin interpolación (`lerpTime` 0).
            out.extend_from_slice(&size.to_be_bytes());
            out.extend_from_slice(&size.to_be_bytes());
            varint::write_long(&mut out, 0);
            varint::write(&mut out, *absolute_max_size);
            varint::write(&mut out, *warning_blocks);
            varint::write(&mut out, *warning_time);
        }
        ClientboundPacket::SetHeldSlot { slot } => {
            varint::write(&mut out, 0x6b);
            varint::write(&mut out, *slot);
        }
        ClientboundPacket::SetCursorItem { item } => {
            varint::write(&mut out, 0x62);
            item::write(&mut out, *item);
        }
        ClientboundPacket::Progression(packet) => super::progression::encode(&mut out, packet),
        ClientboundPacket::SetPlayerInventory { slot, item } => {
            varint::write(&mut out, 0x6e);
            varint::write(&mut out, *slot);
            item::write(&mut out, *item);
        }
        ClientboundPacket::Server(packet) => super::server::encode(packet, &mut out),
    }
    Ok(out)
}

/// `CommonPlayerSpawnInfo`: tipo de dimensión, nivel, semilla en hash, modo, modo
/// anterior (ninguno), depuración, plano, sin lugar de muerte, enfriamiento de portal
/// y nivel del mar.
fn write_spawn_info(
    out: &mut Vec<u8>,
    dimension_type_id: i32,
    dimension: Dimension,
    game_mode: i32,
) {
    varint::write(out, dimension_type_id);
    writer::write_string(out, dimension.key());
    out.extend_from_slice(&0i64.to_be_bytes());
    varint::write(out, game_mode);
    varint::write(out, 0);
    out.push(0);
    out.push(0);
    out.push(0);
    varint::write(out, 0);
    varint::write(out, dimension.sea_level());
}
