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

impl Translator {
    pub(crate) fn configuration_clientbound(
        &mut self,
        name: &'static str,
        reader: &mut Reader<'_>,
    ) -> WireResult<Vec<Vec<u8>>> {
        let tables = self.target.tables();
        let body = match name {
            "SELECT_KNOWN_PACKS" => {
                // Se ofrece el `minecraft:core` del cliente en todas sus versiones de parche.
                let versions = self.target.known_pack_versions();
                let mut body = Vec::new();
                write_varint(&mut body, versions.len() as i32);
                for version in versions {
                    super::wire::write_string(&mut body, "minecraft");
                    super::wire::write_string(&mut body, "core");
                    super::wire::write_string(&mut body, version);
                }
                Some(body)
            }
            "REGISTRY_DATA" => registry_data(reader, tables, &mut self.registry_maps)?,
            "UPDATE_TAGS" => Some(update_tags(reader, tables, &self.registry_maps)?),
            // Efectos de pantalla: nuevo en 26.3.
            "POST_EFFECTS" => None,
            _ => Some(reader.rest().to_vec()),
        };
        Ok(self.emit(self.target.configuration_clientbound(), name, body))
    }

    /// Paquete con el id del cliente, o nada si el cliente no lo tiene.
    fn emit(&mut self, table: &[&str], name: &'static str, body: Option<Vec<u8>>) -> Vec<Vec<u8>> {
        let (Some(body), Some(id)) = (body, id_of(table, name)) else {
            self.note_dropped(name);
            return Vec::new();
        };
        let mut out = Vec::with_capacity(body.len() + 2);
        write_varint(&mut out, id);
        out.extend_from_slice(&body);
        vec![out]
    }

    pub(crate) fn play_clientbound(
        &mut self,
        name: &'static str,
        reader: &mut Reader<'_>,
    ) -> WireResult<Vec<Vec<u8>>> {
        let result = self.play_body(name, reader);
        let (name, body) = match result {
            Ok(translated) => translated,
            // Algo que no se sabe traducir: el paquete no se manda.
            Err(WireError::Untranslatable(_)) => (name, None),
            Err(error) => return Err(error),
        };
        Ok(self.emit(self.target.play_clientbound(), name, body))
    }

