/// Qué pasa al pulsar un bloque con el objeto de la mano.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interaction {
    /// Se coloca el bloque de la mano junto al pulsado.
    Place,
    /// La palanca cambia a este otro estado.
    Toggle(i32),
    /// El bloque se usa (puerta, cofre…) y todavía no tiene lógica: no se coloca nada.
    Blocked,
}

/// Qué hace pulsar el bloque de `state`. Las palancas se alternan y el resto de
/// bloques interactivos no colocan nada hasta que tengan su lógica.
pub fn interaction(state: i32) -> Interaction {
    if let Some(&(_, other)) = LEVER_TOGGLES.iter().find(|(from, _)| *from == state) {
        return Interaction::Toggle(other);
    }
    if INTERACTIVE_STATES.binary_search(&state).is_ok() {
        Interaction::Blocked
    } else {
        Interaction::Place
    }
}

#[path = "tables/interactive_states.rs"]
mod interactive_states;

pub use interactive_states::INTERACTIVE_STATES;

/// Palanca encendida y apagada: cada estado y el que se obtiene al pulsarla.
pub const LEVER_TOGGLES: &[(i32, i32)] = &[
    (8439, 8440),
    (8440, 8439),
    (8441, 8442),
    (8442, 8441),
    (8443, 8444),
    (8444, 8443),
    (8445, 8446),
    (8446, 8445),
    (8447, 8448),
    (8448, 8447),
    (8449, 8450),
    (8450, 8449),
    (8451, 8452),
    (8452, 8451),
    (8453, 8454),
    (8454, 8453),
    (8455, 8456),
    (8456, 8455),
    (8457, 8458),
    (8458, 8457),
    (8459, 8460),
    (8460, 8459),
    (8461, 8462),
    (8462, 8461),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_blocks_are_placed_against() {
        assert_eq!(interaction(1), Interaction::Place); // piedra
        assert_eq!(interaction(121), Interaction::Place); // arena
    }

    #[test]
    fn levers_toggle_both_ways() {
        let (on, off) = LEVER_TOGGLES[0];
        assert_eq!(interaction(on), Interaction::Toggle(off));
        assert_eq!(interaction(off), Interaction::Toggle(on));
        for &(from, to) in LEVER_TOGGLES {
            assert!(
                LEVER_TOGGLES.contains(&(to, from)),
                "la palanca {from} no vuelve"
            );
        }
    }

    #[test]
    fn other_interactive_blocks_do_not_place_anything() {
        let door = INTERACTIVE_STATES
            .iter()
            .copied()
            .find(|state| LEVER_TOGGLES.iter().all(|(from, _)| from != state))
            .expect("hay bloques interactivos que no son palancas");
        assert_eq!(interaction(door), Interaction::Blocked);
    }

    #[test]
    fn the_table_is_sorted_for_the_search() {
        for pair in INTERACTIVE_STATES.windows(2) {
            assert!(pair[0] < pair[1]);
        }
    }
}
