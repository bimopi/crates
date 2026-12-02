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

/// Respuesta de la capa de juego, igual por RakNet y por NetherNet.
pub struct GameReply {
    pub packets: Vec<GamePacket>,
    /// Si el lote de salida lleva el byte de compresión.
    pub compress: bool,
    /// Compresión de los lotes que lleguen después de esta respuesta.
    pub compression: bool,
    pub close: bool,
    pub note: Option<String>,
}

/// Ajustes de red y, en el login, el `PlayStatus` de éxito (el juego sigue por el puente).
pub fn reply(packet: &GamePacket, _config: &GatewayConfig, compression: bool) -> Option<GameReply> {
    match packet.id {
        REQUEST_NETWORK_SETTINGS => {
            let protocol = Bytes::new(&packet.body).i32_be().unwrap_or(0);
            if protocol < MIN_BEDROCK_PROTOCOL {
                return Some(GameReply {
                    packets: vec![play_status(PLAY_STATUS_FAILED_CLIENT)],
                    compress: false,
                    compression,
                    close: true,
                    note: Some(format!("Bedrock: protocolo {protocol}, demasiado viejo")),
                });
            }
            Some(GameReply {
                packets: vec![network_settings()],
                compress: false,
                compression: true,
                close: false,
                note: Some(format!("Bedrock: ajustes de red, protocolo {protocol}")),
            })
        }
        LOGIN => {
            let login = parse_login(&packet.body).ok();
            let name = login.as_ref().and_then(|login| login.name.clone());
            let protocol = login.as_ref().map(|login| login.protocol).unwrap_or(0);
            let who = name.clone().unwrap_or_else(|| "sin nombre".to_owned());
            // Ya no se echa al jugador: la sesión Java sigue detrás del puente.
            Some(GameReply {
                packets: vec![play_status(0)], // 0 = login correcto
                compress: true,
                compression,
                close: false,
                note: Some(format!("Bedrock: {who} (protocolo {protocol}) conectó")),
            })
        }
        _ => None,
    }
}

/// Paquetes de juego del cliente: ajustes de red y login.
fn game_packet(peer: &mut Peer, packet: &GamePacket, config: &GatewayConfig) -> Vec<Vec<u8>> {
    let Some(reply) = reply(packet, config, peer.compression) else {
        return Vec::new();
    };
    peer.compression = reply.compression;
    peer.closing = reply.close;
    peer.send(&encode_batch(&reply.packets, reply.compress))
}

