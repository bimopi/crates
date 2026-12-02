//! ¿A quién le importa un paquete difundido? Los cambios de bloque y de luz solo valen
//! para quien tiene cargado ese chunk: quien lo cargue después lo recibe ya actualizado
//! con el propio chunk. El resto de paquetes (entidades, chat, hora...) va a todos.

use super::{position, reader::Reader, varint};

const BLOCK_UPDATE: i32 = 0x08;
const LIGHT_UPDATE: i32 = 0x31;
const SECTION_BLOCKS_UPDATE: i32 = 0x56;

/// Chunk del que habla un marco sin comprimir (`longitud | id | datos`), si es un
/// paquete que solo le importa a quien tiene ese chunk.
pub fn chunk_of(frame: &[u8]) -> Option<(i32, i32)> {
    let (_, header) = varint::read(frame).ok()??;
    let mut reader = Reader::new(frame.get(header..)?);
    match reader.read_varint().ok()? {
        BLOCK_UPDATE => {
            let block = position::unpack(reader.read_i64().ok()?);
            Some((block.x.div_euclid(16), block.z.div_euclid(16)))
        }
        LIGHT_UPDATE => Some((reader.read_varint().ok()?, reader.read_varint().ok()?)),
        SECTION_BLOCKS_UPDATE => {
            let packed = reader.read_i64().ok()?;
            let x = (packed >> 42) as i32;
            let z = ((packed << 22) >> 42) as i32;
            Some((x, z))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::codec::frame;

    #[test]
    fn block_light_and_section_packets_name_their_chunk() {
        let mut block = vec![BLOCK_UPDATE as u8];
        block.extend_from_slice(
            &position::pack(crate::domain::BlockCoord::new(-1, 64, 33)).to_be_bytes(),
        );
        block.push(1);
        assert_eq!(chunk_of(&frame::encode(&block)), Some((-1, 2)));

        let light = vec![LIGHT_UPDATE as u8, 3, 0xff, 0xff, 0xff, 0xff, 0x0f];
        assert_eq!(chunk_of(&frame::encode(&light)), Some((3, -1)));

        let x: i64 = -2;
        let z: i64 = 5;
        let packed = ((x & 0x3f_ffff) << 42) | ((z & 0x3f_ffff) << 20) | 4;
        let mut section = vec![SECTION_BLOCKS_UPDATE as u8];
        section.extend_from_slice(&packed.to_be_bytes());
        assert_eq!(chunk_of(&frame::encode(&section)), Some((-2, 5)));

        assert_eq!(chunk_of(&frame::encode(&[0x7c, 0])), None);
    }
}
