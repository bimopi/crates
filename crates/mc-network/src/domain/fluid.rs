//! Agua y lava: niveles, fuentes y las reglas de flujo de un autómata celular
//! simplificado (no sigue los tiempos exactos de vanilla).
//!
//! Los estados van de 16 en 16: nivel 0 (fuente) a 7, y luego los mismos niveles
//! con el bit alto puesto, que aquí llamamos "cayendo".

use super::flat_world::{BLOCK_STATE_AIR, BLOCK_STATE_STONE};

/// Adoquín: lava que fluye y toca agua. Estado por defecto de 26.3.
pub const COBBLESTONE: i32 = 14;
/// Obsidiana: fuente de lava que toca agua. Estado por defecto de 26.3.
pub const OBSIDIAN: i32 = 4925;

/// Estado de una fuente de agua (nivel 0).
pub const WATER: i32 = 89;
/// Estado de una fuente de lava (nivel 0).
pub const LAVA: i32 = 105;

/// Estados de agua (fuente y niveles que fluyen).
const WATER_RANGE: std::ops::RangeInclusive<i32> = WATER..=WATER + 15;
/// Estados de lava (fuente y niveles que fluyen).
const LAVA_RANGE: std::ops::RangeInclusive<i32> = LAVA..=LAVA + 15;

/// ¿Es un estado de agua?
pub fn is_water(state: i32) -> bool {
    WATER_RANGE.contains(&state)
}

/// ¿Es un estado de lava?
pub fn is_lava(state: i32) -> bool {
    LAVA_RANGE.contains(&state)
}

/// ¿Es agua o lava?
pub fn is_fluid(state: i32) -> bool {
    is_water(state) || is_lava(state)
}

/// Pérdida de nivel al fluir horizontalmente (`WaterFluid.getDropOff`, `LavaFluid.getDropOff`).
/// En el Nether (`fast_lava`), la lava baja solo 1 nivel por bloque, como el agua.
pub fn drop_off_in(state: i32, fast_lava: bool) -> i32 {
    if is_water(state) {
        1
    } else if is_lava(state) {
        if fast_lava { 1 } else { 2 }
    } else {
        0
    }
}

/// Pérdida de nivel al fluir horizontalmente en el Overworld.
/// El agua baja un nivel y la lava, dos, como `WaterFluid` y `LavaFluid`.
pub fn drop_off(state: i32) -> i32 {
    drop_off_in(state, false)
}

/// Base del fluido (89 agua, 105 lava), o 0 si no es un fluido.
pub fn base(state: i32) -> i32 {
    if is_water(state) {
        WATER
    } else if is_lava(state) {
        LAVA
    } else {
        0
    }
}

/// Nivel efectivo 0..=7, o -1 si no es un fluido. El nivel real (0..=15) es
/// `state - base`; los valores 8..=15 son los mismos niveles 0..=7 cayendo.
pub fn level(state: i32) -> i32 {
    if is_fluid(state) {
        (state - base(state)) & 7
    } else {
        -1
    }
}

/// Es fuente si su nivel es 0 y no está cayendo.
pub fn is_source(state: i32) -> bool {
    is_fluid(state) && level(state) == 0 && !is_falling(state)
}

/// Está cayendo (el bit alto del rango está puesto).
pub fn is_falling(state: i32) -> bool {
    is_fluid(state) && state >= base(state) + 8
}

/// Compone el estado del mismo fluido con `level` y, si toca, el bit de caída.
pub fn with_level(state: i32, level: i32, falling: bool) -> i32 {
    base(state) + level + if falling { 8 } else { 0 }
}

/// Nivel que le toca a un bloque de fluido según sus vecinos. `above` es el
/// bloque de arriba y `sides` los cuatro laterales. Devuelve el estado nuevo,
/// o `None` si el fluido debe desaparecer (se seca).
pub fn settle(state: i32, above: i32, sides: [i32; 4]) -> Option<i32> {
    settle_with_rules(state, above, BLOCK_STATE_AIR, sides, false, false)
}

