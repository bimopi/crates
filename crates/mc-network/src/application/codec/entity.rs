pub fn pack_degrees(degrees: f32) -> u8 {
    let wrapped = degrees.rem_euclid(360.0);
    (wrapped * 256.0 / 360.0) as u8
}

pub fn write_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_be_bytes());
}

pub fn write_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_be_bytes());
}