    fn play_body(
        &mut self,
        name: &'static str,
        reader: &mut Reader<'_>,
    ) -> WireResult<(&'static str, Option<Vec<u8>>)> {
        let tables = self.target.tables();
        let mut out = Vec::new();
        match name {
            _ if UNCHANGED_PLAY.contains(&name) => out.extend_from_slice(reader.rest()),
            "LOGIN" => self.login(reader, &mut out)?,
            "RESPAWN" => {
                self.spawn_info(reader, &mut out)?;
                out.extend_from_slice(reader.rest()); // datos que se conservan
            }
            "PLAYER_POSITION" => {
                let teleport = reader.varint()?;
                write_varint(&mut out, teleport);
                let position = reader.take(24)?;
                let delta = reader.take(24)?;
                let rotation = reader.take(8)?;
                let mut remembered = [0u8; 32];
                remembered[..24].copy_from_slice(position);
                remembered[24..].copy_from_slice(rotation);
                self.teleports.push_back((teleport, remembered));
                while self.teleports.len() > REMEMBERED_TELEPORTS {
                    self.teleports.pop_front();
                }
                out.extend_from_slice(position);
                out.extend_from_slice(delta);
                out.extend_from_slice(rotation);
                out.extend_from_slice(reader.rest());
            }
            "ADD_ENTITY" => {
                write_varint(&mut out, reader.varint()?); // id
                out.extend_from_slice(reader.take(16)?); // uuid
                let kind = reader.varint()?;
                let Some(client_kind) = tables.entities.map(kind) else {
                    return Ok((name, None));
                };
                write_varint(&mut out, client_kind);
                out.extend_from_slice(reader.take(24)?); // posición
                let start = reader.position();
                skip_lp_vec3(reader)?; // velocidad
                reader.take(3)?; // cabeceo, giro y giro de la cabeza
                out.extend_from_slice(reader.since(start));
                let data = reader.varint()?;
                let data = if kind == mc_network::domain::FALLING_ENTITY_TYPE {
                    tables.block_states.map(data).unwrap_or(0)
                } else {
                    data
                };
                write_varint(&mut out, data);
            }
            "BLOCK_UPDATE" => {
                out.extend_from_slice(reader.take(8)?);
                write_varint(
                    &mut out,
                    tables.block_states.map(reader.varint()?).unwrap_or(0),
                );
            }
            "SECTION_BLOCKS_UPDATE" => {
                out.extend_from_slice(reader.take(8)?);
                let count = reader.length()?;
                write_varint(&mut out, count as i32);
                for _ in 0..count {
                    let entry = reader.varlong()?;
                    let state = tables.block_states.map((entry >> 12) as i32).unwrap_or(0);
                    super::wire::write_varlong(
                        &mut out,
                        (i64::from(state) << 12) | (entry & 0xfff),
                    );
                }
            }
            "BLOCK_EVENT" => {
                out.extend_from_slice(reader.take(10)?);
                let Some(block) = tables.blocks.map(reader.varint()?) else {
                    return Ok((name, None));
                };
                write_varint(&mut out, block);
            }
            "LEVEL_EVENT" => {
                let event = reader.i32()?;
                out.extend_from_slice(&event.to_be_bytes());
                out.extend_from_slice(reader.take(8)?);
                let data = reader.i32()?;
                let data = if event == LEVEL_EVENT_BLOCK_BREAK {
                    tables.block_states.map(data).unwrap_or(0)
                } else {
                    data
                };
                out.extend_from_slice(&data.to_be_bytes());
                out.extend_from_slice(reader.rest());
            }
            "LEVEL_CHUNK_WITH_LIGHT" => self.chunk(reader, &mut out, true)?,
            "LIGHT_UPDATE" => {
                write_varint(&mut out, reader.varint()?);
                write_varint(&mut out, reader.varint()?);
                self.chunk(reader, &mut out, false)?;
            }
            "MOVE_ENTITY_POS" | "MOVE_ENTITY_POS_ROT" => {
                write_varint(&mut out, reader.varint()?);
                let flags = reader.varint()?;
                if flags & STEP_FLAG != 0 {
                    reader.varint()?;
                }
                out.extend_from_slice(reader.take(6)?);
                if name == "MOVE_ENTITY_POS_ROT" {
                    out.extend_from_slice(reader.take(2)?);
                }
                out.push(u8::from(flags & 1 != 0));
            }
            "MOVE_ENTITY_ROT" => {
                write_varint(&mut out, reader.varint()?);
                let on_ground = reader.u8()?;
                out.extend_from_slice(reader.take(2)?);
                out.push(on_ground);
            }
            "ENTITY_POSITION_SYNC" => {
                write_varint(&mut out, reader.varint()?);
                let stepped = reader.varint()?;
                if stepped != 0 {
                    reader.varint()?;
                }
                out.extend_from_slice(reader.take(24)?);
                if stepped != 0 {
                    reader.varint()?;
                }
                out.extend_from_slice(&[0; 24]); // 26.2 lleva la velocidad: cero
                out.extend_from_slice(reader.take(8)?);
                out.extend_from_slice(reader.rest());
            }
            "ANIMATE" => {
                write_varint(&mut out, reader.varint()?);
                let action = reader.u8()?;
                let Some((_, old)) = ANIMATE_26_3_TO_26_2.iter().find(|(new, _)| *new == action)
                else {
                    return Ok((name, None));
                };
                out.push(*old);
            }
            "SWING_ANIMATION" => {
                write_varint(&mut out, reader.varint()?);
                let hand = reader.varint()?;
                out.push(if hand == 0 {
                    ANIMATE_SWING_MAIN_HAND
                } else {
                    ANIMATE_SWING_OFF_HAND
                });
                return Ok(("ANIMATE", Some(out)));
            }
            "SOUND" | "SOUND_ENTITY" => {
                let holder = reader.varint()?;
                if holder == 0 {
                    // Sonido escrito por nombre: no depende de ids.
                    write_varint(&mut out, 0);
                } else {
                    let Some(sound) = tables.sounds.map(holder - 1) else {
                        return Ok((name, None));
                    };
                    write_varint(&mut out, sound + 1);
                }
                out.extend_from_slice(reader.rest());
            }
            // Chat de jugador (`ClientboundDisguisedChatPacket`). El mensaje, el
            // nombre y el destinatario son NBT y no cambian de versión. El tipo es
            // un `Holder`: 0 sería la definición en línea, que no se traduce; si no,
            // el índice de `minecraft:chat_type` más uno.
            "DISGUISED_CHAT" => {
                if !self.disguised_chat(reader, &mut out)? {
                    return Ok((name, None));
                }
            }
            // Árbol de comandos. La forma del nodo no cambia; el id del tipo de
            // argumento sí (ViaVersion `CommandRewriter.handle1_19`).
            "COMMANDS" => {
                if !self.commands(reader, &mut out)? {
                    return Ok((name, None));
                }
            }
            "OPEN_SCREEN" => {
                write_varint(&mut out, reader.varint()?);
                let Some(menu) = tables.menus.map(reader.varint()?) else {
                    return Ok((name, None));
                };
                write_varint(&mut out, menu);
                out.extend_from_slice(reader.rest());
            }
            "UPDATE_ATTRIBUTES" => {
                write_varint(&mut out, reader.varint()?);
                let count = reader.length()?;
                let mut kept = Vec::new();
                let mut kept_count = 0;
                for _ in 0..count {
                    let attribute = reader.varint()?;
                    let start = reader.position();
                    reader.take(8)?;
                    let modifiers = reader.length()?;
                    for _ in 0..modifiers {
                        let id = reader.length()?;
                        reader.take(id + 9)?;
                    }
                    if let Some(attribute) = tables.attributes.map(attribute) {
                        write_varint(&mut kept, attribute);
                        kept.extend_from_slice(reader.since(start));
                        kept_count += 1;
                    }
                }
                write_varint(&mut out, kept_count);
                out.extend_from_slice(&kept);
            }
            "CONTAINER_SET_CONTENT" => {
                write_varint(&mut out, reader.varint()?);
                write_varint(&mut out, reader.varint()?);
                let count = reader.length()?;
                write_varint(&mut out, count as i32);
                for _ in 0..=count {
                    item_to_client(reader, &mut out, tables)?;
                }
            }
            "CONTAINER_SET_SLOT" => {
                write_varint(&mut out, reader.varint()?);
                write_varint(&mut out, reader.varint()?);
                out.extend_from_slice(reader.take(2)?);
                item_to_client(reader, &mut out, tables)?;
            }
            "SET_CURSOR_ITEM" => item_to_client(reader, &mut out, tables)?,
            "SET_PLAYER_INVENTORY" => {
                write_varint(&mut out, reader.varint()?);
                item_to_client(reader, &mut out, tables)?;
            }
            "SET_EQUIPMENT" => {
                write_varint(&mut out, reader.varint()?);
                loop {
                    let slot = reader.u8()?;
                    out.push(slot);
                    item_to_client(reader, &mut out, tables)?;
                    if slot & 0x80 == 0 {
                        break;
                    }
                }
            }
            "SET_ENTITY_DATA" => {
                write_varint(&mut out, reader.varint()?);
                entity_data_to_client(reader, &mut out, tables)?;
            }
            "UPDATE_TAGS" => out = update_tags(reader, tables, &self.registry_maps)?,
            // Lo demás (recetas, partículas, explosiones, entidades de bloque, mapas,
            // comercios, los tres paquetes nuevos de 26.3...) lleva ids o formatos
            // que no se traducen todavía.
            _ => return Ok((name, None)),
        }
        Ok((name, Some(out)))
    }

