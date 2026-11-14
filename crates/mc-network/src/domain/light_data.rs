/// Emisión y opacidad de cada estado de bloque, en 26.3.
/// `emission` es la luz que emite (0-15) y `dampening` lo que frena la luz
/// (0 transparente, 15 opaco). La tabla está ordenada por estado.
pub struct LightState {
    pub state: i32,
    pub emission: u8,
    pub dampening: u8,
}

#[path = "tables/light_states.rs"]
mod light_states;

pub use light_states::LIGHT_STATES;

/// Emisión y opacidad de un estado. Un estado desconocido es opaco.
pub fn light_state(state: i32) -> (u8, u8) {
    LIGHT_STATES
        .binary_search_by_key(&state, |entry| entry.state)
        .ok()
        .map(|index| (LIGHT_STATES[index].emission, LIGHT_STATES[index].dampening))
        .unwrap_or((0, 15))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_states_match_the_26_3_registry() {
        assert_eq!(light_state(0), (0, 0)); // aire
        assert_eq!(light_state(1), (0, 15)); // piedra
        assert_eq!(light_state(661), (0, 0)); // cristal
        assert_eq!(light_state(4926), (14, 0)); // antorcha
        assert_eq!(light_state(8686), (15, 15)); // glowstone
        assert_eq!(light_state(999_999), (0, 15)); // desconocido
    }

    #[test]
    fn the_table_is_sorted_by_state() {
        for pair in LIGHT_STATES.windows(2) {
            assert!(pair[0].state < pair[1].state);
        }
    }
}
