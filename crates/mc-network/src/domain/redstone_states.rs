//! Estados de bloque de la redstone en 26.3 (protocolo 777), generados desde
//! los informes de bloques. No editar a mano.

/// Palancas encendidas (`powered=true`), ordenadas para la búsqueda binaria.
pub const LEVER_POWERED: &[i32] = &[
    8439, 8441, 8443, 8445, 8447, 8449, 8451, 8453, 8455, 8457, 8459, 8461,
];

/// Palancas apagadas (`powered=false`), ordenadas para la búsqueda binaria.
pub const LEVER_UNPOWERED: &[i32] = &[
    8440, 8442, 8444, 8446, 8448, 8450, 8452, 8454, 8456, 8458, 8460, 8462,
];

#[path = "tables/wire_states.rs"]
mod wire_states;

pub use wire_states::WIRE_STATES;

/// Estado del polvo con esa potencia y estas conexiones laterales (`true` = lateral,
/// `false` = ninguna). Nunca devuelve estados con alguna conexión `arriba`.
pub fn wire_state(power: u8, sides: [bool; 4]) -> Option<i32> {
    WIRE_STATES
        .iter()
        .find(|(level, connections, _)| {
            *level == i32::from(power)
                && connections
                    .iter()
                    .zip(sides)
                    .all(|(&code, side)| code == u8::from(side))
        })
        .map(|&(_, _, id)| id)
}

/// Potencia del polvo `state`, o `None` si no es polvo de redstone.
pub fn wire_power(state: i32) -> Option<u8> {
    let index = WIRE_STATES
        .binary_search_by_key(&state, |&(_, _, id)| id)
        .ok()?;
    u8::try_from(WIRE_STATES[index].0).ok()
}

/// Si `state` es polvo de redstone.
pub fn is_wire(state: i32) -> bool {
    WIRE_STATES
        .binary_search_by_key(&state, |&(_, _, id)| id)
        .is_ok()
}

/// Si `state` es una palanca encendida.
pub fn is_lever_powered(state: i32) -> bool {
    LEVER_POWERED.binary_search(&state).is_ok()
}
