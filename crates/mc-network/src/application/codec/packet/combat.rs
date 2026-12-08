//! Códec de los paquetes de combate, criaturas, experiencia y efectos (26.3).

use crate::domain::combat::packets::{CombatAction, CombatPacket, DataValue};

use super::super::{entity, error::CodecError, nbt, position, reader::Reader, varint, writer};

/// Ids de juego de los paquetes que lee este módulo.
pub const ATTACK: i32 = 0x01;
pub const INTERACT: i32 = 0x1a;
pub const PLAYER_COMMAND: i32 = 0x2a;
pub const PUNCH: i32 = 0x2e;

/// ¿Es `id` uno de los paquetes de juego de este módulo?
pub fn is_combat(id: i32) -> bool {
    matches!(id, ATTACK | INTERACT | PLAYER_COMMAND | PUNCH)
}

/// Lee un paquete de combate si `id` es uno de los suyos.
pub fn decode(id: i32, reader: &mut Reader<'_>) -> Option<Result<CombatAction, CodecError>> {
    let action = match id {
        ATTACK => reader
            .read_varint()
            .map(|entity_id| CombatAction::Attack { entity_id }),
        INTERACT => read_interact(reader),
        PUNCH => Ok(CombatAction::Punch),
        PLAYER_COMMAND => (|| {
            let _entity_id = reader.read_varint()?;
            let action = reader.read_varint()?;
            let data = reader.read_varint()?;
            Ok(CombatAction::PlayerCommand { action, data })
        })(),
        _ => return None,
    };
    Some(action)
}

fn read_interact(reader: &mut Reader<'_>) -> Result<CombatAction, CodecError> {
    let entity_id = reader.read_varint()?;
    let hand = reader.read_varint()?;
    let location = read_lp_vec3(reader)?;
    let sneaking = reader.read_u8()? != 0;
    Ok(CombatAction::Interact {
        entity_id,
        hand,
        location,
        sneaking,
    })
}

/// `LpVec3.read`: vector comprimido de 15 bits por eje con escala.
pub fn read_lp_vec3(reader: &mut Reader<'_>) -> Result<(f64, f64, f64), CodecError> {
    let lowest = u64::from(reader.read_u8()?);
    if lowest == 0 {
        return Ok((0.0, 0.0, 0.0));
    }
    let middle = u64::from(reader.read_u8()?);
    let high = reader.read_bytes(4)?;
    let highest = u64::from(u32::from_be_bytes([high[0], high[1], high[2], high[3]]));
    let buffer = (highest << 16) | (middle << 8) | lowest;
    let mut scale = lowest & 3;
    if lowest & 4 == 4 {
        scale |= (u64::from(reader.read_varint()? as u32)) << 2;
    }
    let unpack = |value: u64| (((value & 32767) as f64).min(32766.0)) * 2.0 / 32766.0 - 1.0;
    let scale = scale as f64;
    Ok((
        unpack(buffer >> 3) * scale,
        unpack(buffer >> 18) * scale,
        unpack(buffer >> 33) * scale,
    ))
}

/// `LpVec3.write`.
pub fn write_lp_vec3(out: &mut Vec<u8>, value: (f64, f64, f64)) {
    let sanitize = |v: f64| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(-1.7179869183e10, 1.7179869183e10)
        }
    };
    let (x, y, z) = (sanitize(value.0), sanitize(value.1), sanitize(value.2));
    let chessboard = x.abs().max(y.abs()).max(z.abs());
    if chessboard < 3.051944088384301e-5 {
        out.push(0);
        return;
    }
    let scale = chessboard.ceil() as i64;
    let partial = (scale & 3) != scale;
    let markers = if partial { (scale & 3) | 4 } else { scale };
    // `Math.round` de Java: redondeo hacia +∞ en el empate.
    let pack = |v: f64| ((v * 0.5 + 0.5) * 32766.0 + 0.5).floor() as i64;
    let scale_f = scale as f64;
    let buffer =
        markers | (pack(x / scale_f) << 3) | (pack(y / scale_f) << 18) | (pack(z / scale_f) << 33);
    out.push(buffer as u8);
    out.push((buffer >> 8) as u8);
    out.extend_from_slice(&((buffer >> 16) as i32).to_be_bytes());
    if partial {
        varint::write(out, (scale >> 2) as i32);
    }
}

