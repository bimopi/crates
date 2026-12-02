//! La puerta Bedrock sin socket: entra un datagrama, salen las respuestas.
//!
//! Flujo: ping sin conexión -> pong con el MOTD; `OpenConnectionRequest1/2` -> sus
//! respuestas (se fija el MTU); dentro de la conexión, `ConnectionRequest` ->
//! `ConnectionRequestAccepted`; y ya en la capa de juego `RequestNetworkSettings` ->
//! `NetworkSettings` (zlib) y `Login` -> el rechazo explicado, porque todavía no hay
//! traducción del mundo. Los marcos que llegan se confirman con ACK; los que se mandan
//! no se reenvían (todo lo que se manda cabe en pocos datagramas y la conexión se cierra).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crate::domain::raknet::*;

use super::bytes::{Bytes, ReadResult};
use super::frames::{encode_ack, encode_frame_set, parse_frame_set, Frame, Split};
use super::game::{decode_batch, encode_batch, network_settings, play_status, GamePacket};
use super::login::parse_login;

/// Sin datagramas en este tiempo, la conexión se olvida.
const PEER_TIMEOUT: Duration = Duration::from_secs(30);
/// Cabeceras de IP, UDP, RakNet y del marco que no caben en el MTU.
const FRAME_OVERHEAD: usize = 60;
const MIN_MTU: u16 = 400;
const MAX_MTU: u16 = 1400;
/// Trozos de un mensaje que se aceptan como mucho (y mensajes a medias por conexión).
const MAX_SPLIT_COUNT: u32 = 512;
const MAX_PENDING_SPLITS: usize = 4;

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub motd: String,
    pub max_players: i32,
    pub port: u16,
    /// Versión Java del servidor, para el mensaje.
    pub java_version: String,
    /// Protocolo y versión de Bedrock que se anuncian en la lista de servidores.
    pub advertised_protocol: i32,
    pub advertised_version: String,
    /// Mundo que se le dice al cliente en `StartGame`.
    pub seed: i64,
    pub difficulty: i32,
    pub level_name: String,
}

impl GatewayConfig {
    pub fn new(motd: &str, max_players: i32, port: u16, java_version: &str) -> Self {
        Self {
            motd: motd.to_owned(),
            max_players,
            port,
            java_version: java_version.to_owned(),
            // 2225 es el protocolo de Bedrock 26.60 a 26.62 (esquemas de Mojang de la 1.26.62).
            advertised_protocol: 2225,
            advertised_version: "1.26.62".to_owned(),
            seed: 0,
            difficulty: 1,
            level_name: "world".to_owned(),
        }
    }

    /// El mundo que se le dice al cliente en `StartGame`.
    pub fn with_world(mut self, seed: i64, difficulty: i32, level_name: &str) -> Self {
        self.seed = seed;
        self.difficulty = difficulty;
        self.level_name = level_name.to_owned();
        self
    }
}

struct Peer {
    mtu: u16,
    last_seen: Instant,
    send_sequence: u32,
    reliable_index: u32,
    order_index: u32,
    split_id: u16,
    splits: HashMap<u16, Vec<Option<Vec<u8>>>>,
    compression: bool,
    closing: bool,
}

impl Peer {
    fn new(mtu: u16, now: Instant) -> Self {
        Self {
            mtu,
            last_seen: now,
            send_sequence: 0,
            reliable_index: 0,
            order_index: 0,
            split_id: 0,
            splits: HashMap::new(),
            compression: false,
            closing: false,
        }
    }

    /// Mensaje fiable y ordenado, partido en trozos si no cabe en el MTU.
    fn send(&mut self, message: &[u8]) -> Vec<Vec<u8>> {
        let room = usize::from(self.mtu).saturating_sub(FRAME_OVERHEAD).max(64);
        let order_index = self.order_index;
        self.order_index += 1;
        let pieces: Vec<&[u8]> = message.chunks(room).collect();
        let split_id = self.split_id;
        if pieces.len() > 1 {
            self.split_id = self.split_id.wrapping_add(1);
        }
        let mut datagrams = Vec::new();
        for (index, piece) in pieces.iter().enumerate() {
            let frame = Frame {
                reliability: RELIABLE_ORDERED,
                reliable_index: self.reliable_index,
                order_index,
                split: (pieces.len() > 1).then_some(Split {
                    count: pieces.len() as u32,
                    id: split_id,
                    index: index as u32,
                }),
                body: piece.to_vec(),
            };
            self.reliable_index += 1;
            datagrams.push(encode_frame_set(self.send_sequence, &[frame]));
            self.send_sequence += 1;
        }
        datagrams
    }