/// Como `settle`, aplicando la conversión a fuente (`FlowingFluid.getNewLiquid`: 2+ fuentes
/// horizontales con suelo sólido o fuente debajo) y el `drop_off` de lava rápida en el Nether.
pub fn settle_with_rules(
    state: i32,
    above: i32,
    below: i32,
    sides: [i32; 4],
    can_convert_to_source: bool,
    fast_lava: bool,
) -> Option<i32> {
    if !is_fluid(state) {
        return None;
    }
    // Una fuente nunca se seca.
    if is_source(state) {
        return Some(state);
    }
    let fluid = base(state);
    let mut neighbour_sources = 0;
    for side in sides {
        if is_source(side) && base(side) == fluid {
            neighbour_sources += 1;
        }
    }
    if can_convert_to_source && neighbour_sources >= 2 {
        let solid_below = below != BLOCK_STATE_AIR && !is_fluid(below);
        let source_below = is_source(below) && base(below) == fluid;
        if solid_below || source_below {
            return Some(fluid);
        }
    }
    let mut feed = 8;
    let mut falling = false;
    if is_fluid(above) && base(above) == fluid {
        falling = true;
        // Solo una fuente, o la columna que cae desde ella, reinicia el nivel.
        // El agua que ya fluyó y luego baja conserva el nivel: si no, cada
        // escalón vuelve a empezar un charco de siete bloques.
        feed = if is_source(above) || (is_falling(above) && level(above) == 0) {
            0
        } else {
            level(above)
        };
    }
    for side in sides {
        if is_fluid(side) && base(side) == fluid {
            feed = feed.min(level(side) + lateral_loss_in(side, fast_lava));
        }
    }
    if feed > 7 {
        None
    } else {
        Some(with_level(state, feed, falling))
    }
}

/// Pérdida lateral aplicada tanto al emitir el flujo como al recalcular su destino.
fn lateral_loss_in(source: i32, fast_lava: bool) -> i32 {
    if is_falling(source) {
        1
    } else {
        drop_off_in(source, fast_lava)
    }
}

/// La lava que toca agua por arriba o por un lado se apaga. Una fuente pasa a
/// obsidiana y la que fluye, a adoquín. El agua de debajo no cuenta: esa celda
/// se convierte en piedra cuando la lava cae sobre ella.
pub fn lava_quenched(state: i32, above: i32, sides: [i32; 4]) -> Option<i32> {
    if !is_lava(state) {
        return None;
    }
    let touches = is_water(above) || sides.into_iter().any(is_water);
    if !touches {
        return None;
    }
    Some(if is_source(state) {
        OBSIDIAN
    } else {
        COBBLESTONE
    })
}

/// Hacia dónde se derrama un bloque de fluido: la celda de abajo y las
/// laterales, con el estado que les tocaría (solo si hoy están en aire).
/// El índice 0 es la celda de abajo y 1..=4 las cuatro laterales.
pub fn spread(state: i32, below: i32, sides: [i32; 4]) -> Vec<(usize, i32)> {
    spread_in(state, below, sides, false)
}

