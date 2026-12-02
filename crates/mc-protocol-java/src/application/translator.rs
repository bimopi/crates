//! Traducción paquete a paquete entre un cliente antiguo y el servidor 26.3.
//!
//! Un paquete entra sin marco (`id | campos`) y salen cero o más paquetes ya en el
//! protocolo del otro lado. Lo que no tiene traducción segura no se manda: mejor un
//! efecto que falta que un cliente que se cae por un campo mal leído.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::domain::packet_names::{
    id_of, name_of, CONFIGURATION_CLIENTBOUND_26_3, PLAY_CLIENTBOUND_26_3, PLAY_SERVERBOUND_26_3,
};
use crate::domain::version::{JavaTarget, SERVER_PROTOCOL, SERVER_VERSION_NAME};

use super::registries::RegistryMap;
use super::values::{hashed_stack_from_client, item_from_client};
use super::wire::{write_string, write_varint, Reader, WireResult};

/// Fase de la conexión: decide qué tabla de ids se usa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Handshake,
    Status,
    Login,
    Configuration,
    Play,
}

/// Teletransportes del servidor que el cliente aún no ha confirmado: 26.3 manda en
/// `ACCEPT_TELEPORTATION` la posición confirmada y 26.2 solo el id.
pub(crate) const REMEMBERED_TELEPORTS: usize = 16;

// Ordinales de `ServerboundPlayerActionPacket.Action`: 26.3 metió
// `CHANGE_DESTROY_DIRECTION` en el 1 (ViaVersion `EntityPacketRewriter26_3`).
const ACTION_CHANGE_DESTROY_DIRECTION: i32 = 1;

pub struct Translator {
    pub(crate) target: JavaTarget,
    pub(crate) phase: Phase,
    pub(crate) registry_maps: HashMap<String, RegistryMap>,
    pub(crate) teleports: VecDeque<(i32, [u8; 32])>,
    /// Paquetes del servidor que no se mandaron al cliente, por nombre: para el registro.
    pub dropped: BTreeMap<&'static str, u32>,
}

