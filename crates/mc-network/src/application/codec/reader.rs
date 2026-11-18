use crate::domain::Uuid;

use super::{error::CodecError, varint};

pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn read_varint(&mut self) -> Result<i32, CodecError> {
        match varint::read(&self.bytes[self.pos..])? {
            Some((value, used)) => {
                self.pos += used;
                Ok(value)
            }
            None => Err(CodecError::UnexpectedEnd),
        }
    }

    pub fn read_i16(&mut self) -> Result<i16, CodecError> {
        let bytes = self.take(2)?;
        Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
    }

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    pub fn read_i64(&mut self) -> Result<i64, CodecError> {
        let mut array = [0u8; 8];
        array.copy_from_slice(self.take(8)?);
        Ok(i64::from_be_bytes(array))
    }

    pub fn read_f64(&mut self) -> Result<f64, CodecError> {
        let mut array = [0u8; 8];
        array.copy_from_slice(self.take(8)?);
        Ok(f64::from_be_bytes(array))
    }

    pub fn read_f32(&mut self) -> Result<f32, CodecError> {
        let mut array = [0u8; 4];
        array.copy_from_slice(self.take(4)?);
        Ok(f32::from_be_bytes(array))
    }

    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.take(1)?[0])
    }

    pub fn read_i8(&mut self) -> Result<i8, CodecError> {
        Ok(self.read_u8()? as i8)
    }

    pub fn skip(&mut self, count: usize) -> Result<(), CodecError> {
        self.take(count).map(|_| ())
    }

    /// Los siguientes `count` bytes tal cual (p. ej. el valor de un componente con longitud).
    pub fn read_bytes(&mut self, count: usize) -> Result<&'a [u8], CodecError> {
        self.take(count)
    }

    pub fn read_uuid(&mut self) -> Result<Uuid, CodecError> {
        let mut array = [0u8; 16];
        array.copy_from_slice(self.take(16)?);
        Ok(Uuid::from_be_bytes(array))
    }

    pub fn read_string(&mut self, max_chars: usize) -> Result<String, CodecError> {
        let raw_length = self.read_varint()?;
        let length =
            usize::try_from(raw_length).map_err(|_| CodecError::InvalidStringLength(raw_length))?;
        let max_bytes = max_chars * 3;
        if length > max_bytes {
            return Err(CodecError::StringTooLong {
                length,
                max: max_bytes,
            });
        }
        let text = std::str::from_utf8(self.take(length)?).map_err(|_| CodecError::InvalidUtf8)?;
        let chars = text.chars().count();
        if chars > max_chars {
            return Err(CodecError::StringTooLong {
                length: chars,
                max: max_chars,
            });
        }
        Ok(text.to_owned())
    }

    /// Lo que queda del paquete (la carga de un canal de plugin).
    pub fn read_rest(&mut self) -> &'a [u8] {
        let rest = &self.bytes[self.pos..];
        self.pos = self.bytes.len();
        rest
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let mut array = [0u8; 4];
        array.copy_from_slice(self.take(4)?);
        Ok(i32::from_be_bytes(array))
    }

    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        Ok(self.read_u8()? != 0)
    }

    /// Bytes que quedan por leer.
    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    /// Lo que queda por leer, sin consumirlo.
    pub fn rest(&self) -> &'a [u8] {
        &self.bytes[self.pos..]
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], CodecError> {
        let bytes = self.bytes;
        let end = self
            .pos
            .checked_add(count)
            .filter(|end| *end <= bytes.len())
            .ok_or(CodecError::UnexpectedEnd)?;
        let slice = &bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
}