/// `SoundEvent.STREAM_CODEC` como holder directo: 0, el nombre y sin alcance fijo.
fn write_sound(out: &mut Vec<u8>, name: &str) {
    varint::write(out, 0);
    writer::write_string(out, name);
    out.push(0);
}

fn write_optional_entity(out: &mut Vec<u8>, id: Option<i32>) {
    varint::write(out, id.map_or(0, |id| id + 1));
}

/// Escribe el paquete entero, con su id delante.
pub fn encode(packet: &CombatPacket, out: &mut Vec<u8>) -> Result<(), CodecError> {
    match packet {
        CombatPacket::Animate { entity_id, action } => {
            varint::write(out, 0x02);
            varint::write(out, *entity_id);
            out.push(*action);
        }
        CombatPacket::Swing {
            entity_id,
            hand,
            kind,
            duration,
        } => {
            varint::write(out, 0x7b);
            varint::write(out, *entity_id);
            varint::write(out, *hand);
            varint::write(out, *kind);
            varint::write(out, *duration);
        }
        CombatPacket::HurtAnimation { entity_id, yaw } => {
            varint::write(out, 0x2b);
            varint::write(out, *entity_id);
            entity::write_f32(out, *yaw);
        }
        CombatPacket::DamageEvent {
            entity_id,
            damage_type,
            cause_id,
            direct_id,
            position,
        } => {
            varint::write(out, 0x19);
            varint::write(out, *entity_id);
            varint::write(out, *damage_type);
            write_optional_entity(out, *cause_id);
            write_optional_entity(out, *direct_id);
            match position {
                Some((x, y, z)) => {
                    out.push(1);
                    entity::write_f64(out, *x);
                    entity::write_f64(out, *y);
                    entity::write_f64(out, *z);
                }
                None => out.push(0),
            }
        }
        CombatPacket::EntityEvent { entity_id, event } => {
            varint::write(out, 0x22);
            out.extend_from_slice(&entity_id.to_be_bytes());
            out.push(*event as u8);
        }
        CombatPacket::Motion {
            entity_id,
            velocity,
        } => {
            varint::write(out, 0x67);
            varint::write(out, *entity_id);
            write_lp_vec3(out, *velocity);
        }
        CombatPacket::Spawn {
            entity_id,
            uuid,
            entity_type,
            position,
            velocity,
            yaw,
            pitch,
            data,
        } => {
            varint::write(out, 0x01);
            varint::write(out, *entity_id);
            writer::write_uuid(out, *uuid);
            varint::write(out, *entity_type);
            entity::write_f64(out, position.0);
            entity::write_f64(out, position.1);
            entity::write_f64(out, position.2);
            write_lp_vec3(out, *velocity);
            out.push(entity::pack_degrees(*pitch));
            out.push(entity::pack_degrees(*yaw));
            out.push(entity::pack_degrees(*yaw));
            varint::write(out, *data);
        }
        CombatPacket::EntityData { entity_id, values } => {
            varint::write(out, 0x65);
            varint::write(out, *entity_id);
            for (index, value) in values {
                out.push(*index);
                match value {
                    DataValue::Byte(byte) => {
                        varint::write(out, 0);
                        out.push(*byte);
                    }
                    DataValue::Int(number) => {
                        varint::write(out, 1);
                        varint::write(out, *number);
                    }
                    DataValue::Float(number) => {
                        varint::write(out, 3);
                        entity::write_f32(out, *number);
                    }
                    DataValue::Bool(flag) => {
                        varint::write(out, 8);
                        out.push(u8::from(*flag));
                    }
                    DataValue::DragonBreath => {
                        varint::write(out, 16);
                        varint::write(out, 15);
                        entity::write_f32(out, 1.0);
                    }
                    DataValue::OptPos(pos) => {
                        varint::write(out, 11);
                        match pos {
                            Some(pos) => {
                                out.push(1);
                                out.extend_from_slice(&position::pack(*pos).to_be_bytes());
                            }
                            None => out.push(0),
                        }
                    }
                    DataValue::Direction(dir) => {
                        varint::write(out, 12);
                        varint::write(out, *dir);
                    }
                    DataValue::Item(stack) => {
                        varint::write(out, 7);
                        super::super::item::write(out, *stack);
                    }
                    DataValue::OptionalUnsignedInt(target) => {
                        varint::write(out, 19);
                        varint::write(out, target.map_or(0, |id| id + 1));
                    }
                }
            }
            out.push(0xff);
        }
        CombatPacket::Experience {
            progress,
            level,
            total,
        } => {
            varint::write(out, 0x69);
            entity::write_f32(out, *progress);
            varint::write(out, *level);
            varint::write(out, *total);
        }
        CombatPacket::UpdateEffect {
            entity_id,
            effect,
            amplifier,
            duration,
            flags,
        } => {
            varint::write(out, 0x87);
            varint::write(out, *entity_id);
            varint::write(out, *effect);
            varint::write(out, *amplifier);
            varint::write(out, *duration);
            out.push(*flags);
        }
        CombatPacket::RemoveEffect { entity_id, effect } => {
            varint::write(out, 0x4f);
            varint::write(out, *entity_id);
            varint::write(out, *effect);
        }
        CombatPacket::CombatKill { player_id, message } => {
            varint::write(out, 0x45);
            varint::write(out, *player_id);
            out.extend_from_slice(&nbt::text_compound(message));
        }
        CombatPacket::Sound {
            name,
            source,
            position,
            volume,
            pitch,
            seed,
        } => {
            varint::write(out, 0x77);
            write_sound(out, name);
            varint::write(out, *source as i32);
            out.extend_from_slice(&((position.0 * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&((position.1 * 8.0) as i32).to_be_bytes());
            out.extend_from_slice(&((position.2 * 8.0) as i32).to_be_bytes());
            entity::write_f32(out, *volume);
            entity::write_f32(out, *pitch);
            out.extend_from_slice(&seed.to_be_bytes());
        }
        CombatPacket::EntitySound {
            name,
            source,
            entity_id,
            volume,
            pitch,
            seed,
        } => {
            varint::write(out, 0x76);
            write_sound(out, name);
            varint::write(out, *source as i32);
            varint::write(out, *entity_id);
            entity::write_f32(out, *volume);
            entity::write_f32(out, *pitch);
            out.extend_from_slice(&seed.to_be_bytes());
        }
        CombatPacket::Particles {
            particle,
            position,
            spread,
            speed,
            count,
        } => {
            varint::write(out, 0x30);
            varint::write(out, *particle);
            out.push(0);
            out.push(0);
            entity::write_f64(out, position.0);
            entity::write_f64(out, position.1);
            entity::write_f64(out, position.2);
            entity::write_f32(out, spread.0);
            entity::write_f32(out, spread.1);
            entity::write_f32(out, spread.2);
            entity::write_f32(out, *speed);
            entity::write_f32(out, *speed);
            entity::write_f32(out, *speed);
            varint::write(out, *count);
            varint::write(out, 0);
        }
        CombatPacket::LevelEvent {
            event,
            position: at,
            data,
        } => {
            varint::write(out, 0x2f);
            out.extend_from_slice(&event.to_be_bytes());
            out.extend_from_slice(&position::pack(*at).to_be_bytes());
            out.extend_from_slice(&data.to_be_bytes());
            out.push(0);
        }
        CombatPacket::GlobalLevelEvent {
            event,
            position: at,
            data,
        } => {
            varint::write(out, 0x2f);
            out.extend_from_slice(&event.to_be_bytes());
            out.extend_from_slice(&position::pack(*at).to_be_bytes());
            out.extend_from_slice(&data.to_be_bytes());
            out.push(1);
        }
        CombatPacket::Cooldown { group, ticks } => {
            varint::write(out, 0x16);
            writer::write_string(out, group);
            varint::write(out, *ticks);
        }
        CombatPacket::Explode {
            center,
            radius,
            block_count,
        } => {
            varint::write(out, 0x24);
            entity::write_f64(out, center.0);
            entity::write_f64(out, center.1);
            entity::write_f64(out, center.2);
            entity::write_f32(out, *radius);
            out.extend_from_slice(&block_count.to_be_bytes());
            out.push(0);
            // Como `ServerExplosion`: el emisor grande si rompe bloques con radio ≥ 2.
            let particle = if *radius >= 2.0 && *block_count > 0 {
                crate::domain::combat::packets::PARTICLE_EXPLOSION_EMITTER
            } else {
                crate::domain::combat::packets::PARTICLE_EXPLOSION
            };
            varint::write(out, particle);
            write_sound(out, "minecraft:entity.generic.explode");
            varint::write(out, 0);
            out.push(1);
        }
    }
    Ok(())
}
include!("combat/bytes_to_level_event_cooldown_and.rs");
