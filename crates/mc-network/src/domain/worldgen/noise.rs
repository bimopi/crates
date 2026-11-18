//! Ruido suave y barato para lo que vanilla decide con ruidos "legacy" fijos.
//!
//! Vanilla usa `PerlinSimplexNoise` y `NormalNoise` sembrados con `LegacyRandomSource`
//! (semilla 2345 o la del mundo) para: el número de flores y pasto por chunk
//! (`noise_threshold_count`, `noise_based_count`), los proveedores de flores por ruido,
//! la temperatura por altura de los biomas (`TEMPERATURE_NOISE`) y la forma de las
//! geodas. Aquí es un ruido de valor con interpolación suave sobre una red de enteros
//! con hash: continuo, determinista y en [-1, 1].
//! TODO: portar `SimplexNoise`/`PerlinSimplexNoise` legacy para que coincida bit a bit.

/// Hash de un punto de la red a [-1, 1].
fn lattice(x: i64, y: i64, z: i64, salt: i64) -> f64 {
    let mut h = x
        .wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64)
        ^ y.wrapping_mul(0xC2B2_AE3D_27D4_EB4F_u64 as i64)
        ^ z.wrapping_mul(0x1656_67B1_9E37_79F9)
        ^ salt;
    h = super::super::vanilla_random::mix_stafford13(h);
    ((h as u64 >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
}

fn fade(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// Ruido de valor 3D en [-1, 1], con `scale` bloques por unidad inversa (0,02 = celdas de 50).
pub fn smooth3(x: f64, y: f64, z: f64, salt: i64) -> f64 {
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    let (ix, iy, iz) = (fx as i64, fy as i64, fz as i64);
    let (tx, ty, tz) = (fade(x - fx), fade(y - fy), fade(z - fz));
    let mut out = 0.0;
    for corner in 0..8 {
        let (dx, dy, dz) = (corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
        let weight = (if dx == 1 { tx } else { 1.0 - tx })
            * (if dy == 1 { ty } else { 1.0 - ty })
            * (if dz == 1 { tz } else { 1.0 - tz });
        out += weight * lattice(ix + dx, iy + dy, iz + dz, salt);
    }
    out
}

/// Ruido 2D de una columna de bloques, en [-1, 1].
pub fn smooth(x: i32, z: i32, scale: f64) -> f64 {
    smooth3(f64::from(x) * scale, 0.0, f64::from(z) * scale, 2345)
}

/// Sustituto de `Biome.BIOME_INFO_NOISE.get(x, z)`.
pub fn biome_info(x: f64, z: f64) -> f64 {
    smooth3(x, 0.0, z, 2345)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn es_continuo_determinista_y_acotado() {
        let a = smooth(100, 200, 0.02);
        assert_eq!(a, smooth(100, 200, 0.02));
        assert!((-1.0..=1.0).contains(&a));
        let b = smooth(101, 200, 0.02);
        assert!((a - b).abs() < 0.2, "dos bloques vecinos casi no cambian");
    }
}
