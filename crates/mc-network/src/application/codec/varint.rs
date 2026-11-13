use super::error::CodecError;

pub const MAX_VARINT_SIZE: usize = 5;

pub fn read(input: &[u8]) -> Result<Option<(i32, usize)>, CodecError> {
    let mut value: i32 = 0;
    for (index, byte) in input.iter().take(MAX_VARINT_SIZE).enumerate() {
        value |= i32::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Ok(Some((value, index + 1)));
        }
    }
    if input.len() >= MAX_VARINT_SIZE {
        Err(CodecError::VarIntTooBig)
    } else {
        Ok(None)
    }
}

pub fn write_long(out: &mut Vec<u8>, value: i64) {
    let mut remaining = value as u64;
    loop {
        if remaining & !0x7f == 0 {
            out.push(remaining as u8);
            return;
        }
        out.push((remaining & 0x7f) as u8 | 0x80);
        remaining >>= 7;
    }
}

pub fn write(out: &mut Vec<u8>, value: i32) {
    let mut remaining = value as u32;
    loop {
        if remaining & !0x7f == 0 {
            out.push(remaining as u8);
            return;
        }
        out.push((remaining & 0x7f) as u8 | 0x80);
        remaining >>= 7;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        for value in [0, 1, 127, 128, 25565, 777, i32::MAX, -1] {
            let mut bytes = Vec::new();
            write(&mut bytes, value);
            assert_eq!(read(&bytes), Ok(Some((value, bytes.len()))));
        }
    }

    #[test]
    fn incomplete_input_needs_more_bytes() {
        assert_eq!(read(&[0x80]), Ok(None));
    }
}