    /// Junta los trozos de un mensaje; devuelve el mensaje cuando está entero.
    fn reassemble(&mut self, split: &Split, body: Vec<u8>) -> Option<Vec<u8>> {
        if split.count == 0 || split.count > MAX_SPLIT_COUNT || split.index >= split.count {
            return None;
        }
        if !self.splits.contains_key(&split.id) && self.splits.len() >= MAX_PENDING_SPLITS {
            return None;
        }
        let pieces = self
            .splits
            .entry(split.id)
            .or_insert_with(|| vec![None; split.count as usize]);
        if pieces.len() != split.count as usize {
            return None;
        }
        pieces[split.index as usize] = Some(body);
        if pieces.iter().any(Option::is_none) {
            return None;
        }
        let pieces = self.splits.remove(&split.id)?;
        Some(pieces.into_iter().flatten().flatten().collect())
    }
}

pub struct Gateway {
    config: GatewayConfig,
    guid: i64,
    peers: HashMap<SocketAddr, Peer>,
    /// Jugadores Java conectados, para el MOTD.
    pub online: i32,
}

impl Gateway {
    pub fn new(config: GatewayConfig, guid: i64) -> Self {
        Self {
            config,
            guid,
            peers: HashMap::new(),
            online: 0,
        }
    }

    pub fn connections(&self) -> usize {
        self.peers.len()
    }

    /// Respuestas a un datagrama (todas van a `from`).
    pub fn handle(&mut self, from: SocketAddr, datagram: &[u8], now: Instant) -> Vec<Vec<u8>> {
        self.peers
            .retain(|_, peer| now.duration_since(peer.last_seen) < PEER_TIMEOUT);
        let Some(&id) = datagram.first() else {
            return Vec::new();
        };
        let result = match id {
            UNCONNECTED_PING | UNCONNECTED_PING_OPEN => self.pong(datagram),
            OPEN_CONNECTION_REQUEST_1 => self.open_1(datagram),
            OPEN_CONNECTION_REQUEST_2 => self.open_2(from, datagram, now),
            FRAME_SET_FIRST..=FRAME_SET_LAST => self.frame_set(from, datagram, now),
            // Los acuses del cliente no cambian nada: no se reenvía.
            _ => Ok(Vec::new()),
        };
        result.unwrap_or_default()
    }

