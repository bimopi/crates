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
include!("encode/clientbound.rs");
