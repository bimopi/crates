//! `BedrockBridge`: un `Transport` delante de la sesión Java.
//!
//! El hilo de Tokio sigue leyendo el `NetherNetStream` y lo alimenta con `push_packets`;
//! el hilo de la sesión bloquea en `Transport::read`, que le entrega marcos Java 26.3.
//! `Transport::write_all` recibe lo que manda `Session::send`, lo traduce y lo saca por el
//! canal hacia Tokio, que lo escribe en el stream. La sesión no se entera de nada.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use mc_network::application::codec::frame;
use mc_network::ports::transport::Received;
use mc_network::ports::Transport;
use tokio::sync::mpsc::UnboundedSender;

use crate::application::game::{decode_packets, encode_packets, GamePacket};
use crate::application::translate::{self, PlayConfig, PlayState};

/// Cuánto espera `read` a que llegue algo antes de devolver `Idle` (y dejar tickear a la sesión).
const READ_POLL: Duration = Duration::from_millis(10);

/// Mensajes ya listos para el stream, en crudo (sin el `0xFE` de RakNet).
pub type BedrockOutbox = UnboundedSender<Vec<u8>>;

pub struct BedrockBridge {
    inner: Arc<Inner>,
}

impl Clone for BedrockBridge {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

struct Inner {
    /// Marcos Java que `read` aún no ha entregado (cuerpos sin enmarcar).
    java_in: Mutex<Incoming>,
    ready: Condvar,
    /// Mensajes de Bedrock listos para escribir en el NetherNetStream.
    bedrock_out: BedrockOutbox,
    peer: Option<String>,
    state: Mutex<PlayState>,
}

#[derive(Default)]
struct Incoming {
    pending: VecDeque<Vec<u8>>,
    /// Bytes de un marco a medias que `read` ya empezó a entregar.
    carry: Vec<u8>,
    closed: bool,
}

impl BedrockBridge {
    pub fn new(peer: Option<String>, bedrock_out: BedrockOutbox, config: PlayConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                java_in: Mutex::new(Incoming::default()),
                ready: Condvar::new(),
                bedrock_out,
                peer,
                state: Mutex::new(PlayState::new(config)),
            }),
        }
    }

    /// Encola los seis paquetes del login Java inventado, en orden, antes de cualquier
    /// movimiento.
    pub fn begin_login(&self, name: &str, view_distance: i32) {
        let mut incoming = self.inner.java_in.lock().unwrap();
        for payload in translate::login_payloads(name, view_distance) {
            incoming.pending.push_back(payload);
        }
        self.inner.ready.notify_all();
    }

    /// Alimenta el puente con un lote codificado.
    pub fn push_bedrock(&self, message: &[u8]) {
        let packets = match decode_packets(message, true, false) {
            Ok(packets) => packets,
            Err(_) => return,
        };
        self.push_packets(&packets);
    }

    /// El gateway ya descomprimió y separó estos paquetes; no volver a codificarlos.
    pub(super) fn push_packets(&self, packets: &[GamePacket]) {
        let mut payloads = Vec::new();
        {
            let mut state = self.inner.state.lock().unwrap();
            for packet in packets {
                match translate::to_java(packet, &mut state) {
                    Ok(frames) => {
                        for frame in frames {
                            if let Some((payload, _)) = frame::decode(&frame).ok().flatten() {
                                payloads.push(payload);
                            }
                        }
                    }
                    Err(translate::TranslateError::Unsupported { id }) => {
                        *state.ignored.entry(id).or_insert(0) += 1;
                    }
                    Err(translate::TranslateError::Malformed) => {}
                }
            }
            let outbound = std::mem::take(&mut state.outbound);
            for packet in outbound {
                let _ = self
                    .inner
                    .bedrock_out
                    .send(encode_packets(&[packet], true, false));
            }
        }
        if payloads.is_empty() {
            return;
        }
        let mut incoming = self.inner.java_in.lock().unwrap();
        for payload in payloads {
            incoming.pending.push_back(payload);
        }
        self.inner.ready.notify_all();
    }

    /// Avisos de traducción pendientes (un paquete que el cliente rechazó).
    pub fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut self.inner.state.lock().unwrap().notes)
    }

    /// El otro extremo se fue: `read` devolverá `Closed` y la sesión termina.
    pub fn close(&self) {
        self.inner.java_in.lock().unwrap().closed = true;
        self.inner.ready.notify_all();
    }

    /// Paquetes Bedrock que no se tradujeron, contados por id (para el registro).
    pub fn ignored(&self) -> Vec<(u32, u32)> {
        self.inner
            .state
            .lock()
            .unwrap()
            .ignored
            .iter()
            .map(|(id, count)| (*id, *count))
            .collect()
    }

    /// Deja el estado en juego y con `StartGame` ya mandado. Solo para pruebas.
    #[cfg(test)]
    pub(crate) fn force_started(&self) {
        let mut state = self.inner.state.lock().unwrap();
        state.phase = translate::Phase::Play;
        state.started = true;
    }
}

