/// `minecraft:player` en el registro `EntityTypes` de Java 26.3.
pub const PLAYER_ENTITY_TYPE: i32 = 159;

pub fn pack_degrees(degrees: f32) -> u8 {
    let wrapped = degrees.rem_euclid(360.0);
    (wrapped * 256.0 / 360.0) as u8
}

pub fn unpack_degrees(byte: u8) -> f32 {
    f32::from(byte as i8) * (360.0 / 256.0)
}

/// Aplica el delta como `VecDeltaCodec`: un eje que no cambia conserva su precisión.
pub fn apply_linear_delta(coord: f64, delta: i16) -> f64 {
    if delta == 0 {
        coord
    } else {
        (encode_block(coord) + i64::from(delta)) as f64 / 4096.0
    }
}

/// Un bloque son 4096 unidades. Es el mismo redondeo que `Math.round` de Java: empate hacia +∞.
pub fn encode_block(coord: f64) -> i64 {
    (coord * 4096.0 + 0.5).floor() as i64
}

/// Delta lineal que cabe en tres shorts. `None` si algún eje no cabe: hay que mandar la posición absoluta.
pub fn try_linear_delta(from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<(i16, i16, i16)> {
    let xa = encode_block(to.0) - encode_block(from.0);
    let ya = encode_block(to.1) - encode_block(from.1);
    let za = encode_block(to.2) - encode_block(from.2);
    Some((
        i16::try_from(xa).ok()?,
        i16::try_from(ya).ok()?,
        i16::try_from(za).ok()?,
    ))
}

pub fn write_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_be_bytes());
}

pub fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_be_bytes());
}

pub fn write_i16(out: &mut Vec<u8>, value: i16) {
    out.extend_from_slice(&value.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_delta_uses_4096_units_per_block() {
        assert_eq!(encode_block(1.0), 4096);
        assert_eq!(encode_block(-0.5 / 4096.0), 0);
        assert_eq!(
            try_linear_delta((0.0, 64.0, 0.0), (1.0, 64.0, -1.0)),
            Some((4096, 0, -4096))
        );
        assert_eq!(
            try_linear_delta((0.0, 0.0, 0.0), (0.0, 0.0, 0.0)),
            Some((0, 0, 0))
        );
        assert_eq!(try_linear_delta((0.0, 0.0, 0.0), (8.0, 0.0, 0.0)), None);
    }
}
