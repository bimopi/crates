//! Capa de juego de Bedrock: el lote `0xFE` y los primeros paquetes de la sesión.
//!
//! Un lote: `0xFE | [algoritmo de compresión, tras los ajustes de red] | datos`. Los
//! datos (ya descomprimidos) son paquetes con longitud VarInt; cada paquete empieza
//! con una cabecera VarInt cuyos 10 bits bajos son el id.

use std::io::{Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;

use crate::domain::raknet::{
    COMPRESSION_NONE, COMPRESSION_THRESHOLD, COMPRESSION_ZLIB, DISCONNECT, GAME_PACKET,
    NETWORK_SETTINGS, PLAY_STATUS,
};

use super::bytes::{put_string, put_var_i32, put_var_u32, Bytes, ReadResult, Truncated};

/// Tope de un lote descomprimido.
const MAX_BATCH: usize = 16 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GamePacket {
    pub id: u32,
    pub body: Vec<u8>,
}

/// Paquetes de un lote RakNet (`0xFE` delante). `compressed` dice si ya se negoció la compresión.
pub fn decode_batch(payload: &[u8], compressed: bool) -> ReadResult<Vec<GamePacket>> {
    decode_packets(payload, compressed, true)
}

/// Paquetes de un lote. `prefixed` es el `0xFE` de RakNet; NetherNet no lo lleva.
pub fn decode_packets(
    payload: &[u8],
    compressed: bool,
    prefixed: bool,
) -> ReadResult<Vec<GamePacket>> {
    let mut bytes = Bytes::new(payload);
    if prefixed && bytes.u8()? != GAME_PACKET {
        return Err(Truncated);
    }
    let data = if compressed {
        match bytes.u8()? {
            COMPRESSION_ZLIB => {
                let mut out = Vec::new();
                DeflateDecoder::new(bytes.rest())
                    .take(MAX_BATCH as u64)
                    .read_to_end(&mut out)
                    .map_err(|_| Truncated)?;
                out
            }
            COMPRESSION_NONE => bytes.rest().to_vec(),
            // Snappy u otro: no se negocia nunca, así que no llega.
            _ => return Err(Truncated),
        }
    } else {
        bytes.rest().to_vec()
    };
    let mut packets = Vec::new();
    let mut bytes = Bytes::new(&data);
    while !bytes.is_empty() {
        let length = bytes.var_u32()? as usize;
        let mut packet = Bytes::new(bytes.take(length)?);
        let header = packet.var_u32()?;
        packets.push(GamePacket {
            id: header & 0x3ff,
            body: packet.rest().to_vec(),
        });
    }
    Ok(packets)
}

/// Un lote RakNet con estos paquetes, comprimido si ya se negoció y pasa del umbral.
pub fn encode_batch(packets: &[GamePacket], compressed: bool) -> Vec<u8> {
    encode_packets(packets, compressed, true)
}

/// Igual que `encode_batch`. Sin `prefixed`, el lote es el de NetherNet (sin `0xFE`).
pub fn encode_packets(packets: &[GamePacket], compressed: bool, prefixed: bool) -> Vec<u8> {
    let mut data = Vec::new();
    for packet in packets {
        let mut encoded = Vec::new();
        put_var_u32(&mut encoded, packet.id);
        encoded.extend_from_slice(&packet.body);
        put_var_u32(&mut data, encoded.len() as u32);
        data.extend_from_slice(&encoded);
    }
    let mut out = Vec::new();
    if prefixed {
        out.push(GAME_PACKET);
    }
    if !compressed {
        out.extend_from_slice(&data);
    } else if data.len() < usize::from(COMPRESSION_THRESHOLD) {
        out.push(COMPRESSION_NONE);
        out.extend_from_slice(&data);
    } else {
        out.push(COMPRESSION_ZLIB);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        let _ = encoder.write_all(&data);
        out.extend_from_slice(&encoder.finish().unwrap_or_default());
    }
    out
}

/// `NetworkSettings`: umbral, zlib, sin limitación de cliente.
pub fn network_settings() -> GamePacket {
    let mut body = Vec::new();
    body.extend_from_slice(&COMPRESSION_THRESHOLD.to_le_bytes());
    body.extend_from_slice(&u16::from(COMPRESSION_ZLIB).to_le_bytes());
    body.push(0); // limitación del cliente
    body.push(0); // umbral de la limitación
    body.extend_from_slice(&0f32.to_le_bytes());
    GamePacket {
        id: NETWORK_SETTINGS,
        body,
    }
}

/// `PlayStatus` con un estado (1: cliente viejo, 2: servidor viejo).
pub fn play_status(status: i32) -> GamePacket {
    GamePacket {
        id: PLAY_STATUS,
        body: status.to_be_bytes().to_vec(),
    }
}

/// `Disconnect` con un mensaje visible (razón 0 = desconocida, mensaje y su versión filtrada).
pub fn disconnect(message: &str) -> GamePacket {
    let mut body = Vec::new();
    put_var_i32(&mut body, 0);
    body.push(0); // no ocultar la pantalla
    put_string(&mut body, message);
    put_string(&mut body, message);
    GamePacket {
        id: DISCONNECT,
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::raknet::REQUEST_NETWORK_SETTINGS;

    #[test]
    fn the_first_request_of_a_client_is_read() {
        // RequestNetworkSettings del protocolo 766 (0x2fe), tal y como llega: sin compresión.
        let batch = [0xfe, 0x06, 0xc1, 0x01, 0x00, 0x00, 0x02, 0xfe];
        let packets = decode_batch(&batch, false).unwrap();
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].id, REQUEST_NETWORK_SETTINGS);
        assert_eq!(
            i32::from_be_bytes(packets[0].body[..4].try_into().unwrap()),
            766
        );
    }

    #[test]
    fn batches_roundtrip_with_and_without_compression() {
        let packets = vec![network_settings(), disconnect(&"x".repeat(600))];
        for compressed in [false, true] {
            let batch = encode_batch(&packets, compressed);
            assert_eq!(decode_batch(&batch, compressed).unwrap(), packets);
        }
        let small = encode_batch(&[play_status(1)], true);
        assert_eq!(small, vec![0xfe, 0xff, 5, 0x02, 0, 0, 0, 1]);
    }

    #[test]
    fn a_nethernet_batch_has_no_raknet_prefix() {
        let batch = [0x06, 0xc1, 0x01, 0x00, 0x00, 0x08, 0xb1];
        let packets = decode_packets(&batch, false, false).unwrap();
        assert_eq!(packets[0].id, REQUEST_NETWORK_SETTINGS);
        assert_eq!(
            i32::from_be_bytes(packets[0].body[..4].try_into().unwrap()),
            2225
        );
        let encoded = encode_packets(&packets, false, false);
        assert_eq!(encoded, batch);
    }
}