impl Transport for BedrockBridge {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<Received> {
        let compression = self.inner.state.lock().unwrap().compression;
        let mut incoming = self.inner.java_in.lock().unwrap();
        loop {
            if !incoming.carry.is_empty() {
                let count = incoming.carry.len().min(buf.len());
                buf[..count].copy_from_slice(&incoming.carry[..count]);
                incoming.carry.drain(..count);
                return Ok(Received::Bytes(count));
            }
            if let Some(payload) = incoming.pending.pop_front() {
                incoming.carry = if compression {
                    frame::encode_compressed(&payload)
                } else {
                    frame::encode(&payload)
                };
                continue;
            }
            if incoming.closed {
                return Ok(Received::Closed);
            }
            let (guard, timeout) = self
                .inner
                .ready
                .wait_timeout(incoming, READ_POLL)
                .unwrap_or_else(|poison| poison.into_inner());
            incoming = guard;
            if timeout.timed_out() && incoming.pending.is_empty() && incoming.carry.is_empty() {
                return Ok(Received::Idle);
            }
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut state = self.inner.state.lock().unwrap();
        let mut rest = bytes;
        while !rest.is_empty() {
            let decoded = if state.compression {
                frame::decode_compressed(rest)
            } else {
                frame::decode(rest)
            };
            let Ok(Some((payload, consumed))) = decoded else {
                break;
            };
            rest = &rest[consumed..];
            if state.phase == translate::Phase::Play && payload.first() == Some(&0x49) {
                use mc_network::application::codec::{
                    packet::decode_clientbound_id, reader::Reader, varint,
                };
                use mc_network::domain::ClientboundPacket;

                if let Ok(Some(ClientboundPacket::PlayerPosition { teleport_id, .. })) =
                    decode_clientbound_id(0x49, &mut Reader::new(&payload[1..]))
                {
                    // El cliente Java local confirma incluso si la posición no cambió.
                    let mut reply = vec![0x00];
                    varint::write(&mut reply, teleport_id);
                    self.inner.java_in.lock().unwrap().pending.push_back(reply);
                    self.inner.ready.notify_all();
                }
            }
            // El puente es el cliente Java local: Bedrock no recibe este keepalive.
            if state.phase == translate::Phase::Play && payload.len() == 9 && payload[0] == 0x2d {
                let mut reply = payload;
                reply[0] = 0x1c;
                self.inner.java_in.lock().unwrap().pending.push_back(reply);
                self.inner.ready.notify_all();
                continue;
            }
            for message in java_frame_to_bedrock(&payload, &mut state) {
                // Si el otro lado ya cerró, el `send` falla y se ignora.
                let _ = self.inner.bedrock_out.send(message);
            }
        }
        Ok(())
    }

