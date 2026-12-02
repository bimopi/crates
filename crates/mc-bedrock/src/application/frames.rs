//! Datagramas de RakNet: conjuntos de marcos y acuses (ACK/NACK).
//!
//! Un conjunto: `id (0x80..0x8d) | número de secuencia u24 LE | marcos`. Un marco:
//! `banderas (fiabilidad << 5, 0x10 si es un trozo) | longitud en bits u16 BE |
//! índice fiable u24 | índice de secuencia u24 | índice de orden u24 + canal |
//! trozo: cuántos u32 BE, id u16 BE, índice u32 BE | datos`.

use crate::domain::raknet::{
    is_ordered, is_reliable, is_sequenced, ACK, FRAME_SET_FIRST, NACK, RELIABLE_ORDERED,
};

use super::bytes::{put_u24_le, Bytes, ReadResult, Truncated};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub count: u32,
    pub id: u16,
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub reliability: u8,
    pub reliable_index: u32,
    pub order_index: u32,
    pub split: Option<Split>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameSet {
    pub sequence: u32,
    pub frames: Vec<Frame>,
}

pub fn parse_frame_set(datagram: &[u8]) -> ReadResult<FrameSet> {
    let mut bytes = Bytes::new(datagram);
    bytes.u8()?;
    let sequence = bytes.u24_le()?;
    let mut frames = Vec::new();
    while !bytes.is_empty() {
        let flags = bytes.u8()?;
        let reliability = flags >> 5;
        let bits = bytes.u16_be()?;
        let length = usize::from(bits).div_ceil(8);
        let reliable_index = if is_reliable(reliability) {
            bytes.u24_le()?
        } else {
            0
        };
        if is_sequenced(reliability) {
            bytes.u24_le()?;
        }
        let order_index = if is_ordered(reliability) {
            let index = bytes.u24_le()?;
            bytes.u8()?;
            index
        } else {
            0
        };
        let split = if flags & 0x10 != 0 {
            Some(Split {
                count: bytes.u32_be()?,
                id: bytes.u16_be()?,
                index: bytes.u32_be()?,
            })
        } else {
            None
        };
        frames.push(Frame {
            reliability,
            reliable_index,
            order_index,
            split,
            body: bytes.take(length)?.to_vec(),
        });
    }
    Ok(FrameSet { sequence, frames })
}

/// Un conjunto con marcos fiables y ordenados en el canal 0.
pub fn encode_frame_set(sequence: u32, frames: &[Frame]) -> Vec<u8> {
    let mut out = vec![FRAME_SET_FIRST + 4];
    put_u24_le(&mut out, sequence);
    for frame in frames {
        let split = u8::from(frame.split.is_some()) << 4;
        out.push((RELIABLE_ORDERED << 5) | split);
        out.extend_from_slice(&((frame.body.len() * 8) as u16).to_be_bytes());
        put_u24_le(&mut out, frame.reliable_index);
        put_u24_le(&mut out, frame.order_index);
        out.push(0);
        if let Some(split) = &frame.split {
            out.extend_from_slice(&split.count.to_be_bytes());
            out.extend_from_slice(&split.id.to_be_bytes());
            out.extend_from_slice(&split.index.to_be_bytes());
        }
        out.extend_from_slice(&frame.body);
    }
    out
}

/// ACK de una lista de números de secuencia (uno por registro).
pub fn encode_ack(sequences: &[u32]) -> Vec<u8> {
    let mut out = vec![ACK];
    out.extend_from_slice(&(sequences.len() as u16).to_be_bytes());
    for sequence in sequences {
        out.push(1);
        put_u24_le(&mut out, *sequence);
    }
    out
}

/// Números de secuencia de un ACK o NACK.
pub fn parse_ack(datagram: &[u8]) -> ReadResult<Vec<u32>> {
    let mut bytes = Bytes::new(datagram);
    let id = bytes.u8()?;
    if id != ACK && id != NACK {
        return Err(Truncated);
    }
    let records = bytes.u16_be()?;
    let mut out = Vec::new();
    for _ in 0..records {
        let single = bytes.u8()? != 0;
        let start = bytes.u24_le()?;
        let end = if single { start } else { bytes.u24_le()? };
        // Un rango absurdo no hace crecer la lista sin fin.
        for sequence in start..=end.min(start.saturating_add(1024)) {
            out.push(sequence);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reliable_ordered_frame_set_roundtrips() {
        let frames = vec![Frame {
            reliability: RELIABLE_ORDERED,
            reliable_index: 7,
            order_index: 3,
            split: None,
            body: vec![0x09, 1, 2, 3],
        }];
        let datagram = encode_frame_set(5, &frames);
        assert_eq!(datagram[..4], [0x84, 5, 0, 0]);
        // banderas 0x60, 32 bits, índice fiable 7, orden 3, canal 0.
        assert_eq!(datagram[4..15], [0x60, 0, 32, 7, 0, 0, 3, 0, 0, 0, 0x09]);
        assert_eq!(
            parse_frame_set(&datagram).unwrap(),
            FrameSet {
                sequence: 5,
                frames
            }
        );
    }

    #[test]
    fn an_unreliable_frame_from_a_client_is_read() {
        // Banderas 0x00 (no fiable), 8 bits, un byte: ping conectado sin datos.
        let datagram = [0x80, 1, 0, 0, 0x00, 0x00, 0x08, 0x00];
        let set = parse_frame_set(&datagram).unwrap();
        assert_eq!(set.sequence, 1);
        assert_eq!(set.frames[0].body, vec![0x00]);
    }

    #[test]
    fn acks_list_their_sequences() {
        let ack = encode_ack(&[1, 2]);
        assert_eq!(ack, vec![0xc0, 0, 2, 1, 1, 0, 0, 1, 2, 0, 0]);
        assert_eq!(parse_ack(&ack).unwrap(), vec![1, 2]);
        // Un rango de 4 a 6.
        assert_eq!(
            parse_ack(&[0xa0, 0, 1, 0, 4, 0, 0, 6, 0, 0]).unwrap(),
            vec![4, 5, 6]
        );
    }
}
