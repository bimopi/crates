//! Lectura y escritura de los tipos del protocolo Java sobre bytes.
//!
//! Es independiente del códec de `mc-network` a propósito: el traductor lee lo que
//! escribe ese códec, pero no debe depender de sus detalles internos.

use std::fmt;

/// Algo que no se pudo traducir. El paquete se descarta o se corta la conexión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    UnexpectedEnd,
    BadVarInt,
    BadString,
    /// El paquete trae algo que no tiene traducción segura (componentes de objeto,
    /// NBT desconocido...).
    Untranslatable(&'static str),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEnd => write!(f, "paquete cortado"),
            Self::BadVarInt => write!(f, "VarInt demasiado largo"),
            Self::BadString => write!(f, "texto no válido"),
            Self::Untranslatable(what) => write!(f, "sin traducción segura: {what}"),
        }
    }
}

pub type WireResult<T> = Result<T, WireError>;

pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn position(&self) -> usize {
        self.at
    }

    /// Los bytes leídos desde `start` (una posición anterior).
    pub fn since(&self, start: usize) -> &'a [u8] {
        &self.bytes[start.min(self.at)..self.at]
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.bytes.len()
    }

    pub fn take(&mut self, count: usize) -> WireResult<&'a [u8]> {
        let end = self.at.checked_add(count).ok_or(WireError::UnexpectedEnd)?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or(WireError::UnexpectedEnd)?;
        self.at = end;
        Ok(slice)
    }

    /// Lo que queda del paquete, sin leerlo.
    pub fn rest(&mut self) -> &'a [u8] {
        let slice = &self.bytes[self.at.min(self.bytes.len())..];
        self.at = self.bytes.len();
        slice
    }

    pub fn u8(&mut self) -> WireResult<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn i8(&mut self) -> WireResult<i8> {
        Ok(self.u8()? as i8)
    }

    pub fn bool(&mut self) -> WireResult<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn i16(&mut self) -> WireResult<i16> {
        let bytes = self.take(2)?;
        Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
    }

    pub fn i32(&mut self) -> WireResult<i32> {
        let bytes = self.take(4)?;
        Ok(i32::from_be_bytes(bytes.try_into().expect("4 bytes")))
    }

    pub fn u32(&mut self) -> WireResult<u32> {
        Ok(self.i32()? as u32)
    }

    pub fn i64(&mut self) -> WireResult<i64> {
        let bytes = self.take(8)?;
        Ok(i64::from_be_bytes(bytes.try_into().expect("8 bytes")))
    }

    pub fn f32(&mut self) -> WireResult<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    pub fn f64(&mut self) -> WireResult<f64> {
        Ok(f64::from_bits(self.i64()? as u64))
    }

    pub fn varint(&mut self) -> WireResult<i32> {
        let mut value: u32 = 0;
        for shift in 0..5 {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7f) << (shift * 7);
            if byte & 0x80 == 0 {
                return Ok(value as i32);
            }
        }
        Err(WireError::BadVarInt)
    }

    pub fn varlong(&mut self) -> WireResult<i64> {
        let mut value: u64 = 0;
        for shift in 0..10 {
            let byte = self.u8()?;
            value |= u64::from(byte & 0x7f) << (shift * 7);
            if byte & 0x80 == 0 {
                return Ok(value as i64);
            }
        }
        Err(WireError::BadVarInt)
    }

    /// Longitud de una lista o cadena: no negativa y que quepa en lo que queda.
    pub fn length(&mut self) -> WireResult<usize> {
        let length = self.varint()?;
        let length = usize::try_from(length).map_err(|_| WireError::UnexpectedEnd)?;
        if length > self.bytes.len().saturating_sub(self.at) {
            return Err(WireError::UnexpectedEnd);
        }
        Ok(length)
    }

    pub fn string(&mut self) -> WireResult<String> {
        let length = self.length()?;
        let bytes = self.take(length)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| WireError::BadString)
    }

    pub fn uuid(&mut self) -> WireResult<[u8; 16]> {
        Ok(self.take(16)?.try_into().expect("16 bytes"))
    }
}