    fn peer_address(&self) -> Option<String> {
        self.inner.peer.clone()
    }
}

/// Un marco Java ya desempaquetado -> mensajes de Bedrock para el stream.
fn java_frame_to_bedrock(payload: &[u8], state: &mut PlayState) -> Vec<Vec<u8>> {
    let Some((id, used)) = mc_network::application::codec::varint::read(payload)
        .ok()
        .flatten()
    else {
        return Vec::new();
    };
    let body = &payload[used..];
    match translate::to_bedrock(id, body, state) {
        Ok(packets) => packets
            .into_iter()
            .map(|packet| encode_packets(&[packet], true, false))
            .collect(),
        _ => Vec::new(),
    }
}

/// Un mensaje de Bedrock reensamblado -> cuerpos Java para `read`.
#[allow(dead_code)]
fn bedrock_batch_to_java(message: &[u8], state: &mut PlayState) -> Vec<Vec<u8>> {
    let Ok(packets) = decode_packets(message, true, false) else {
        return Vec::new();
    };
    let mut payloads = Vec::new();
    for packet in &packets {
        match translate::to_java(packet, state) {
            Ok(frames) => payloads.extend(frames.into_iter().filter_map(|frame| {
                frame::decode(&frame)
                    .ok()
                    .flatten()
                    .map(|(payload, _)| payload)
            })),
            Err(translate::TranslateError::Unsupported { id }) => {
                *state.ignored.entry(id).or_insert(0) += 1;
            }
            Err(translate::TranslateError::Malformed) => {}
        }
    }
    payloads
}

/// Lote Bedrock ya codificado a partir de paquetes (para las pruebas y el gateway).
pub fn encode_bedrock(packets: &[GamePacket]) -> Vec<u8> {
    encode_packets(packets, true, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_network::application::codec::packet::encode_clientbound;
    use mc_network::domain::{light::ChunkLight, ClientboundPacket};
    use mc_network::ports::JsonEncoder;

    struct Enc;
    impl JsonEncoder for Enc {
        fn status(&self, _: &mc_network::domain::ServerStatus) -> String {
            String::new()
        }
        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    fn config() -> PlayConfig {
        PlayConfig {
            seed: 1,
            level_name: "Crate".to_owned(),
            difficulty: 1,
            view_distance: 8,
        }
    }

    /// Lee el primer `LevelChunk` de los mensajes que el puente mandó y devuelve el
    /// primer subchunk (a partir de su cabecera de almacenamiento).
    fn first_subchunk(messages: &[Vec<u8>]) -> Vec<u8> {
        for message in messages {
            let packets = decode_packets(message, true, false).unwrap();
            for packet in packets {
                if packet.id != crate::application::play::ids::LEVEL_CHUNK {
                    continue;
                }
                // El payload empieza por la versión (9), el número de capas (1) y el
                // índice Y del primer subchunk; se busca ese arranque y se salta a la cabecera.
                for at in 0..packet.body.len().saturating_sub(4) {
                    if packet.body[at] == 9
                        && packet.body[at + 1] == 1
                        && packet.body[at + 3] & 1 == 1
                        && matches!(packet.body[at + 3] >> 1, 0 | 1 | 2 | 4 | 8 | 16)
                    {
                        return packet.body[at + 3..].to_vec();
                    }
                }
            }
        }
        panic!("no llegó ningún LevelChunk");
    }

    #[test]
    fn un_chunk_de_piedra_entrega_un_subchunk_de_piedra() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let bridge = BedrockBridge::new(Some("127.0.0.1".to_owned()), tx, config());
        bridge.force_started();

        // Una sección de piedra en y = -64 (sección 0) y el resto aire.
        let mut states = vec![0i32; 24 * 4096];
        let stone = crate::domain::blocks::BlockMap::shared().stone_java();
        for cell in states.iter_mut().take(4096) {
            *cell = stone;
        }
        let biomes = [1i32; 16];
        let packet = ClientboundPacket::LevelChunkWithLight {
            x: 0,
            z: 0,
            biomes,
            block_states: states,
            light: ChunkLight {
                sky: vec![[0u8; 2048]; 26],
                block: vec![[0u8; 2048]; 26],
            },
        };
        let payload = encode_clientbound(&packet, &Enc).unwrap();
        let mut bridge = bridge;
        bridge.write_all(&frame::encode(&payload)).unwrap();

        let mut messages = Vec::new();
        while let Ok(message) = rx.try_recv() {
            messages.push(message);
        }
        let storage = first_subchunk(&messages);
        // El almacenamiento de una sección de un solo tipo: cabecera con 0 bits y el
        // runtime id de piedra.
        assert_eq!(storage[0], 0x01);
        let expected = crate::domain::blocks::BlockMap::shared().stone();
        let (value, _) = mc_network::application::codec::varint::read(&storage[1..])
            .unwrap()
            .unwrap();
        let value = ((value as u32) >> 1) ^ (0u32.wrapping_sub(value as u32 & 1));
        assert_eq!(value, expected);
    }

    #[test]
    fn un_paquete_desconocido_no_cierra_la_sesion() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let bridge = BedrockBridge::new(None, tx, config());
        // Un lote con un paquete de id 0x3ff (fuera de la tabla).
        let batch = encode_packets(
            &[GamePacket {
                id: 0x3ff,
                body: vec![],
            }],
            true,
            false,
        );
        bridge.push_bedrock(&batch);
        assert_eq!(bridge.ignored(), vec![(0x3ff, 1)]);
    }

    #[test]
    fn el_login_entrega_los_seis_marcos_java_sin_desconectar() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut bridge = BedrockBridge::new(None, tx, config());
        bridge.begin_login("Steve", 8);
        let mut payloads = Vec::new();
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        for _ in 0..6 {
            // Sin compresión al principio: los dos primeros marcos van sin comprimir.
            loop {
                match bridge.read(&mut chunk).unwrap() {
                    Received::Bytes(read) => {
                        buffer.extend_from_slice(&chunk[..read]);
                        break;
                    }
                    Received::Idle => continue,
                    Received::Closed => panic!("no debía cerrar"),
                }
            }
            let (payload, used) = frame::decode(&buffer).unwrap().expect("marco entero");
            buffer.drain(..used);
            payloads.push(payload);
        }
        // El primero es Intention (id 0x00) y el segundo LoginHello; el tercero
        // LoginAcknowledged (0x03).
        assert_eq!(payloads[0][0], 0x00);
        assert_eq!(payloads[1][0], 0x00);
        assert_eq!(payloads[2][0], 0x03);
        // Los seis se entregaron sin poner `closed`.
        assert_eq!(bridge.ignored().len(), 0);
    }
}
