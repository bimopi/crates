use std::io::{Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::{error::CodecError, varint};

pub const MAX_FRAME_LENGTH: usize = (1 << 21) - 1;

pub fn decode(input: &[u8]) -> Result<Option<(Vec<u8>, usize)>, CodecError> {
    let Some((raw_length, header)) = varint::read(input)? else {
        return Ok(None);
    };
    let length = usize::try_from(raw_length).map_err(|_| CodecError::FrameTooLarge(0))?;
    if length == 0 {
        return Err(CodecError::EmptyFrame);
    }
    if length > MAX_FRAME_LENGTH {
        return Err(CodecError::FrameTooLarge(length));
    }
    let end = header + length;
    if input.len() < end {
        return Ok(None);
    }
    Ok(Some((input[header..end].to_vec(), end)))
}

pub fn encode(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + varint::MAX_VARINT_SIZE);
    varint::write(&mut out, payload.len() as i32);
    out.extend_from_slice(payload);
    out
}

/// Umbral de compresión de vanilla: los paquetes de este tamaño o más se comprimen.
pub const COMPRESSION_THRESHOLD: usize = 256;

/// Enmarca un paquete con compresión: `longitud | longitud_de_datos | datos`.
/// Los paquetes pequeños van sin comprimir (`longitud_de_datos` = 0).
pub fn encode_compressed(payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(payload.len() + varint::MAX_VARINT_SIZE);
    if payload.len() < COMPRESSION_THRESHOLD {
        varint::write(&mut body, 0);
        body.extend_from_slice(payload);
    } else {
        varint::write(&mut body, payload.len() as i32);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        // Escribir en memoria no falla.
        let _ = encoder.write_all(payload);
        body.extend_from_slice(&encoder.finish().unwrap_or_default());
    }
    let mut out = Vec::with_capacity(body.len() + varint::MAX_VARINT_SIZE);
    varint::write(&mut out, body.len() as i32);
    out.extend_from_slice(&body);
    out
}

/// Lee un marco comprimido y devuelve el paquete ya descomprimido y los bytes usados.
pub fn decode_compressed(input: &[u8]) -> Result<Option<(Vec<u8>, usize)>, CodecError> {
    let Some((raw_length, header)) = varint::read(input)? else {
        return Ok(None);
    };
    let length = usize::try_from(raw_length).map_err(|_| CodecError::FrameTooLarge(0))?;
    if length == 0 {
        return Err(CodecError::EmptyFrame);
    }
    if length > MAX_FRAME_LENGTH {
        return Err(CodecError::FrameTooLarge(length));
    }
    let end = header + length;
    if input.len() < end {
        return Ok(None);
    }
    let body = &input[header..end];
    let Some((data_length, data_header)) = varint::read(body)? else {
        return Err(CodecError::UnexpectedEnd);
    };
    let data = &body[data_header..];
    if data_length == 0 {
        return Ok(Some((data.to_vec(), end)));
    }
    let expected = usize::try_from(data_length).map_err(|_| CodecError::BadCompression)?;
    if expected > MAX_FRAME_LENGTH {
        return Err(CodecError::FrameTooLarge(expected));
    }
    // El límite evita que un paquete malicioso se descomprima sin fin.
    let mut decoder = ZlibDecoder::new(data).take(expected as u64 + 1);
    let mut out = Vec::with_capacity(expected);
    decoder
        .read_to_end(&mut out)
        .map_err(|_| CodecError::BadCompression)?;
    if out.len() != expected {
        return Err(CodecError::BadCompression);
    }
    Ok(Some((out, end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_packet_is_framed_without_compressing() {
        let payload = vec![0x2a; 10];
        let framed = encode_compressed(&payload);
        // longitud (11) | longitud de datos (0) | datos
        assert_eq!(framed[0], 11);
        assert_eq!(framed[1], 0);
        assert_eq!(
            decode_compressed(&framed).unwrap(),
            Some((payload, framed.len()))
        );
    }

    #[test]
    fn a_big_packet_is_compressed_and_comes_back_intact() {
        let payload: Vec<u8> = (0..20_000u32).map(|i| (i % 7) as u8).collect();
        let framed = encode_compressed(&payload);
        assert!(
            framed.len() < payload.len() / 4,
            "debe comprimir: {}",
            framed.len()
        );
        let (decoded, used) = decode_compressed(&framed).unwrap().unwrap();
        assert_eq!(decoded, payload);
        assert_eq!(used, framed.len());
    }

    #[test]
    fn a_frame_with_the_wrong_size_is_rejected() {
        let payload = vec![7u8; 400];
        let mut framed = encode_compressed(&payload);
        // Cambia la longitud de datos declarada para que no cuadre con lo descomprimido.
        let mut body = Vec::new();
        varint::write(&mut body, 401);
        let original = framed.clone();
        let (_, header) = varint::read(&original).unwrap().unwrap();
        body.extend_from_slice(&original[header + 2..]);
        let mut bad = Vec::new();
        varint::write(&mut bad, body.len() as i32);
        bad.extend_from_slice(&body);
        framed = bad;
        assert_eq!(decode_compressed(&framed), Err(CodecError::BadCompression));
    }
}