pub fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut value = value as u32;
    loop {
        if value & !0x7f == 0 {
            out.push(value as u8);
            return;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

pub fn write_varlong(out: &mut Vec<u8>, value: i64) {
    let mut value = value as u64;
    loop {
        if value & !0x7f == 0 {
            out.push(value as u8);
            return;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

pub fn write_string(out: &mut Vec<u8>, value: &str) {
    write_varint(out, value.len() as i32);
    out.extend_from_slice(value.as_bytes());
}

/// Salta un NBT de red (sin nombre en la raíz): tipo y contenido.
pub fn skip_network_nbt(reader: &mut Reader<'_>) -> WireResult<()> {
    let tag = reader.u8()?;
    skip_nbt_payload(reader, tag, 0)
}

const MAX_NBT_DEPTH: usize = 512;

fn skip_nbt_payload(reader: &mut Reader<'_>, tag: u8, depth: usize) -> WireResult<()> {
    if depth > MAX_NBT_DEPTH {
        return Err(WireError::Untranslatable("NBT demasiado profundo"));
    }
    match tag {
        0 => {}
        1 => {
            reader.take(1)?;
        }
        2 => {
            reader.take(2)?;
        }
        3 | 5 => {
            reader.take(4)?;
        }
        4 | 6 => {
            reader.take(8)?;
        }
        7 => {
            let length = nbt_length(reader)?;
            reader.take(length)?;
        }
        8 => {
            let length = reader.i16()? as u16 as usize;
            reader.take(length)?;
        }
        9 => {
            let inner = reader.u8()?;
            let length = nbt_length(reader)?;
            for _ in 0..length {
                skip_nbt_payload(reader, inner, depth + 1)?;
            }
        }
        10 => loop {
            let inner = reader.u8()?;
            if inner == 0 {
                break;
            }
            let name = reader.i16()? as u16 as usize;
            reader.take(name)?;
            skip_nbt_payload(reader, inner, depth + 1)?;
        },
        11 => {
            let length = nbt_length(reader)?;
            reader.take(length.checked_mul(4).ok_or(WireError::UnexpectedEnd)?)?;
        }
        12 => {
            let length = nbt_length(reader)?;
            reader.take(length.checked_mul(8).ok_or(WireError::UnexpectedEnd)?)?;
        }
        _ => return Err(WireError::Untranslatable("tipo de NBT desconocido")),
    }
    Ok(())
}

fn nbt_length(reader: &mut Reader<'_>) -> WireResult<usize> {
    usize::try_from(reader.i32()?).map_err(|_| WireError::UnexpectedEnd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_roundtrip_including_negatives() {
        for value in [
            0,
            1,
            127,
            128,
            255,
            25565,
            2_097_151,
            i32::MAX,
            -1,
            i32::MIN,
        ] {
            let mut out = Vec::new();
            write_varint(&mut out, value);
            assert_eq!(Reader::new(&out).varint(), Ok(value));
        }
        // Ejemplos de wiki.vg: 300 = ac 02, -1 = ff ff ff ff 0f.
        let mut out = Vec::new();
        write_varint(&mut out, 300);
        assert_eq!(out, vec![0xac, 0x02]);
        out.clear();
        write_varint(&mut out, -1);
        assert_eq!(out, vec![0xff, 0xff, 0xff, 0xff, 0x0f]);
    }

    #[test]
    fn varlongs_roundtrip() {
        for value in [0i64, 1, 1 << 40, -1, i64::MIN] {
            let mut out = Vec::new();
            write_varlong(&mut out, value);
            assert_eq!(Reader::new(&out).varlong(), Ok(value));
        }
    }

    #[test]
    fn network_nbt_is_skipped_whole() {
        // {"text": "hola"} como compuesto de red, y un byte más detrás.
        let bytes = [
            10, 8, 0, 4, b't', b'e', b'x', b't', 0, 4, b'h', b'o', b'l', b'a', 0, 99,
        ];
        let mut reader = Reader::new(&bytes);
        skip_network_nbt(&mut reader).unwrap();
        assert_eq!(reader.u8(), Ok(99));
    }
}