    /// Reescribe el `Holder` del tipo de chat. Devuelve `false` si no hay traducción
    /// segura: el tipo va escrito en el paquete, o el cliente no tiene esa entrada.
    /// Sin el registro todavía, el índice pasa tal cual: en vanilla el orden coincide.
    fn disguised_chat(&self, reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<bool> {
        copy_network_nbt(reader, out)?;
        let holder = reader.varint()?;
        if holder <= 0 {
            return Ok(false);
        }
        let index = holder - 1;
        let mapped = match self.registry_maps.get("minecraft:chat_type") {
            Some(map) => match usize::try_from(index)
                .ok()
                .and_then(|i| map.exact.get(i).copied().flatten())
            {
                Some(id) => id,
                None => return Ok(false),
            },
            None => index,
        };
        write_varint(out, mapped + 1);
        copy_network_nbt(reader, out)?;
        let has_target = reader.bool()?;
        out.push(u8::from(has_target));
        if has_target {
            copy_network_nbt(reader, out)?;
        }
        Ok(true)
    }

    /// `Commands`: nodos en anchura y el índice de la raíz. Un tipo que el cliente
    /// no tiene y cuyas propiedades no se pueden reescribir tira el paquete entero.
    fn commands(&self, reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<bool> {
        let count = reader.length()?;
        write_varint(out, count as i32);
        for _ in 0..count {
            let flags = reader.u8()?;
            out.push(flags);
            let children = reader.length()?;
            write_varint(out, children as i32);
            for _ in 0..children {
                write_varint(out, reader.varint()?);
            }
            if flags & 0x08 != 0 {
                write_varint(out, reader.varint()?);
            }
            let node_type = flags & 0x03;
            if node_type == 1 || node_type == 2 {
                copy_string(reader, out)?;
            }
            if node_type == 2 {
                let server_id = reader.varint()?;
                let Some(mapped) = map_argument(self.target, server_id) else {
                    return Ok(false);
                };
                match mapped {
                    ArgumentMapping::Same { id, name } => {
                        write_varint(out, id);
                        copy_argument_properties(reader, out, name)?;
                    }
                    ArgumentMapping::QuotedString { id } => {
                        write_varint(out, id);
                        write_varint(out, 1);
                    }
                }
                if flags & 0x10 != 0 {
                    copy_string(reader, out)?;
                }
            } else if node_type > 2 {
                return Ok(false);
            }
        }
        write_varint(out, reader.varint()?);
        Ok(true)
    }

    /// `LOGIN`: el modo de juego de 26.3 es VarInt y el anterior un VarInt opcional;
    /// en 26.2 son bytes (el anterior, -1 si no hay). 26.1 no tiene el booleano que
    /// 26.2 añadió tras el nivel del mar.
    fn login(&mut self, reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<()> {
        out.extend_from_slice(reader.take(5)?); // id de entidad y extremo
        let dimensions = reader.length()?;
        write_varint(out, dimensions as i32);
        for _ in 0..dimensions {
            let length = reader.length()?;
            write_varint(out, length as i32);
            out.extend_from_slice(reader.take(length)?);
        }
        write_varint(out, reader.varint()?); // jugadores máximos
        write_varint(out, reader.varint()?); // distancia de vista
        write_varint(out, reader.varint()?); // distancia de simulación
        out.extend_from_slice(reader.take(3)?); // depuración, pantalla de muerte, crafteo limitado
        self.spawn_info(reader, out)?;
        let extra = reader.take(1)?; // nuevo en 26.2
        if self.target.login_has_extra_flag() {
            out.extend_from_slice(extra);
        }
        out.extend_from_slice(reader.rest()); // chat seguro obligatorio
        Ok(())
    }

    /// `CommonPlayerSpawnInfo`, compartido por `LOGIN` y `RESPAWN`.
    fn spawn_info(&mut self, reader: &mut Reader<'_>, out: &mut Vec<u8>) -> WireResult<()> {
        let dimension_type = reader.varint()?;
        let dimension_type = self
            .registry_maps
            .get("minecraft:dimension_type")
            .map_or(dimension_type, |map| map.map(dimension_type));
        write_varint(out, dimension_type);
        let length = reader.length()?;
        write_varint(out, length as i32);
        out.extend_from_slice(reader.take(length)?); // nombre de la dimensión
        out.extend_from_slice(reader.take(8)?); // semilla con hash
        let game_mode = reader.varint()?;
        out.push(game_mode as u8);
        let previous = reader.varint()?; // 0 = ninguno, si no modo + 1
        out.push(if previous == 0 {
            0xff
        } else {
            (previous - 1) as u8
        });
        out.extend_from_slice(reader.take(2)?); // depuración y plano
        let has_death = reader.bool()?;
        out.push(u8::from(has_death));
        if has_death {
            let length = reader.length()?;
            write_varint(out, length as i32);
            out.extend_from_slice(reader.take(length)?);
            out.extend_from_slice(reader.take(8)?);
        }
        write_varint(out, reader.varint()?); // espera del portal
        write_varint(out, reader.varint()?); // nivel del mar
        Ok(())
    }

    fn chunk(&mut self, reader: &mut Reader<'_>, out: &mut Vec<u8>, full: bool) -> WireResult<()> {
        let tables = self.target.tables();
        let biome_map = self.registry_maps.get("minecraft:worldgen/biome");
        let server_biomes = biome_map.map_or(SERVER_BIOME_COUNT, |map| map.len().max(2));
        let client_biomes = tables
            .registries
            .iter()
            .find(|(key, _)| *key == "minecraft:worldgen/biome")
            .map_or(64, |(_, entries)| entries.len());
        let block_state = |state: i32| tables.block_states.map(state).unwrap_or(0);
        let biome = |id: i32| biome_map.map_or(id, |map| map.map(id));
        let rewrite = ChunkRewrite {
            server_blocks: ContainerFormat::blocks(global_bits(tables.block_states.len)),
            server_biomes: ContainerFormat::biomes(global_bits(server_biomes)),
            client_blocks: ContainerFormat::blocks(global_bits(tables.block_state_count)),
            client_biomes: ContainerFormat::biomes(global_bits(client_biomes)),
            block_state: &block_state,
            biome: &biome,
            light_masks_as_longs: true,
        };
        if full {
            rewrite.chunk(reader, out)
        } else {
            rewrite.light(reader, out)
        }
    }
}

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
