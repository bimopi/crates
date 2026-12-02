/// Emisión y opacidad de cada estado de bloque, en 26.3.
/// `emission` es la luz que emite (0-15) y `dampening` lo que frena la luz
/// (0 transparente, 15 opaco). La tabla está ordenada por estado.
#[derive(Clone, Copy)]
pub struct LightState {
    pub state: i32,
    pub emission: u8,
    pub dampening: u8,
}

#[path = "tables/light_states.rs"]
mod light_states;

pub use light_states::LIGHT_STATES;

fn table_entry(state: i32) -> Option<(u8, u8)> {
    LIGHT_STATES
        .binary_search_by_key(&state, |entry| entry.state)
        .ok()
        .map(|index| (LIGHT_STATES[index].emission, LIGHT_STATES[index].dampening))
}

/// Emisión y opacidad de un estado. Un estado desconocido es opaco.
///
/// La tabla solo trae el estado por defecto de cada bloque con objeto. El resto de
/// estados toma la luz de su estado por defecto, ajustada por `lit` (lámpara,
/// antorcha de redstone, hornos, velas...), y los bloques sin objeto (fuego, portales,
/// antorchas de pared) usan `missing_block_light`. Antes una lámpara encendida, una
/// antorcha de redstone apagada o el polvo con potencia contaban como piedra.
/// Se calcula una vez para todos los estados: la luz lo pide por cada celda.
pub fn light_state(state: i32) -> (u8, u8) {
    static TABLE: std::sync::OnceLock<Vec<(u8, u8)>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..super::block_state::block_count_states())
            .map(compute_light_state)
            .collect()
    });
    usize::try_from(state)
        .ok()
        .and_then(|index| table.get(index))
        .copied()
        .unwrap_or((0, 15))
}

fn compute_light_state(state: i32) -> (u8, u8) {
    if let Some(entry) = table_entry(state) {
        return entry;
    }
    let Some(block) = super::block_state::block(state) else {
        return (0, 15);
    };
    let (mut emission, mut dampening) =
        table_entry(block.default).unwrap_or_else(|| missing_block_light(block.name));
    if block.name.ends_with("_slab") && super::block_state::get(state, "type") == Some("double") {
        dampening = 15;
    }
    match super::block_state::get_bool(state, "lit") {
        Some(false) => emission = 0,
        Some(true) if emission == 0 => emission = lit_emission(block.name, state),
        _ => {}
    }
    if block.name == "light" {
        emission = super::block_state::get_int(state, "level").unwrap_or(15) as u8;
    }
    (emission, dampening)
}

/// Luz de los bloques sin objeto, que la tabla no trae. Ninguno es un cubo opaco.
fn missing_block_light(name: &str) -> (u8, u8) {
    let emission = match name {
        "fire" | "end_portal" | "end_gateway" => 15,
        "wall_torch" | "copper_wall_torch" | "cave_vines" | "cave_vines_plant" => 14,
        "nether_portal" => 11,
        "soul_fire" | "soul_wall_torch" => 10,
        "redstone_wall_torch" => 7,
        _ => 0,
    };
    (emission, 0)
}

/// Emisión de un bloque encendido cuyo estado por defecto está apagado (`litBlockEmission`).
fn lit_emission(name: &str, state: i32) -> u8 {
    match name {
        "redstone_lamp" | "campfire" => 15,
        "furnace" | "smoker" | "blast_furnace" => 13,
        "soul_campfire" => 10,
        "redstone_ore" | "deepslate_redstone_ore" => 9,
        "redstone_torch" | "redstone_wall_torch" => 7,
        _ if name.contains("candle") => {
            let candles = super::block_state::get_int(state, "candles").unwrap_or(1);
            (3 * candles).min(15) as u8
        }
        _ if name.ends_with("copper_bulb") => {
            if name.contains("oxidized") {
                4
            } else if name.contains("weathered") {
                8
            } else if name.contains("exposed") {
                12
            } else {
                15
            }
        }
        _ => 0,
    }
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
    fn states_without_an_entry_follow_their_block() {
        let lamp = crate::domain::block_state::default_state("redstone_lamp");
        let lit = crate::domain::block_state::with_bool(lamp, "lit", true);
        assert_eq!(light_state(lamp), (0, 15));
        assert_eq!(light_state(lit), (15, 15));
        let torch = crate::domain::block_state::default_state("redstone_torch");
        let off = crate::domain::block_state::with_bool(torch, "lit", false);
        assert_eq!(light_state(torch), (7, 0));
        assert_eq!(light_state(off), (0, 0));
        // El polvo con potencia no es opaco.
        let wire = crate::domain::block_state::with_int(
            crate::domain::block_state::default_state("redstone_wire"),
            "power",
            9,
        );
        assert_eq!(light_state(wire), (0, 0));
        assert_eq!(
            light_state(crate::domain::block_state::default_state("fire")),
            (15, 0)
        );
    }

    #[test]
    fn the_table_is_sorted_by_state() {
        for pair in LIGHT_STATES.windows(2) {
            assert!(pair[0].state < pair[1].state);
        }
    }
}
