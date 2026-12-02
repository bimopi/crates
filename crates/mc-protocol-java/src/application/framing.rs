//! Marcos del protocolo Java: `longitud | paquete`, o con compresión
//! `longitud | longitud_sin_comprimir | datos` (0 = sin comprimir).

use std::io::{Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::wire::{write_varint, WireError, WireResult};

/// Tope de vanilla para un marco (3 bytes de VarInt).
pub const MAX_FRAME_LENGTH: usize = (1 << 21) - 1;
/// Tope de un paquete descomprimido (vanilla: 8 MiB).
const MAX_UNCOMPRESSED: usize = 8 << 20;

/// Lee un VarInt del principio de `input`: `None` si aún no ha llegado entero.
fn peek_varint(input: &[u8]) -> WireResult<Option<(usize, usize)>> {
    let mut value: u32 = 0;
    for (index, byte) in input.iter().take(5).enumerate() {
        value |= u32::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            return Ok(Some((value as usize, index + 1)));
        }
    }
    if input.len() >= 5 {
        return Err(WireError::BadVarInt);
    }
    Ok(None)
}

/// Saca el siguiente paquete completo de `input`: el paquete y los bytes consumidos.
pub fn next_packet(input: &[u8], compressed: bool) -> WireResult<Option<(Vec<u8>, usize)>> {
    let Some((length, header)) = peek_varint(input)? else {
        return Ok(None);
    };
    if length == 0 || length > MAX_FRAME_LENGTH {
        return Err(WireError::Untranslatable("marco de tamaño no válido"));
    }
    let end = header + length;
    if input.len() < end {
        return Ok(None);
    }
    let body = &input[header..end];
    if !compressed {
        return Ok(Some((body.to_vec(), end)));
    }
    let Some((data_length, data_header)) = peek_varint(body)? else {
        return Err(WireError::UnexpectedEnd);
    };
    let data = &body[data_header..];
    if data_length == 0 {
        return Ok(Some((data.to_vec(), end)));
    }
    if data_length > MAX_UNCOMPRESSED {
        return Err(WireError::Untranslatable(
            "paquete descomprimido demasiado grande",
        ));
    }
    let mut decoder = ZlibDecoder::new(data).take(data_length as u64 + 1);
    let mut out = Vec::with_capacity(data_length);
    decoder
        .read_to_end(&mut out)
        .map_err(|_| WireError::Untranslatable("compresión no válida"))?;
    if out.len() != data_length {
        return Err(WireError::Untranslatable("compresión no válida"));
    }
    Ok(Some((out, end)))
}

/// Enmarca un paquete. Con compresión, los que llegan a `threshold` bytes se comprimen.
pub fn frame(packet: &[u8], compression: Option<usize>) -> Vec<u8> {
    let mut body = Vec::with_capacity(packet.len() + 5);
    match compression {
        None => body.extend_from_slice(packet),
        Some(threshold) if packet.len() < threshold => {
            write_varint(&mut body, 0);
            body.extend_from_slice(packet);
        }
        Some(_) => {
            write_varint(&mut body, packet.len() as i32);
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            // Escribir en memoria no falla.
            let _ = encoder.write_all(packet);
            body.extend_from_slice(&encoder.finish().unwrap_or_default());
        }
    }
    let mut out = Vec::with_capacity(body.len() + 5);
    write_varint(&mut out, body.len() as i32);
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_frames_wait_until_they_are_whole() {
        let framed = frame(&[0x00, 0x2a], None);
        assert_eq!(framed, vec![2, 0x00, 0x2a]);
        assert_eq!(next_packet(&framed[..2], false), Ok(None));
        assert_eq!(next_packet(&framed, false), Ok(Some((vec![0x00, 0x2a], 3))));
    }

    #[test]
    fn compressed_frames_roundtrip_small_and_big() {
        let small = vec![7u8; 10];
        let framed = frame(&small, Some(256));
        assert_eq!(framed[1], 0, "pequeño: sin comprimir");
        assert_eq!(next_packet(&framed, true).unwrap().unwrap().0, small);

        let big: Vec<u8> = (0..5000u32).map(|i| (i % 13) as u8).collect();
        let framed = frame(&big, Some(256));
        assert!(framed.len() < big.len());
        assert_eq!(
            next_packet(&framed, true).unwrap().unwrap(),
            (big, framed.len())
        );
    }
}
