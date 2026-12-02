//! Paquetes del servidor (26.3) hacia el cliente traducido.
//!
//! Cambios de 26.3 respecto a 26.2 (ViaVersion `Protocol26_2To26_3` y sus
//! `EntityPacketRewriter26_3` y `BlockItemPacketRewriter26_3`): los movimientos de
//! entidad llevan banderas y pasos de interpolación, el giro va tras `on_ground`, el
//! modo de juego del `LOGIN` es VarInt, las máscaras de luz son `BitSet` de bytes, el
//! golpe de brazo tiene su propio paquete y hay tres paquetes nuevos. De 26.2 a 26.1
//! (`Protocol26_1To26_2`): un booleano menos en `LOGIN` y sin id de sesión en el login.

use crate::domain::argument_types::{map_argument, ArgumentMapping};
use crate::domain::packet_names::id_of;
use crate::domain::version::global_bits;

use super::chunk::{ChunkRewrite, ContainerFormat};
use super::registries::{registry_data, update_tags};
use super::translator::{Translator, REMEMBERED_TELEPORTS};
use super::values::{entity_data_to_client, item_to_client};
use super::wire::{write_string, write_varint, Reader, WireError, WireResult};

/// Paquetes cuyo formato no cambia entre 26.1 y 26.3 y que no llevan ids de
/// registro: solo se les cambia el id de paquete.
const UNCHANGED_PLAY: &[&str] = &[
    "BUNDLE_DELIMITER",
    "AWARD_STATS",
    "BLOCK_CHANGED_ACK",
    "BLOCK_DESTRUCTION",
    "BOSS_EVENT",
    "CHANGE_DIFFICULTY",
    "CHUNK_BATCH_FINISHED",
    "CHUNK_BATCH_START",
    "CLEAR_TITLES",
    "CONTAINER_CLOSE",
    "CONTAINER_SET_DATA",
    "COOKIE_REQUEST",
    "CUSTOM_PAYLOAD",
    "DELETE_CHAT",
    "DISCONNECT",
    "ENTITY_EVENT",
    "FORGET_LEVEL_CHUNK",
    "GAME_EVENT",
    "HURT_ANIMATION",
    "INITIALIZE_BORDER",
    "KEEP_ALIVE",
    "PING",
    "PONG_RESPONSE",
    "PLAYER_ABILITIES",
    "PLAYER_COMBAT_END",
    "PLAYER_COMBAT_ENTER",
    "PLAYER_COMBAT_KILL",
    "PLAYER_INFO_REMOVE",
    "PLAYER_INFO_UPDATE",
    "PLAYER_LOOK_AT",
    "PLAYER_ROTATION",
    "REMOVE_ENTITIES",
    "REMOVE_MOB_EFFECT",
    "RESET_SCORE",
    "RESOURCE_PACK_POP",
    "RESOURCE_PACK_PUSH",
    "ROTATE_HEAD",
    "SERVER_DATA",
    "SET_ACTION_BAR_TEXT",
    "SET_BORDER_CENTER",
    "SET_BORDER_LERP_SIZE",
    "SET_BORDER_SIZE",
    "SET_BORDER_WARNING_DELAY",
    "SET_BORDER_WARNING_DISTANCE",
    "SET_CAMERA",
    "SET_CHUNK_CACHE_CENTER",
    "SET_CHUNK_CACHE_RADIUS",
    "SET_DEFAULT_SPAWN_POSITION",
    "SET_DISPLAY_OBJECTIVE",
    "SET_ENTITY_LINK",
    "SET_ENTITY_MOTION",
    "SET_EXPERIENCE",
    "SET_HEALTH",
    "SET_HELD_SLOT",
    "SET_OBJECTIVE",
    "SET_PASSENGERS",
    "SET_SCORE",
    "SET_SIMULATION_DISTANCE",
    "SET_SUBTITLE_TEXT",
    "SET_TIME",
    "SET_TITLE_TEXT",
    "SET_TITLES_ANIMATION",
    "START_CONFIGURATION",
    "STOP_SOUND",
    "STORE_COOKIE",
    "SYSTEM_CHAT",
    "TAB_LIST",
    "TAKE_ITEM_ENTITY",
    "TELEPORT_ENTITY",
    "TICKING_STATE",
    "TICKING_STEP",
    "TRANSFER",
    "UPDATE_MOB_EFFECT",
    "SERVER_LINKS",
    "CLEAR_DIALOG",
];

/// Bandera de `MOVE_ENTITY_*` de 26.3: tras ella va el número de tics de interpolación.
const STEP_FLAG: i32 = 1 << 1;
/// Biomas de 26.3, por si el servidor aún no mandó su registro.
const SERVER_BIOME_COUNT: usize = 67;
/// Evento de nivel de romper un bloque: el dato es el estado de bloque.
const LEVEL_EVENT_BLOCK_BREAK: i32 = 2001;
// Acciones de `ANIMATE` en 26.3 y su número en 26.2.
const ANIMATE_26_3_TO_26_2: [(u8, u8); 3] = [(0, 2), (1, 4), (2, 5)];
const ANIMATE_SWING_MAIN_HAND: u8 = 0;
const ANIMATE_SWING_OFF_HAND: u8 = 3;

fn copy_string(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<()> {
    let text = reader.string()?;
    write_string(out, &text);
    Ok(())
}

/// Propiedades de `ArgumentTypeInfo.serializeToNetwork`. El resto de tipos no
/// lleva nada. Los números usan el byte de banderas: bit 0 mínimo, bit 1 máximo.
fn copy_argument_properties(
    reader: &mut Reader<'_>,
    out: &mut Vec<u8>,
    name: &str,
) -> WireResult<()> {
    match name {
        "brigadier:float" => copy_bounded_number(reader, out, 4)?,
        "brigadier:double" => copy_bounded_number(reader, out, 8)?,
        "brigadier:integer" => copy_bounded_number(reader, out, 4)?,
        "brigadier:long" => copy_bounded_number(reader, out, 8)?,
        "brigadier:string" => {
            let kind = reader.varint()?;
            write_varint(out, kind);
        }
        "entity" | "score_holder" => out.push(reader.u8()?),
        "time" => out.extend_from_slice(reader.take(4)?),
        "resource"
        | "resource_key"
        | "resource_or_tag"
        | "resource_or_tag_key"
        | "resource_selector" => {
            copy_string(reader, out)?;
        }
        _ => {}
    }
    Ok(())
}

fn copy_bounded_number(reader: &mut Reader<'_>, out: &mut Vec<u8>, width: usize) -> WireResult<()> {
    let flags = reader.u8()?;
    out.push(flags);
    if flags & 0x01 != 0 {
        out.extend_from_slice(reader.take(width)?);
    }
    if flags & 0x02 != 0 {
        out.extend_from_slice(reader.take(width)?);
    }
    Ok(())
}

/// Copia un NBT de red (sin nombre de raíz) tal cual.
fn copy_network_nbt(reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<()> {
    let start = reader.position();
    super::wire::skip_network_nbt(reader)?;
    out.extend_from_slice(reader.since(start));
    Ok(())
}

/// `LpVec3` (velocidad comprimida desde 1.21.9): un 0 es el vector nulo; si no, 6 bytes
/// y, con el bit 2 del primero, un VarInt más de escala.
fn skip_lp_vec3(reader: &mut Reader<'_>) -> WireResult<()> {
    let first = reader.u8()?;
    if first == 0 {
        return Ok(());
    }
    reader.take(5)?;
    if first & 4 != 0 {
        reader.varint()?;
    }
    Ok(())
}
include!("clientbound/configuration_clientbound_to_chunk.rs");
