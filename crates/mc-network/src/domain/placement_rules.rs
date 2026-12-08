//! Estado de colocación de los bloques de la fase 2 (`getStateForPlacement`): hacia
//! dónde miran repetidores, comparadores, observadores y pistones, cómo se pegan
//! palancas, botones y trampillas, y los ajustes que distinguen lo que pone el
//! jugador (hojas persistentes, polvo que empieza en cruz).

use super::block_state::{self, tag};
use super::facing::Facing;
use super::redstone;

/// Objetos que prenden fuego.
pub const FLINT_AND_STEEL: i32 = 1005;
pub const FIRE_CHARGE: i32 = 1369;

/// Cara pulsada del paquete (0 abajo, 1 arriba, 2 norte, 3 sur, 4 oeste, 5 este).
pub fn face_direction(face: i32) -> Option<Facing> {
    match face {
        0 => Some(Facing::Down),
        1 => Some(Facing::Up),
        2 => Some(Facing::North),
        3 => Some(Facing::South),
        4 => Some(Facing::West),
        5 => Some(Facing::East),
        _ => None,
    }
}

/// Combina dos losas del mismo material. Al pulsar la losa directamente,
/// solo se puede rellenar su mitad libre, como en SlabBlock.canBeReplaced.
pub fn merge_slab(existing: i32, placed: i32, face: Option<Facing>, hit_y: f32) -> Option<i32> {
    let block = block_state::block(existing)?;
    if !block.name.ends_with("_slab") || block_state::name(placed) != block.name {
        return None;
    }
    let top = match block_state::get(existing, "type")? {
        "top" => true,
        "bottom" => false,
        _ => return None,
    };
    if let Some(face) = face {
        let fits = match face {
            Facing::Up => !top,
            Facing::Down => top,
            _ => (hit_y > 0.5) != top,
        };
        if !fits {
            return None;
        }
    }
    let double = block_state::with(existing, "type", "double");
    Some(block_state::with_bool(double, "waterlogged", false))
}

#[cfg(test)]
#[test]
fn slab_merge_respects_the_free_half_and_material() {
    let bottom = block_state::default_state("stone_slab");
    let top = block_state::with(bottom, "type", "top");
    let wet = block_state::with_bool(bottom, "waterlogged", true);
    let double = merge_slab(wet, bottom, Some(Facing::Up), 0.5).unwrap();
    assert_eq!(block_state::get(double, "type"), Some("double"));
    assert_eq!(block_state::get(double, "waterlogged"), Some("false"));
    assert_eq!(
        merge_slab(top, bottom, Some(Facing::Down), 0.5),
        Some(double)
    );
    assert_eq!(merge_slab(bottom, bottom, Some(Facing::North), 0.25), None);
    assert_eq!(
        merge_slab(bottom, bottom, Some(Facing::North), 0.75),
        Some(double)
    );
    assert_eq!(merge_slab(double, bottom, None, 0.5), None);
    assert_eq!(
        merge_slab(bottom, block_state::default_state("oak_slab"), None, 0.5),
        None
    );
}

/// Bloques que se apilan en la misma casilla (`SegmentableBlock`, velas, pepinillos,
/// huevos de tortuga): colocar otro del mismo suma uno hasta cuatro, conservando la
/// orientación del que ya estaba (`getStateForPlacement` con `state.is(this)`).
pub fn stack_more(existing: i32, placed: i32) -> Option<i32> {
    if !block_state::same_block(existing, placed) {
        return None;
    }
    let prop = match block_state::name(existing) {
        "leaf_litter" => "segment_amount",
        "pink_petals" | "wildflowers" => "flower_amount",
        "sea_pickle" => "pickles",
        "turtle_egg" => "eggs",
        name if name.ends_with("candle") => "candles",
        _ => return None,
    };
    let count: i32 = block_state::get(existing, prop)?.parse().ok()?;
    if count >= 4 {
        return None;
    }
    Some(block_state::with(existing, prop, &(count + 1).to_string()))
}

/// Hacia dónde mira el jugador en horizontal (`getHorizontalDirection`).
pub fn horizontal_facing(yaw: f32) -> Facing {
    let index = ((yaw / 90.0 + 0.5).floor() as i32).rem_euclid(4);
    [Facing::South, Facing::West, Facing::North, Facing::East][index as usize]
}

