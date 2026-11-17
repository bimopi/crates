//! Lectura y escritura de bytes de RakNet (big-endian, enteros de 24 bits LE) y de
//! Bedrock (little-endian y VarInt sin signo).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Truncated;

pub type ReadResult<T> = Result<T, Truncated>;

pub struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.data.len()
    }

    pub fn take(&mut self, count: usize) -> ReadResult<&'a [u8]> {
        let end = self.at.checked_add(count).ok_or(Truncated)?;
        let slice = self.data.get(self.at..end).ok_or(Truncated)?;
        self.at = end;
        Ok(slice)
    }

    pub fn rest(&mut self) -> &'a [u8] {
        let slice = &self.data[self.at.min(self.data.len())..];
        self.at = self.data.len();
        slice
    }

    pub fn u8(&mut self) -> ReadResult<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16_be(&mut self) -> ReadResult<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn u24_le(&mut self) -> ReadResult<u32> {
        let b = self.take(3)?;
        Ok(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
    }

    pub fn u32_be(&mut self) -> ReadResult<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u32_le(&mut self) -> ReadResult<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i32_be(&mut self) -> ReadResult<i32> {
        Ok(self.u32_be()? as i32)
    }

    pub fn i64_be(&mut self) -> ReadResult<i64> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes(b.try_into().expect("8 bytes")))
    }

    pub fn var_u32(&mut self) -> ReadResult<u32> {
        let mut value = 0u32;
        for shift in 0..5 {
            let byte = self.u8()?;
            value |= u32::from(byte & 0x7f) << (shift * 7);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(Truncated)
    }
}

pub fn put_u24_le(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes()[..3]);
}

pub fn put_var_u32(out: &mut Vec<u8>, mut value: u32) {
    loop {
        if value & !0x7f == 0 {
            out.push(value as u8);
            return;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

/// VarInt con signo de Bedrock (zigzag).
pub fn put_var_i32(out: &mut Vec<u8>, value: i32) {
    put_var_u32(out, ((value << 1) ^ (value >> 31)) as u32);
}

/// Cadena de Bedrock: longitud VarInt sin signo y UTF-8.
pub fn put_string(out: &mut Vec<u8>, value: &str) {
    put_var_u32(out, value.len() as u32);
    out.extend_from_slice(value.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_endian_24_bit_and_zigzag_values() {
        let mut out = Vec::new();
        put_u24_le(&mut out, 0x01_02_03);
        assert_eq!(out, vec![3, 2, 1]);
        assert_eq!(Bytes::new(&out).u24_le(), Ok(0x01_02_03));
        out.clear();
        put_var_i32(&mut out, -1);
        assert_eq!(out, vec![1]);
        out.clear();
        put_var_i32(&mut out, 1);
        assert_eq!(out, vec![2]);
    }
}
