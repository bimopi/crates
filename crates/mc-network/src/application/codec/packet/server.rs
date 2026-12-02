//! Codificación de los paquetes del servidor multijugador (`ServerPacket` y
//! `ServerboundServerPacket`). Ids del juego de 26.3 (protocolo 777), contados en
//! `GameProtocols` y `ConfigurationProtocols` (el `bundle` es el 0 en el juego).

use crate::domain::server_packets::{
    info_actions, BossEventOperation, ServerPacket, ServerboundServerPacket, TeamAction,
    TeamParameters,
};
use crate::domain::ProtocolState;

use super::super::{error::CodecError, reader::Reader, text, varint, writer};

// Clientbound, juego.
const BOSS_EVENT: i32 = 0x09;
const CLEAR_TITLES: i32 = 0x0e;
const COMMAND_SUGGESTIONS: i32 = 0x0f;
const COMMANDS: i32 = 0x10;
const CUSTOM_PAYLOAD: i32 = 0x18;
const DISGUISED_CHAT: i32 = 0x21;
const ENTITY_EVENT: i32 = 0x22;
const DISCONNECT: i32 = 0x20;
// Clientbound, login.
const LOGIN_DISCONNECT: i32 = 0x00;
const PLAYER_INFO_UPDATE: i32 = 0x47;
const RESET_SCORE: i32 = 0x50;
const SECTION_BLOCKS_UPDATE: i32 = 0x56;
const SERVER_DATA: i32 = 0x58;
const SET_ACTION_BAR_TEXT: i32 = 0x59;
const SET_DISPLAY_OBJECTIVE: i32 = 0x64;
const SET_OBJECTIVE: i32 = 0x6c;
const SET_PLAYER_TEAM: i32 = 0x6f;
const SET_SCORE: i32 = 0x70;
const SET_SUBTITLE_TEXT: i32 = 0x72;
const SET_TITLE_TEXT: i32 = 0x74;
const SET_TITLES_ANIMATION: i32 = 0x75;
const SYSTEM_CHAT: i32 = 0x7c;
const TAB_LIST: i32 = 0x7d;
// Clientbound, configuración.
const CONFIG_CUSTOM_PAYLOAD: i32 = 0x01;

// Serverbound, juego.
pub const SB_CHANGE_GAME_MODE: i32 = 0x05;
pub const SB_CHAT_ACK: i32 = 0x06;
pub const SB_CHUNK_BATCH_RECEIVED: i32 = 0x0b;
pub const SB_CLIENT_TICK_END: i32 = 0x0d;
pub const SB_COMMAND_SUGGESTION: i32 = 0x0f;
pub const SB_CUSTOM_PAYLOAD: i32 = 0x16;
// Serverbound, configuración.
pub const SB_CONFIG_CUSTOM_PAYLOAD: i32 = 0x02;

/// Tamaño máximo de la línea de autocompletado (`ServerboundCommandSuggestionPacket`).
const MAX_SUGGESTION_COMMAND: usize = 32_500;
/// Carga de un canal de plugin del cliente (`ServerboundCustomPayloadPacket.MAX_PAYLOAD_SIZE`).
const MAX_CLIENT_PAYLOAD: usize = 32_767;
const MAX_IDENTIFIER: usize = 32_767;

fn write_team_parameters(out: &mut Vec<u8>, parameters: &TeamParameters) {
    text::write_nbt(out, &parameters.display_name);
    text::write_nbt(out, &parameters.prefix);
    text::write_nbt(out, &parameters.suffix);
    varint::write(out, parameters.name_tag_visibility);
    varint::write(out, parameters.collision_rule);
    match parameters.color {
        Some(color) => {
            out.push(1);
            varint::write(out, color);
        }
        None => out.push(0),
    }
    out.push(parameters.options);
}

fn write_names(out: &mut Vec<u8>, names: &[String]) {
    varint::write(out, names.len() as i32);
    for name in names {
        writer::write_string(out, name);
    }
}

