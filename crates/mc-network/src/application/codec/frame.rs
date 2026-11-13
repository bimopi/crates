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