/// Como `spread`, con el `drop_off` de lava rápida en el Nether.
pub fn spread_in(state: i32, below: i32, sides: [i32; 4], fast_lava: bool) -> Vec<(usize, i32)> {
    let mut out = Vec::new();
    // La lava que cae sobre agua deja piedra en esa celda y no la ocupa.
    if is_lava(state) && is_water(below) {
        out.push((0, BLOCK_STATE_STONE));
        if is_falling(state) {
            return out;
        }
    } else if below == BLOCK_STATE_AIR {
        // Cae con el nivel que ya tiene. Ponerlo a 0 haría que, al aterrizar,
        // se derramara como si acabara de salir de una fuente.
        out.push((0, with_level(state, level(state), true)));
        // Lo que cae en el aire no se derrama a los lados: solo al aterrizar
        // sobre algo. Si no, cada columna de agua generaría más columnas sin fin.
        return out;
    }
    // Una columna que cae no se derrama, ni sobre otro líquido ni sobre una
    // columna. Solo se derrama una superficie sobre un estanque quieto, o lo que
    // aterriza sobre suelo sólido.
    if is_fluid(below) && (is_falling(state) || is_falling(below)) {
        return out;
    }
    // Las laterales pierden nivel según el tipo de fluido, hasta el 7.
    let current = level(state);
    let drop_off = lateral_loss_in(state, fast_lava);
    if current + drop_off <= 7 {
        for (index, side) in sides.iter().enumerate() {
            if *side == BLOCK_STATE_AIR {
                out.push((index + 1, with_level(state, current + drop_off, false)));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lava_al_pie_de_un_escalon_no_se_seca_y_reaparece() {
        let falling = with_level(LAVA, 6, true);
        let air = BLOCK_STATE_AIR;
        let spread = spread(falling, BLOCK_STATE_STONE, [air; 4]);
        let lateral = with_level(LAVA, 7, false);
        assert!(spread.contains(&(1, lateral)));
        assert_eq!(
            settle(lateral, air, [falling, air, air, air]),
            Some(lateral)
        );
    }

    #[test]
    fn the_ranges_and_levels_match_the_block_states() {
        assert!(is_water(WATER));
        assert!(is_water(WATER + 15));
        assert!(!is_water(WATER + 16));
        assert!(is_lava(LAVA));
        assert!(is_lava(LAVA + 15));
        assert!(!is_lava(LAVA + 16));
        assert!(is_fluid(WATER) && is_fluid(LAVA));
        assert!(!is_fluid(BLOCK_STATE_AIR));
        assert_eq!(base(WATER), WATER);
        assert_eq!(base(LAVA), LAVA);
        assert_eq!(base(BLOCK_STATE_AIR), 0);
        assert_eq!(level(WATER), 0);
        assert_eq!(level(WATER + 7), 7);
        assert_eq!(level(WATER + 8), 0); // nivel 0 pero cayendo
        assert_eq!(level(LAVA + 3), 3);
        assert_eq!(level(BLOCK_STATE_AIR), -1);
        assert_eq!(with_level(WATER, 3, false), WATER + 3);
        assert_eq!(with_level(WATER, 0, true), WATER + 8);
        assert_eq!(with_level(LAVA, 5, true), LAVA + 13);
    }

    #[test]
    fn a_source_is_a_source_and_never_dries() {
        assert!(is_source(WATER));
        assert!(is_source(LAVA));
        assert!(!is_source(WATER + 1));
        assert!(!is_source(WATER + 8)); // nivel 0, pero cayendo
        assert_eq!(settle(WATER, BLOCK_STATE_AIR, [0, 0, 0, 0]), Some(WATER));
        assert_eq!(settle(LAVA, BLOCK_STATE_AIR, [0, 0, 0, 0]), Some(LAVA));
    }

    #[test]
    fn a_flowing_block_next_to_a_source_settles_to_level_one() {
        assert_eq!(
            settle(WATER + 3, BLOCK_STATE_AIR, [WATER, 0, 0, 0]),
            Some(WATER + 1)
        );
        assert_eq!(
            settle(LAVA + 3, BLOCK_STATE_AIR, [0, LAVA, 0, 0]),
            Some(LAVA + 2)
        );
        // Bajo una fuente cae con nivel 0. Bajo agua que ya fluye, conserva el nivel.
        assert_eq!(settle(WATER + 3, WATER, [0, 0, 0, 0]), Some(WATER + 8));
        assert_eq!(
            settle(WATER + 3, WATER + 4, [0, 0, 0, 0]),
            Some(WATER + 8 + 4)
        );
    }

    #[test]
    fn a_flowing_block_without_a_source_dries() {
        assert_eq!(settle(WATER + 3, BLOCK_STATE_AIR, [0, 0, 0, 0]), None);
        assert_eq!(settle(LAVA + 2, BLOCK_STATE_AIR, [0, 0, 0, 0]), None);
    }

    #[test]
    fn falling_water_in_the_air_does_not_spread_sideways() {
        // Cayendo sobre el aire solo baja; al aterrizar (suelo debajo) se derrama.
        let falling = with_level(WATER, 0, true);
        let in_air = spread(falling, BLOCK_STATE_AIR, [0, 0, 0, 0]);
        assert_eq!(in_air.len(), 1);
        assert_eq!(in_air[0].0, 0);
        // El nivel 4 no se borra al bajar.
        let kept = spread(WATER + 4, BLOCK_STATE_AIR, [0, 0, 0, 0]);
        assert_eq!(kept, vec![(0, WATER + 8 + 4)]);
        let landed = spread(falling, 1, [0, 0, 0, 0]);
        assert_eq!(landed.len(), 4);
        assert!(landed.iter().all(|(index, _)| *index != 0));
    }

    #[test]
    fn a_source_spreads_to_the_four_sides_only_when_it_has_ground() {
        // Sobre el aire solo cae.
        let in_air = spread(WATER, BLOCK_STATE_AIR, [0, 0, 0, 0]);
        assert_eq!(in_air, vec![(0, WATER + 8)]);
        // Sobre suelo se derrama a los cuatro lados.
        let on_ground = spread(WATER, 1, [0, 0, 0, 0]);
        assert_eq!(on_ground.len(), 4);
        assert!(on_ground.iter().all(|(_, state)| *state == WATER + 1));
        // Nada que hacer si las casillas no son aire.
        assert!(spread(WATER, 1, [1, 1, 1, 1]).is_empty());
    }

    #[test]
    fn lava_next_to_water_becomes_obsidian_or_cobble_and_falling_onto_it_becomes_stone() {
        assert_eq!(
            lava_quenched(LAVA, BLOCK_STATE_AIR, [WATER, 0, 0, 0]),
            Some(OBSIDIAN)
        );
        assert_eq!(lava_quenched(LAVA, WATER, [0, 0, 0, 0]), Some(OBSIDIAN));
        assert_eq!(
            lava_quenched(LAVA + 2, BLOCK_STATE_AIR, [0, WATER + 1, 0, 0]),
            Some(COBBLESTONE)
        );
        // El agua de debajo no apaga la lava: la celda de abajo pasa a piedra.
        assert_eq!(lava_quenched(LAVA, BLOCK_STATE_AIR, [0, 0, 0, 0]), None);
        let onto_water = spread(LAVA, WATER, [0, 0, 0, 0]);
        assert_eq!(onto_water[0], (0, BLOCK_STATE_STONE));
        assert_eq!(onto_water.len(), 5);
        let falling = spread(with_level(LAVA, 0, true), WATER, [0, 0, 0, 0]);
        assert_eq!(falling, vec![(0, BLOCK_STATE_STONE)]);
        // El agua no entra en la lava.
        assert!(spread(WATER, 1, [LAVA, 1, 1, 1])
            .iter()
            .all(|(index, _)| *index != 1));
    }

    #[test]
    fn two_adjacent_water_sources_convert_flowing_water_to_source_over_solid_or_source() {
        let air = BLOCK_STATE_AIR;
        // Dos fuentes adyacentes con piedra debajo -> fuente infinita (`FlowingFluid.getNewLiquid`).
        assert_eq!(
            settle_with_rules(WATER + 1, air, BLOCK_STATE_STONE, [WATER, WATER, air, air], true, false),
            Some(WATER)
        );
        // Sin suelo sólido ni fuente debajo -> sigue fluyendo, no se convierte.
        assert_eq!(
            settle_with_rules(WATER + 1, air, air, [WATER, WATER, air, air], true, false),
            Some(WATER + 1)
        );
        // Con la regla desactivada -> no se convierte.
        assert_eq!(
            settle_with_rules(WATER + 1, air, BLOCK_STATE_STONE, [WATER, WATER, air, air], false, false),
            Some(WATER + 1)
        );
        // En el Nether la lava baja 1 nivel por bloque en vez de 2.
        let nether_spread = spread_in(LAVA, BLOCK_STATE_STONE, [air; 4], true);
        assert!(nether_spread.contains(&(1, LAVA + 1)));
    }
}