impl Translator {
    pub fn new(target: JavaTarget) -> Self {
        Self {
            target,
            phase: Phase::Handshake,
            registry_maps: HashMap::new(),
            teleports: VecDeque::new(),
            dropped: BTreeMap::new(),
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn target(&self) -> JavaTarget {
        self.target
    }

    pub(crate) fn note_dropped(&mut self, name: &'static str) {
        *self.dropped.entry(name).or_insert(0) += 1;
    }

    /// Paquete del cliente -> paquetes para el servidor (26.3).
    pub fn serverbound(&mut self, packet: &[u8]) -> WireResult<Vec<Vec<u8>>> {
        let mut reader = Reader::new(packet);
        let id = reader.varint()?;
        match self.phase {
            Phase::Handshake => self.handshake(id, &mut reader),
            Phase::Status => Ok(vec![packet.to_vec()]),
            Phase::Login => {
                // `LOGIN_ACKNOWLEDGED`: a partir de aquí, configuración.
                if id == 0x03 {
                    self.phase = Phase::Configuration;
                }
                Ok(vec![packet.to_vec()])
            }
            Phase::Configuration => self.configuration_serverbound(id, &mut reader, packet),
            Phase::Play => self.play_serverbound(id, &mut reader),
        }
    }

    fn handshake(&mut self, id: i32, reader: &mut Reader<'_>) -> WireResult<Vec<Vec<u8>>> {
        if id != 0x00 {
            return Ok(Vec::new());
        }
        let _protocol = reader.varint()?;
        let host = reader.string()?;
        let port = reader.take(2)?;
        let intent = reader.varint()?;
        self.phase = if intent == 1 {
            Phase::Status
        } else {
            Phase::Login
        };
        let mut out = vec![0x00];
        write_varint(&mut out, SERVER_PROTOCOL);
        write_string(&mut out, &host);
        out.extend_from_slice(port);
        write_varint(&mut out, intent);
        Ok(vec![out])
    }

    fn configuration_serverbound(
        &mut self,
        id: i32,
        reader: &mut Reader<'_>,
        packet: &[u8],
    ) -> WireResult<Vec<Vec<u8>>> {
        match id {
            // `FINISH_CONFIGURATION`: a partir de aquí, juego.
            0x03 => {
                self.phase = Phase::Play;
                Ok(vec![packet.to_vec()])
            }
            // `SELECT_KNOWN_PACKS`: si el cliente aceptó su `minecraft:core`, para la
            // sesión es el de 26.3 (las entradas ya van traducidas a las suyas).
            0x07 => {
                let count = reader.length()?;
                let mut has_core = false;
                for _ in 0..count {
                    let namespace = reader.string()?;
                    let pack = reader.string()?;
                    let version = reader.string()?;
                    if namespace == "minecraft"
                        && pack == "core"
                        && self
                            .target
                            .known_pack_versions()
                            .contains(&version.as_str())
                    {
                        has_core = true;
                    }
                }
                let mut out = vec![0x07];
                if has_core {
                    write_varint(&mut out, 1);
                    write_string(&mut out, "minecraft");
                    write_string(&mut out, "core");
                    write_string(&mut out, SERVER_VERSION_NAME);
                } else {
                    write_varint(&mut out, 0);
                }
                Ok(vec![out])
            }
            _ => Ok(vec![packet.to_vec()]),
        }
    }

    fn play_serverbound(&mut self, id: i32, reader: &mut Reader<'_>) -> WireResult<Vec<Vec<u8>>> {
        let Some(name) = name_of(self.target.play_serverbound(), id) else {
            return Ok(Vec::new());
        };
        let tables = self.target.tables();
        let mut body = Vec::new();
        let name = match name {
            "ACCEPT_TELEPORTATION" => {
                let teleport = reader.varint()?;
                write_varint(&mut body, teleport);
                // Posición y giro que se mandaron con ese id (26.3 los repite).
                let remembered = self
                    .teleports
                    .iter()
                    .find(|(sent, _)| *sent == teleport)
                    .map(|(_, position)| *position)
                    .unwrap_or([0; 32]);
                body.extend_from_slice(&remembered);
                "ACCEPT_TELEPORTATION"
            }
            "PLAYER_ACTION" => {
                let action = reader.varint()?;
                let action = if action >= ACTION_CHANGE_DESTROY_DIRECTION {
                    action + 1
                } else {
                    action
                };
                write_varint(&mut body, action);
                body.extend_from_slice(reader.rest());
                "PLAYER_ACTION"
            }
            // 26.3 cambió el golpe al aire por `PUNCH`, sin mano.
            "SWING" => "PUNCH",
            // El modo espectador de 26.2 no se traduce: no hay espectador en el servidor.
            "SPECTATE_ENTITY" => return Ok(Vec::new()),
            "SET_CREATIVE_MODE_SLOT" => {
                body.extend_from_slice(reader.take(2)?);
                item_from_client(reader, &mut body, tables)?;
                "SET_CREATIVE_MODE_SLOT"
            }
            "CONTAINER_CLICK" => {
                write_varint(&mut body, reader.varint()?); // contenedor
                write_varint(&mut body, reader.varint()?); // estado
                body.extend_from_slice(reader.take(3)?); // casilla y botón
                write_varint(&mut body, reader.varint()?); // tipo de clic
                let changed = reader.length()?;
                write_varint(&mut body, changed as i32);
                for _ in 0..changed {
                    body.extend_from_slice(reader.take(2)?);
                    hashed_stack_from_client(reader, &mut body, tables)?;
                }
                hashed_stack_from_client(reader, &mut body, tables)?;
                "CONTAINER_CLICK"
            }
            "CONFIGURATION_ACKNOWLEDGED" => {
                self.phase = Phase::Configuration;
                "CONFIGURATION_ACKNOWLEDGED"
            }
            other => {
                body.extend_from_slice(reader.rest());
                other
            }
        };
        let Some(server_id) = id_of(PLAY_SERVERBOUND_26_3, name) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::with_capacity(body.len() + 2);
        write_varint(&mut out, server_id);
        out.extend_from_slice(&body);
        Ok(vec![out])
    }

    /// Paquete del servidor (26.3) -> paquetes para el cliente.
    pub fn clientbound(&mut self, packet: &[u8]) -> WireResult<Vec<Vec<u8>>> {
        let mut reader = Reader::new(packet);
        let id = reader.varint()?;
        match self.phase {
            Phase::Handshake => Ok(vec![packet.to_vec()]),
            Phase::Status => Ok(vec![self.status_clientbound(id, packet)]),
            Phase::Login => self.login_clientbound(id, &mut reader, packet),
            Phase::Configuration => {
                let Some(name) = name_of(CONFIGURATION_CLIENTBOUND_26_3, id) else {
                    return Ok(Vec::new());
                };
                self.configuration_clientbound(name, &mut reader)
            }
            Phase::Play => {
                let Some(name) = name_of(PLAY_CLIENTBOUND_26_3, id) else {
                    return Ok(Vec::new());
                };
                self.play_clientbound(name, &mut reader)
            }
        }
    }

    /// La respuesta de estado dice el protocolo del servidor: el cliente viejo la
    /// marcaría como incompatible. Se le pone el suyo, porque sí se traduce.
    fn status_clientbound(&self, id: i32, packet: &[u8]) -> Vec<u8> {
        if id != 0x00 {
            return packet.to_vec();
        }
        let mut reader = Reader::new(packet);
        let _ = reader.varint();
        let Ok(json) = reader.string() else {
            return packet.to_vec();
        };
        let json = json.replace(
            &format!("\"protocol\":{SERVER_PROTOCOL}"),
            &format!("\"protocol\":{}", self.target.protocol()),
        );
        let mut out = vec![0x00];
        write_string(&mut out, &json);
        out
    }

    fn login_clientbound(
        &mut self,
        id: i32,
        reader: &mut Reader<'_>,
        packet: &[u8],
    ) -> WireResult<Vec<Vec<u8>>> {
        // `LOGIN_FINISHED`: uuid, nombre, propiedades y, desde 26.2, el id de sesión.
        if id == 0x02 && !self.target.login_finished_has_session_id() {
            let uuid = reader.take(16)?;
            let name = reader.string()?;
            let properties = reader.length()?;
            let mut out = vec![0x02];
            out.extend_from_slice(uuid);
            write_string(&mut out, &name);
            write_varint(&mut out, properties as i32);
            for _ in 0..properties {
                write_string(&mut out, &reader.string()?);
                write_string(&mut out, &reader.string()?);
                let signed = reader.bool()?;
                out.push(u8::from(signed));
                if signed {
                    write_string(&mut out, &reader.string()?);
                }
            }
            return Ok(vec![out]);
        }
        Ok(vec![packet.to_vec()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handshake(protocol: i32, intent: i32) -> Vec<u8> {
        let mut out = vec![0x00];
        write_varint(&mut out, protocol);
        write_string(&mut out, "localhost");
        out.extend_from_slice(&25565u16.to_be_bytes());
        write_varint(&mut out, intent);
        out
    }

    #[test]
    fn the_handshake_is_rewritten_to_the_server_protocol() {
        let mut translator = Translator::new(JavaTarget::V26_2);
        let out = translator.serverbound(&handshake(776, 2)).unwrap();
        assert_eq!(out, vec![handshake(777, 2)]);
        assert_eq!(translator.phase(), Phase::Login);
    }

    #[test]
    fn the_status_shows_the_client_protocol() {
        let mut translator = Translator::new(JavaTarget::V26_1);
        translator.serverbound(&handshake(775, 1)).unwrap();
        let mut status = vec![0x00];
        write_string(
            &mut status,
            "{\"version\":{\"name\":\"26.3\",\"protocol\":777}}",
        );
        let out = translator.clientbound(&status).unwrap();
        let mut expected = vec![0x00];
        write_string(
            &mut expected,
            "{\"version\":{\"name\":\"26.3\",\"protocol\":775}}",
        );
        assert_eq!(out, vec![expected]);
    }

    #[test]
    fn known_packs_of_the_client_become_the_26_3_core() {
        let mut translator = Translator::new(JavaTarget::V26_1);
        translator.phase = Phase::Configuration;
        let mut reply = vec![0x07];
        write_varint(&mut reply, 1);
        write_string(&mut reply, "minecraft");
        write_string(&mut reply, "core");
        write_string(&mut reply, "26.1.2");
        let out = translator.serverbound(&reply).unwrap();
        let mut expected = vec![0x07];
        write_varint(&mut expected, 1);
        write_string(&mut expected, "minecraft");
        write_string(&mut expected, "core");
        write_string(&mut expected, "26.3");
        assert_eq!(out, vec![expected]);
    }

    #[test]
    fn play_serverbound_ids_shift_around_the_new_punch_packet() {
        let mut translator = Translator::new(JavaTarget::V26_2);
        translator.phase = Phase::Play;
        // USE_ITEM_ON es el 66 en 26.2 y el 0x42 en 26.3; el resto va igual.
        let mut packet = vec![66, 0x00];
        packet.extend_from_slice(&[1, 2, 3]);
        let out = translator.serverbound(&packet).unwrap();
        assert_eq!(out, vec![vec![0x42, 0x00, 1, 2, 3]]);
        // SWING (63, con la mano) pasa a PUNCH (46, sin campos).
        assert_eq!(translator.serverbound(&[63, 0]).unwrap(), vec![vec![46]]);
        // Acción 2 de 26.2 (parar de romper) es la 3 en 26.3.
        let out = translator
            .serverbound(&[41, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
            .unwrap();
        assert_eq!(out[0][..2], [0x29, 3]);
    }
}
