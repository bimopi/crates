/// Estados de los bloques que caen (arena, grava, yunque, pólvora de hormigón,
/// huevo de dragón), en 26.3. Al quedarse sin apoyo se vuelven entidad y caen.
/// La tabla está ordenada para la búsqueda binaria.
pub const FALLING_STATES: &[i32] = &[
    121, 126, 127, 11212, 12962, 12963, 12964, 12965, 12966, 12967, 12968, 12969, 12970, 12971,
    12972, 12973, 18403, 18404, 18405, 18406, 18407, 18408, 18409, 18410, 18411, 18412, 18413,
    18414, 18415, 18416, 18417, 18418,
];

/// Tipo de entidad del bloque que cae.
pub const FALLING_ENTITY_TYPE: i32 = 52;

/// ¿Este estado cae cuando se queda sin apoyo?
pub fn is_falling(state: i32) -> bool {
    FALLING_STATES.binary_search(&state).is_ok()
}