/// La dirección más cercana a la mirada (`getNearestLookingDirection`).
pub fn looking_facing(yaw: f32, pitch: f32) -> Facing {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let x = -yaw.sin() * pitch.cos();
    let y = -pitch.sin();
    let z = yaw.cos() * pitch.cos();
    if y.abs() >= x.abs() && y.abs() >= z.abs() {
        if y > 0.0 {
            Facing::Up
        } else {
            Facing::Down
        }
    } else if x.abs() >= z.abs() {
        if x > 0.0 {
            Facing::East
        } else {
            Facing::West
        }
    } else if z > 0.0 {
        Facing::South
    } else {
        Facing::North
    }
}

/// Ajusta el estado que va a colocar el jugador según la cara, la altura del clic y
/// su mirada. Los bloques que no son de esta fase salen igual.
pub fn adjust(state: i32, face: i32, hit_y: f32, yaw: f32, pitch: f32) -> i32 {
    let name = block_state::name(state);
    let set_facing = |state: i32, facing: Facing| block_state::with(state, "facing", facing.name());
    match name {
        "redstone_wire" => redstone::placed_wire(state),
        "repeater" | "comparator" => set_facing(state, horizontal_facing(yaw).opposite()),
        "observer" => set_facing(state, looking_facing(yaw, pitch)),
        "leaf_litter" | "pink_petals" | "wildflowers" => {
            set_facing(state, horizontal_facing(yaw).opposite())
        }
        "piston" | "sticky_piston" => set_facing(state, looking_facing(yaw, pitch).opposite()),
        "lever" => attach(state, face, yaw),
        _ if block_state::in_tag(state, tag::BUTTONS) => attach(state, face, yaw),
        _ if block_state::in_tag(state, tag::LEAVES) => {
            block_state::with_bool(state, "persistent", true)
        }
        _ if block_state::in_tag(state, tag::TRAPDOORS) => {
            let Some(clicked) = face_direction(face) else {
                return state;
            };
            if clicked.is_horizontal() {
                let half = if hit_y > 0.5 { "top" } else { "bottom" };
                block_state::with(set_facing(state, clicked), "half", half)
            } else {
                let half = if clicked == Facing::Up {
                    "bottom"
                } else {
                    "top"
                };
                block_state::with(
                    set_facing(state, horizontal_facing(yaw).opposite()),
                    "half",
                    half,
                )
            }
        }
        _ => state,
    }
}

/// Palanca o botón pegados a la cara pulsada (`FaceAttachedHorizontalDirectionalBlock`).
fn attach(state: i32, face: i32, yaw: f32) -> i32 {
    let Some(clicked) = face_direction(face) else {
        return state;
    };
    let (attachment, facing) = match clicked {
        Facing::Up => ("floor", horizontal_facing(yaw)),
        Facing::Down => ("ceiling", horizontal_facing(yaw)),
        side => ("wall", side),
    };
    block_state::with(
        block_state::with(state, "face", attachment),
        "facing",
        facing.name(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_view_picks_the_nearest_direction() {
        assert_eq!(horizontal_facing(0.0), Facing::South);
        assert_eq!(horizontal_facing(90.0), Facing::West);
        assert_eq!(horizontal_facing(180.0), Facing::North);
        assert_eq!(horizontal_facing(-90.0), Facing::East);
        assert_eq!(looking_facing(0.0, 80.0), Facing::Down);
        assert_eq!(looking_facing(0.0, -80.0), Facing::Up);
        assert_eq!(looking_facing(180.0, 10.0), Facing::North);
    }

    #[test]
    fn components_face_like_vanilla() {
        // Mirando al norte: el repetidor apunta su entrada hacia el jugador (sur).
        let repeater = adjust(block_state::default_state("repeater"), 1, 0.0, 180.0, 0.0);
        assert_eq!(block_state::get(repeater, "facing"), Some("south"));
        // El pistón mira hacia el jugador; mirando abajo, hacia arriba.
        let piston = adjust(block_state::default_state("piston"), 1, 0.0, 0.0, 80.0);
        assert_eq!(block_state::get(piston, "facing"), Some("up"));
        // Una palanca en la cara este de un bloque va en la pared, mirando al este.
        let lever = adjust(block_state::default_state("lever"), 5, 0.5, 0.0, 0.0);
        assert_eq!(block_state::get(lever, "face"), Some("wall"));
        assert_eq!(block_state::get(lever, "facing"), Some("east"));
        // Las hojas que pone el jugador no se pudren.
        let leaves = adjust(block_state::default_state("oak_leaves"), 1, 0.0, 0.0, 0.0);
        assert_eq!(block_state::get_bool(leaves, "persistent"), Some(true));
        // El polvo empieza en cruz.
        let wire = adjust(
            block_state::default_state("redstone_wire"),
            1,
            0.0,
            0.0,
            0.0,
        );
        assert_eq!(block_state::get(wire, "north"), Some("side"));
    }
}
