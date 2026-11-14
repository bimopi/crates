use crate::domain::BlockCoord;

pub fn pack(position: BlockCoord) -> i64 {
    (((position.x as i64) & 0x3ff_ffff) << 38)
        | (((position.z as i64) & 0x3ff_ffff) << 12)
        | ((position.y as i64) & 0xfff)
}

pub fn unpack(value: i64) -> BlockCoord {
    BlockCoord::new(
        (value >> 38) as i32,
        ((value << 52) >> 52) as i32,
        ((value << 26) >> 38) as i32,
    )
}