fn elapsed_millis() -> i64 {
    // Solo se usa como reloj creciente de la conexión.
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

fn skip_address(bytes: &mut Bytes<'_>) -> ReadResult<()> {
    match bytes.u8()? {
        4 => {
            bytes.take(6)?;
        }
        _ => {
            bytes.take(2 + 2 + 4 + 16 + 4)?;
        }
    }
    Ok(())
}

/// Dirección de RakNet: IPv4 con los bytes invertidos, o la estructura `sockaddr_in6`.
fn put_address(out: &mut Vec<u8>, address: SocketAddr) {
    match address.ip() {
        IpAddr::V4(ip) => {
            out.push(4);
            out.extend(ip.octets().iter().map(|byte| !byte));
            out.extend_from_slice(&address.port().to_be_bytes());
        }
        IpAddr::V6(ip) => {
            out.push(6);
            out.extend_from_slice(&23u16.to_le_bytes());
            out.extend_from_slice(&address.port().to_be_bytes());
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&ip.octets());
            out.extend_from_slice(&0u32.to_be_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::bytes::put_var_u32;

    fn gateway() -> Gateway {
        Gateway::new(GatewayConfig::new("Crate", 20, 19132, "26.3"), 0x1234)
    }

    fn client() -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], 50000))
    }

    #[test]
    fn the_server_list_ping_gets_the_motd() {
        // Ping real: id, tiempo 1, magia y guid del cliente.
        let mut ping = vec![0x01, 0, 0, 0, 0, 0, 0, 0, 1];
        ping.extend_from_slice(&MAGIC);
        ping.extend_from_slice(&7i64.to_be_bytes());
        let out = gateway().handle(client(), &ping, Instant::now());
        let pong = &out[0];
        assert_eq!(pong[0], UNCONNECTED_PONG);
        assert_eq!(&pong[1..9], &1i64.to_be_bytes());
        assert_eq!(&pong[9..17], &0x1234i64.to_be_bytes());
        assert_eq!(&pong[17..33], &MAGIC);
        let motd = String::from_utf8(pong[35..].to_vec()).unwrap();
        assert!(
            motd.starts_with("MCPE;Crate;2225;1.26.62;0;20;4660;"),
            "{motd}"
        );
    }

    #[test]
    fn opening_a_connection_fixes_the_mtu_and_rejects_other_raknet_versions() {
        let mut gateway = gateway();
        let mut request = vec![OPEN_CONNECTION_REQUEST_1];
        request.extend_from_slice(&MAGIC);
        request.push(RAKNET_PROTOCOL);
        request.resize(1464 - 28, 0);
        let reply = &gateway.handle(client(), &request, Instant::now())[0];
        assert_eq!(reply[0], OPEN_CONNECTION_REPLY_1);
        assert_eq!(&reply[26..28], &1400u16.to_be_bytes());

        request[17] = 10;
        let reply = &gateway.handle(client(), &request, Instant::now())[0];
        assert_eq!(reply[..2], [INCOMPATIBLE_PROTOCOL, RAKNET_PROTOCOL]);

        let mut second = vec![OPEN_CONNECTION_REQUEST_2];
        second.extend_from_slice(&MAGIC);
        put_address(&mut second, SocketAddr::from(([127, 0, 0, 1], 19132)));
        second.extend_from_slice(&1200u16.to_be_bytes());
        second.extend_from_slice(&7i64.to_be_bytes());
        let reply = &gateway.handle(client(), &second, Instant::now())[0];
        assert_eq!(reply[0], OPEN_CONNECTION_REPLY_2);
        assert_eq!(gateway.connections(), 1);
        // Dirección del cliente con los bytes invertidos: 127.0.0.1 -> 80 ff ff fe.
        assert_eq!(reply[25..32], [4, 0x80, 0xff, 0xff, 0xfe, 0xc3, 0x50]);
    }

    /// Mensajes de juego de los datagramas que manda el servidor.
    fn received(datagrams: &[Vec<u8>]) -> Vec<Vec<u8>> {
        datagrams
            .iter()
            .filter(|d| (FRAME_SET_FIRST..=FRAME_SET_LAST).contains(&d[0]))
            .flat_map(|d| parse_frame_set(d).unwrap().frames)
            .map(|frame| frame.body)
            .collect()
    }

    fn send(gateway: &mut Gateway, sequence: u32, message: &[u8]) -> Vec<Vec<u8>> {
        let frame = Frame {
            reliability: RELIABLE_ORDERED,
            reliable_index: sequence,
            order_index: sequence,
            split: None,
            body: message.to_vec(),
        };
        gateway.handle(
            client(),
            &encode_frame_set(sequence, &[frame]),
            Instant::now(),
        )
    }

    #[test]
    fn a_bedrock_login_gets_play_status() {
        let mut gateway = gateway();
        let mut second = vec![OPEN_CONNECTION_REQUEST_2];
        second.extend_from_slice(&MAGIC);
        put_address(&mut second, SocketAddr::from(([127, 0, 0, 1], 19132)));
        second.extend_from_slice(&1400u16.to_be_bytes());
        second.extend_from_slice(&7i64.to_be_bytes());
        gateway.handle(client(), &second, Instant::now());

        let mut request = vec![CONNECTION_REQUEST];
        request.extend_from_slice(&7i64.to_be_bytes());
        request.extend_from_slice(&99i64.to_be_bytes());
        request.push(0);
        let out = send(&mut gateway, 0, &request);
        assert_eq!(out[0], encode_ack(&[0]));
        let accepted = &received(&out)[0];
        assert_eq!(accepted[0], CONNECTION_REQUEST_ACCEPTED);

        // RequestNetworkSettings, protocolo 800, sin comprimir.
        let out = send(
            &mut gateway,
            1,
            &[0xfe, 0x06, 0xc1, 0x01, 0x00, 0x00, 0x03, 0x20],
        );
        let settings = decode_batch(&received(&out)[0], false).unwrap();
        assert_eq!(settings[0].id, NETWORK_SETTINGS);

        // Login, ya comprimido (lote pequeño: sin comprimir, byte 0xff).
        let mut body = 800i32.to_be_bytes().to_vec();
        let chain = b"{\"chain\":[]}";
        let mut request = (chain.len() as u32).to_le_bytes().to_vec();
        request.extend_from_slice(chain);
        request.extend_from_slice(&0u32.to_le_bytes());
        put_var_u32(&mut body, request.len() as u32);
        body.extend_from_slice(&request);
        let batch = encode_batch(&[GamePacket { id: LOGIN, body }], true);
        let out = send(&mut gateway, 2, &batch);
        let messages = received(&out);
        let reply = decode_batch(&messages[0], true).unwrap();
        assert_eq!(reply[0].id, PLAY_STATUS);
        assert_eq!(reply[0].body, 0i32.to_be_bytes());
        // Ya no se desconecta: la sesión sigue por el puente.
        assert_eq!(gateway.connections(), 1);
    }

    #[test]
    fn big_messages_are_split_and_put_back_together() {
        let mut peer = Peer::new(400, Instant::now());
        let message: Vec<u8> = (0..1000u32).map(|i| i as u8).collect();
        let datagrams = peer.send(&message);
        assert!(datagrams.len() > 1);
        let mut other = Peer::new(400, Instant::now());
        let mut whole = None;
        for datagram in datagrams.iter().rev() {
            for frame in parse_frame_set(datagram).unwrap().frames {
                whole = other
                    .reassemble(frame.split.as_ref().unwrap(), frame.body)
                    .or(whole);
            }
        }
        assert_eq!(whole, Some(message));
    }

    #[test]
    fn very_old_clients_are_told_they_are_outdated() {
        let mut gateway = gateway();
        let mut second = vec![OPEN_CONNECTION_REQUEST_2];
        second.extend_from_slice(&MAGIC);
        put_address(&mut second, SocketAddr::from(([127, 0, 0, 1], 19132)));
        second.extend_from_slice(&1400u16.to_be_bytes());
        second.extend_from_slice(&7i64.to_be_bytes());
        gateway.handle(client(), &second, Instant::now());
        // Protocolo 600 (anterior a 1.20.60).
        let out = send(
            &mut gateway,
            0,
            &[0xfe, 0x06, 0xc1, 0x01, 0x00, 0x00, 0x02, 0x58],
        );
        let status = decode_batch(&received(&out)[0], false).unwrap();
        assert_eq!(status[0], play_status(PLAY_STATUS_FAILED_CLIENT));
    }
}
