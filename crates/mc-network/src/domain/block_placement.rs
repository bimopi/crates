/// Cómo orienta la cara pulsada el estado del bloque colocado, como 26.3.
pub enum Orientation {
    /// Bloque con `axis`: x, y, z.
    Axis([i32; 3]),
    /// Escaleras: `facing` (norte, este, sur, oeste) + `half` (abajo, arriba).
    /// Índice: `facing * 2 + half`.
    Stairs([i32; 8]),
    /// Losa: media losa abajo y arriba.
    Slab { bottom: i32, top: i32 },
    /// `facing` horizontal opuesto al jugador (norte, este, sur, oeste).
    Facing([i32; 4]),
    /// Antorcha: de pie y de pared (norte, este, sur, oeste).
    Torch { floor: i32, wall: [i32; 4] },
}

/// Orientación de un objeto colocable. Sólo están los que no usan el estado por defecto.
pub struct Placeable {
    pub item_id: i32,
    pub default_state: i32,
    pub orientation: Orientation,
}

#[path = "tables/placeables.rs"]
mod placeables;

pub use placeables::PLACEABLES;

/// Orientación de un objeto, si la cara cambia su estado.
pub fn placeable(item_id: i32) -> Option<&'static Placeable> {
    PLACEABLES
        .binary_search_by_key(&item_id, |entry| entry.item_id)
        .ok()
        .map(|index| &PLACEABLES[index])
}

impl Placeable {
    /// Estado a colocar según la cara pulsada (`face`: 0 abajo, 1 arriba, 2 norte,
    /// 3 sur, 4 oeste, 5 este), la altura del clic dentro del bloque (`hit_y`,
    /// 0..1) y el giro del jugador (`yaw`, en grados).
    pub fn state_for(&self, face: i32, hit_y: f32, yaw: f32) -> i32 {
        match &self.orientation {
            Orientation::Axis(states) => states[axis_index(face)],
            Orientation::Stairs(states) => {
                let facing = player_facing(yaw);
                let half = half_index(face, hit_y);
                states[(facing * 2 + half) as usize]
            }
            Orientation::Slab { bottom, top } => {
                if half_index(face, hit_y) == 1 {
                    *top
                } else {
                    *bottom
                }
            }
            Orientation::Facing(states) => {
                states[((player_facing(yaw) + 2) % 4) as usize]
            }
            Orientation::Torch { floor, wall } => match face_facing(face) {
                Some(index) => wall[index as usize],
                None => *floor,
            },
        }
    }
}

/// Índice del eje de la cara: 0 x, 1 y, 2 z.
fn axis_index(face: i32) -> usize {
    match face {
        0 | 1 => 1,
        2 | 3 => 2,
        _ => 0,
    }
}

/// Índice de `half`: 0 abajo, 1 arriba. Como vanilla, arriba solo si se pulsa la
/// cara de abajo o si se pulsa un lado por encima de la mitad del bloque.
fn half_index(face: i32, hit_y: f32) -> i32 {
    if face != 0 && (face == 1 || hit_y <= 0.5) {
        0
    } else {
        1
    }
}

/// Dirección horizontal del jugador (0 norte, 1 este, 2 sur, 3 oeste) desde el giro.
fn player_facing(yaw: f32) -> i32 {
    let index = ((yaw / 90.0 + 0.5).floor() as i32) & 3;
    match index {
        0 => 2,
        1 => 3,
        2 => 0,
        _ => 1,
    }
}

/// Cara horizontal (0 norte, 1 este, 2 sur, 3 oeste), o `None` si es arriba o abajo.
fn face_facing(face: i32) -> Option<i32> {
    match face {
        2 => Some(0),
        5 => Some(1),
        3 => Some(2),
        4 => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_take_the_axis_of_the_clicked_face() {
        let log = placeable(163).unwrap(); // oak_log
        assert_eq!(log.state_for(1, 0.5, 0.0), 140); // arriba -> y
        assert_eq!(log.state_for(2, 0.5, 0.0), 141); // norte -> z
        assert_eq!(log.state_for(5, 0.5, 0.0), 139); // este -> x
        assert_eq!(log.state_for(0, 0.5, 0.0), 140); // abajo -> y
    }

    #[test]
    fn slabs_follow_the_clicked_face_and_height() {
        let slab = placeable(341).unwrap(); // oak_slab
        assert_eq!(slab.state_for(1, 0.5, 0.0), 15180); // arriba -> abajo
        assert_eq!(slab.state_for(0, 0.5, 0.0), 15178); // abajo -> arriba
        assert_eq!(slab.state_for(2, 0.4, 0.0), 15180); // lado bajo -> abajo
        assert_eq!(slab.state_for(2, 0.6, 0.0), 15178); // lado alto -> arriba
    }

    #[test]
    fn stairs_face_the_player() {
        let stairs = placeable(14).unwrap(); // tuff_stairs
        assert_eq!(stairs.state_for(1, 0.5, 0.0), 26847); // mirando sur -> sur, abajo
        assert_eq!(stairs.state_for(1, 0.5, 180.0), 26827); // mirando norte -> norte, abajo
        assert_eq!(stairs.state_for(0, 0.5, 0.0), 26837); // cara de abajo -> arriba
    }

    #[test]
    fn torches_hang_on_the_wall_or_stand() {
        let torch = placeable(395).unwrap();
        assert_eq!(torch.state_for(1, 0.5, 0.0), 4926); // de pie
        assert_eq!(torch.state_for(2, 0.5, 0.0), 4927); // pared norte
        assert_eq!(torch.state_for(5, 0.5, 0.0), 4930); // pared este
        assert_eq!(torch.state_for(4, 0.5, 0.0), 4929); // pared oeste
        assert_eq!(torch.state_for(3, 0.5, 0.0), 4928); // pared sur
    }

    #[test]
    fn the_player_facing_and_half_helpers_match_vanilla() {
        assert_eq!(player_facing(0.0), 2); // sur
        assert_eq!(player_facing(180.0), 0); // norte
        assert_eq!(player_facing(90.0), 3); // oeste
        assert_eq!(player_facing(270.0), 1); // este
        assert_eq!(half_index(1, 0.5), 0);
        assert_eq!(half_index(0, 0.5), 1);
        assert_eq!(half_index(2, 0.6), 1);
        assert_eq!(half_index(2, 0.4), 0);
    }
}