    fn pong(&self, datagram: &[u8]) -> ReadResult<Vec<Vec<u8>>> {
        let mut bytes = Bytes::new(datagram);
        bytes.u8()?;
        let time = bytes.i64_be()?;
        let motd = format!(
            "MCPE;{};{};{};{};{};{};Crate;Survival;1;{};{};",
            self.config.motd.replace(';', ","),
            self.config.advertised_protocol,
            self.config.advertised_version,
            self.online,
            self.config.max_players,
            self.guid,
            self.config.port,
            self.config.port,
        );
        let mut out = vec![UNCONNECTED_PONG];
        out.extend_from_slice(&time.to_be_bytes());
        out.extend_from_slice(&self.guid.to_be_bytes());
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&(motd.len() as u16).to_be_bytes());
        out.extend_from_slice(motd.as_bytes());
        Ok(vec![out])
    }

    fn open_1(&self, datagram: &[u8]) -> ReadResult<Vec<Vec<u8>>> {
        let mut bytes = Bytes::new(datagram);
        bytes.u8()?;
        if bytes.take(16)? != MAGIC {
            return Ok(Vec::new());
        }
        let protocol = bytes.u8()?;
        if protocol != RAKNET_PROTOCOL {
            let mut out = vec![INCOMPATIBLE_PROTOCOL, RAKNET_PROTOCOL];
            out.extend_from_slice(&MAGIC);
            out.extend_from_slice(&self.guid.to_be_bytes());
            return Ok(vec![out]);
        }
        // El cliente rellena hasta el MTU que prueba: cabeceras IP (20) y UDP (8) aparte.
        let mtu = (datagram.len() + 28).clamp(usize::from(MIN_MTU), usize::from(MAX_MTU)) as u16;
        let mut out = vec![OPEN_CONNECTION_REPLY_1];
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&self.guid.to_be_bytes());
        out.push(0); // sin seguridad
        out.extend_from_slice(&mtu.to_be_bytes());
        Ok(vec![out])
    }

    fn open_2(
        &mut self,
        from: SocketAddr,
        datagram: &[u8],
        now: Instant,
    ) -> ReadResult<Vec<Vec<u8>>> {
        let mut bytes = Bytes::new(datagram);
        bytes.u8()?;
        if bytes.take(16)? != MAGIC {
            return Ok(Vec::new());
        }
        skip_address(&mut bytes)?;
        let mtu = bytes.u16_be()?.clamp(MIN_MTU, MAX_MTU);
        self.peers.insert(from, Peer::new(mtu, now));
        let mut out = vec![OPEN_CONNECTION_REPLY_2];
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&self.guid.to_be_bytes());
        put_address(&mut out, from);
        out.extend_from_slice(&mtu.to_be_bytes());
        out.push(0); // sin cifrado
        Ok(vec![out])
    }

    fn frame_set(
        &mut self,
        from: SocketAddr,
        datagram: &[u8],
        now: Instant,
    ) -> ReadResult<Vec<Vec<u8>>> {
        let set = parse_frame_set(datagram)?;
        let Some(peer) = self.peers.get_mut(&from) else {
            return Ok(Vec::new());
        };
        peer.last_seen = now;
        let mut out = vec![encode_ack(&[set.sequence])];
        let mut messages = Vec::new();
        for frame in set.frames {
            match &frame.split {
                Some(split) => {
                    if let Some(message) = peer.reassemble(split, frame.body) {
                        messages.push(message);
                    }
                }
                None => messages.push(frame.body),
            }
        }
        for message in messages {
            out.extend(self.message(from, &message)?);
        }
        if self.peers.get(&from).is_some_and(|peer| peer.closing) {
            self.peers.remove(&from);
        }
        Ok(out)
    }

    fn message(&mut self, from: SocketAddr, message: &[u8]) -> ReadResult<Vec<Vec<u8>>> {
        let mut bytes = Bytes::new(message);
        let id = bytes.u8()?;
        let config = self.config.clone();
        let Some(peer) = self.peers.get_mut(&from) else {
            return Ok(Vec::new());
        };
        match id {
            CONNECTION_REQUEST => {
                bytes.i64_be()?; // guid del cliente
                let time = bytes.i64_be()?;
                let mut reply = vec![CONNECTION_REQUEST_ACCEPTED];
                put_address(&mut reply, from);
                reply.extend_from_slice(&0u16.to_be_bytes());
                for _ in 0..10 {
                    put_address(&mut reply, SocketAddr::from(([0, 0, 0, 0], 0)));
                }
                reply.extend_from_slice(&time.to_be_bytes());
                reply.extend_from_slice(&elapsed_millis().to_be_bytes());
                Ok(peer.send(&reply))
            }
            CONNECTED_PING => {
                let time = bytes.i64_be()?;
                let mut reply = vec![CONNECTED_PONG];
                reply.extend_from_slice(&time.to_be_bytes());
                reply.extend_from_slice(&elapsed_millis().to_be_bytes());
                Ok(peer.send(&reply))
            }
            DISCONNECTION_NOTIFICATION => {
                peer.closing = true;
                Ok(Vec::new())
            }
            GAME_PACKET => {
                let packets = decode_batch(message, peer.compression)?;
                let mut out = Vec::new();
                for packet in packets {
                    out.extend(game_packet(peer, &packet, &config));
                }
                Ok(out)
            }
            _ => Ok(Vec::new()),
        }
    }
}
include!("connection/reply_to_very_old_clients_are.rs");