pub fn encode(packet: &ServerPacket, out: &mut Vec<u8>) {
    match packet {
        ServerPacket::Commands { body } => {
            varint::write(out, COMMANDS);
            out.extend_from_slice(body);
        }
        ServerPacket::CommandSuggestions {
            id,
            start,
            length,
            matches,
        } => {
            varint::write(out, COMMAND_SUGGESTIONS);
            varint::write(out, *id);
            varint::write(out, *start);
            varint::write(out, *length);
            varint::write(out, matches.len() as i32);
            for suggestion in matches {
                writer::write_string(out, suggestion);
                out.push(0);
            }
        }
        ServerPacket::SystemMessage { message, overlay } => {
            varint::write(out, SYSTEM_CHAT);
            text::write_nbt(out, message);
            out.push(u8::from(*overlay));
        }
        ServerPacket::DisguisedChat {
            message,
            chat_type,
            sender,
            target,
        } => {
            varint::write(out, DISGUISED_CHAT);
            text::write_nbt(out, message);
            // `Holder<ChatType>` por referencia: id del registro + 1.
            varint::write(out, chat_type + 1);
            text::write_nbt(out, sender);
            text::write_optional_nbt(out, target.as_ref());
        }
        ServerPacket::ServerData { motd } => {
            varint::write(out, SERVER_DATA);
            text::write_nbt(out, motd);
            out.push(0);
        }
        ServerPacket::TabList { header, footer } => {
            varint::write(out, TAB_LIST);
            text::write_nbt(out, header);
            text::write_nbt(out, footer);
        }
        ServerPacket::PlayerInfoUpdate { actions, entries } => {
            varint::write(out, PLAYER_INFO_UPDATE);
            out.push(*actions);
            varint::write(out, entries.len() as i32);
            for entry in entries {
                writer::write_uuid(out, entry.uuid);
                if actions & info_actions::ADD_PLAYER != 0 {
                    writer::write_string(out, &entry.name);
                    // Sin propiedades de perfil (piel firmada): modo offline.
                    varint::write(out, 0);
                }
                if actions & info_actions::INITIALIZE_CHAT != 0 {
                    // Sin sesión de chat firmada.
                    out.push(0);
                }
                if actions & info_actions::UPDATE_GAME_MODE != 0 {
                    varint::write(out, entry.game_mode);
                }
                if actions & info_actions::UPDATE_LISTED != 0 {
                    out.push(u8::from(entry.listed));
                }
                if actions & info_actions::UPDATE_LATENCY != 0 {
                    varint::write(out, entry.latency);
                }
                if actions & info_actions::UPDATE_DISPLAY_NAME != 0 {
                    text::write_optional_nbt(out, entry.display_name.as_ref());
                }
            }
        }
        ServerPacket::BossEvent { uuid, operation } => {
            varint::write(out, BOSS_EVENT);
            writer::write_uuid(out, *uuid);
            match operation {
                BossEventOperation::Add {
                    name,
                    progress,
                    color,
                    overlay,
                    flags,
                } => {
                    varint::write(out, 0);
                    text::write_nbt(out, name);
                    out.extend_from_slice(&progress.to_be_bytes());
                    varint::write(out, *color);
                    varint::write(out, *overlay);
                    out.push(*flags);
                }
                BossEventOperation::Remove => varint::write(out, 1),
                BossEventOperation::UpdateProgress(progress) => {
                    varint::write(out, 2);
                    out.extend_from_slice(&progress.to_be_bytes());
                }
                BossEventOperation::UpdateName(name) => {
                    varint::write(out, 3);
                    text::write_nbt(out, name);
                }
                BossEventOperation::UpdateStyle { color, overlay } => {
                    varint::write(out, 4);
                    varint::write(out, *color);
                    varint::write(out, *overlay);
                }
                BossEventOperation::UpdateProperties(flags) => {
                    varint::write(out, 5);
                    out.push(*flags);
                }
            }
        }
        ServerPacket::SetTitleText(title) => {
            varint::write(out, SET_TITLE_TEXT);
            text::write_nbt(out, title);
        }
        ServerPacket::SetSubtitleText(subtitle) => {
            varint::write(out, SET_SUBTITLE_TEXT);
            text::write_nbt(out, subtitle);
        }
        ServerPacket::SetActionBarText(bar) => {
            varint::write(out, SET_ACTION_BAR_TEXT);
            text::write_nbt(out, bar);
        }
        ServerPacket::SetTitlesAnimation {
            fade_in,
            stay,
            fade_out,
        } => {
            varint::write(out, SET_TITLES_ANIMATION);
            out.extend_from_slice(&fade_in.to_be_bytes());
            out.extend_from_slice(&stay.to_be_bytes());
            out.extend_from_slice(&fade_out.to_be_bytes());
        }
        ServerPacket::ClearTitles { reset } => {
            varint::write(out, CLEAR_TITLES);
            out.push(u8::from(*reset));
        }
        ServerPacket::SetObjective {
            name,
            method,
            display_name,
            hearts,
        } => {
            varint::write(out, SET_OBJECTIVE);
            writer::write_string(out, name);
            out.push(*method);
            if *method == 0 || *method == 2 {
                text::write_nbt(out, display_name);
                varint::write(out, i32::from(*hearts));
                // Sin formato de número propio.
                out.push(0);
            }
        }
        ServerPacket::SetDisplayObjective { slot, objective } => {
            varint::write(out, SET_DISPLAY_OBJECTIVE);
            varint::write(out, *slot);
            writer::write_string(out, objective);
        }
        ServerPacket::SetScore {
            holder,
            objective,
            value,
        } => {
            varint::write(out, SET_SCORE);
            writer::write_string(out, holder);
            writer::write_string(out, objective);
            varint::write(out, *value);
            out.push(0);
            out.push(0);
        }
        ServerPacket::ResetScore { holder, objective } => {
            varint::write(out, RESET_SCORE);
            writer::write_string(out, holder);
            match objective {
                Some(objective) => {
                    out.push(1);
                    writer::write_string(out, objective);
                }
                None => out.push(0),
            }
        }
        ServerPacket::SetPlayerTeam { name, action } => {
            varint::write(out, SET_PLAYER_TEAM);
            writer::write_string(out, name);
            match action {
                TeamAction::Add {
                    parameters,
                    players,
                } => {
                    out.push(0);
                    write_team_parameters(out, parameters);
                    write_names(out, players);
                }
                TeamAction::Remove => out.push(1),
                TeamAction::Change(parameters) => {
                    out.push(2);
                    write_team_parameters(out, parameters);
                }
                TeamAction::Join(players) => {
                    out.push(3);
                    write_names(out, players);
                }
                TeamAction::Leave(players) => {
                    out.push(4);
                    write_names(out, players);
                }
            }
        }
        ServerPacket::SectionBlocksUpdate { section, changes } => {
            varint::write(out, SECTION_BLOCKS_UPDATE);
            let (x, y, z) = *section;
            let packed = ((i64::from(x) & 0x3f_ffff) << 42)
                | (i64::from(y) & 0xf_ffff)
                | ((i64::from(z) & 0x3f_ffff) << 20);
            out.extend_from_slice(&packed.to_be_bytes());
            varint::write(out, changes.len() as i32);
            for (local, state) in changes {
                varint::write_long(out, (i64::from(*state) << 12) | i64::from(*local));
            }
        }
        ServerPacket::CustomPayload { channel, data } => {
            varint::write(out, CUSTOM_PAYLOAD);
            writer::write_string(out, channel);
            out.extend_from_slice(data);
        }
        ServerPacket::ConfigCustomPayload { channel, data } => {
            varint::write(out, CONFIG_CUSTOM_PAYLOAD);
            writer::write_string(out, channel);
            out.extend_from_slice(data);
        }
        ServerPacket::EntityEvent { entity_id, event } => {
            varint::write(out, ENTITY_EVENT);
            out.extend_from_slice(&entity_id.to_be_bytes());
            out.push(*event);
        }
        ServerPacket::Disconnect { reason } => {
            varint::write(out, DISCONNECT);
            text::write_nbt(out, reason);
        }
        ServerPacket::LoginDisconnect { reason } => {
            varint::write(out, LOGIN_DISCONNECT);
            writer::write_string(out, &text::to_json(reason));
        }
    }
}
include!("server/decode_to_serverbound_server_packets_decode.rs");
