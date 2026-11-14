//! Ciclo del clima del mundo: cuánto dura cada estado y cuál viene después.
//!
//! El clima es puro y determinista: dado un estado y una semilla, la duración y
//! la transición siempre son las mismas. El mundo avanza el temporizador y
//! pregunta aquí qué toca.

/// Clima despejado.
pub const CLEAR: i32 = 0;
/// Lluvia sin tormenta.
pub const RAIN: i32 = 1;
/// Tormenta con rayos.
pub const THUNDER: i32 = 2;

/// Rango de duración de cada clima en tics, como vanilla (aproximado).
const CLEAR_RANGE: (i32, i32) = (12_000, 180_000);
const RAIN_RANGE: (i32, i32) = (12_000, 24_000);
const THUNDER_RANGE: (i32, i32) = (3_600, 15_600);

/// Mezcla splitmix64: una semilla pequeña se convierte en bits bien repartidos.
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Duración del clima en tics, como vanilla (aproximada): despejado 12000..=180000,
/// lluvia 12000..=24000, tormenta 3600..=15600. Un clima desconocido usa el rango
/// despejado.
pub fn duration(weather: i32, seed: u64) -> i32 {
    let (min, max) = match weather {
        RAIN => RAIN_RANGE,
        THUNDER => THUNDER_RANGE,
        _ => CLEAR_RANGE,
    };
    let span = u64::from((max - min) as u32) + 1;
    min + (mix(seed) % span) as i32
}

/// Siguiente clima de la ronda. Despejado pasa a lluvia (a veces tormenta directa);
/// la lluvia puede pasar a tormenta y la tormenta vuelve a despejado.
///
/// Probabilidades: despejado -> tormenta cuando `rng % 4 == 0`, si no lluvia;
/// lluvia -> tormenta cuando `rng % 8 == 0`, si no despejado; tormenta -> despejado.
pub fn next(weather: i32, seed: u64) -> i32 {
    let rng = mix(seed);
    match weather {
        THUNDER => CLEAR,
        RAIN => {
            if rng.is_multiple_of(8) {
                THUNDER
            } else {
                CLEAR
            }
        }
        _ => {
            if rng.is_multiple_of(4) {
                THUNDER
            } else {
                RAIN
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_weather_stays_inside_its_duration_range() {
        for seed in 0..2_000u64 {
            let clear = duration(CLEAR, seed);
            assert!(
                (CLEAR_RANGE.0..=CLEAR_RANGE.1).contains(&clear),
                "despejado {clear} fuera de rango"
            );
            let rain = duration(RAIN, seed);
            assert!(
                (RAIN_RANGE.0..=RAIN_RANGE.1).contains(&rain),
                "lluvia {rain} fuera de rango"
            );
            let thunder = duration(THUNDER, seed);
            assert!(
                (THUNDER_RANGE.0..=THUNDER_RANGE.1).contains(&thunder),
                "tormenta {thunder} fuera de rango"
            );
        }
    }

    #[test]
    fn a_transition_never_repeats_the_current_weather() {
        for seed in 0..2_000u64 {
            for weather in [CLEAR, RAIN, THUNDER] {
                let next = next(weather, seed);
                assert!(
                    [CLEAR, RAIN, THUNDER].contains(&next),
                    "clima {next} inválido"
                );
                assert_ne!(next, weather, "el clima no cambió con semilla {seed}");
            }
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_result() {
        for seed in [0u64, 1, 42, 1_000_000, u64::MAX] {
            assert_eq!(duration(CLEAR, seed), duration(CLEAR, seed));
            assert_eq!(duration(RAIN, seed), duration(RAIN, seed));
            assert_eq!(duration(THUNDER, seed), duration(THUNDER, seed));
            for weather in [CLEAR, RAIN, THUNDER] {
                assert_eq!(next(weather, seed), next(weather, seed));
            }
        }
    }
}
