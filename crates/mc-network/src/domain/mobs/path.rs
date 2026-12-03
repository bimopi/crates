//! Camino corto de una criatura (`PathNavigation` reducido): cuatro direcciones,
//! sube un bloque y, si es un monstruo, baja hasta tres. No es el A* de vanilla;
//! alcanza para no clavarse en un muro y no tirar a una vaca por un precipicio.

use std::collections::{HashMap, VecDeque};

/// Aire, sólido o agua. El agua se pisa; la lava cuenta como aire (no es suelo).
pub const AIR: u8 = 0;
pub const SOLID: u8 = 1;
pub const WATER: u8 = 2;

const MAX_NODES: usize = 256;
const HORIZONTAL_LIMIT: i32 = 16;

/// Siguiente casilla `(x, y de los pies, z)` hacia `goal` (x, z). `None` si ya está
/// en la casilla o no hay camino con el límite de nodos.
pub fn next_step(
    origin: (i32, i32, i32),
    goal: (i32, i32),
    body_blocks: i32,
    allow_drop: bool,
    kind: impl Fn(i32, i32, i32) -> u8,
) -> Option<(i32, i32, i32)> {
    // El centro puede estar ya sobre el escalón de abajo mientras la cola del cuerpo
    // sigue apoyada arriba. Desde esa altura el siguiente bloque parece un precipicio
    // de dos y el camino devuelve al animal al bloque del que quería bajar.
    let origin = (
        origin.0,
        grounded_feet(origin.0, origin.2, origin.1, body_blocks, allow_drop, &kind),
        origin.2,
    );
    if origin.0 == goal.0 && origin.2 == goal.1 {
        return None;
    }
    let mut queue = VecDeque::new();
    let mut parent = HashMap::new();
    queue.push_back(origin);
    parent.insert(origin, origin);
    let mut expanded = 0usize;
    while let Some(node) = queue.pop_front() {
        if node.0 == goal.0 && node.2 == goal.1 {
            return Some(first_step(&parent, origin, node));
        }
        if expanded >= MAX_NODES {
            break;
        }
        expanded += 1;
        if (node.0 - origin.0).abs() > HORIZONTAL_LIMIT
            || (node.2 - origin.2).abs() > HORIZONTAL_LIMIT
        {
            continue;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let x = node.0 + dx;
            let z = node.2 + dz;
            let Some(y) = stand_y(x, z, node.1, body_blocks, allow_drop, &kind) else {
                continue;
            };
            let next = (x, y, z);
            if parent.contains_key(&next) {
                continue;
            }
            parent.insert(next, node);
            queue.push_back(next);
        }
    }
    None
}

/// Altura de los pies en la columna del centro si ya puede apoyarse más abajo.
/// Si sigue de pie en su bloque, devuelve `feet_y`.
pub fn grounded_feet(
    x: i32,
    z: i32,
    feet_y: i32,
    body_blocks: i32,
    allow_drop: bool,
    kind: &impl Fn(i32, i32, i32) -> u8,
) -> i32 {
    match stand_y(x, z, feet_y, body_blocks, allow_drop, kind) {
        Some(stand) if stand < feet_y => stand,
        _ => feet_y,
    }
}

/// Altura de los pies en `(x, z)` viniendo de `feet_y`. Prefiere el mismo nivel,
/// luego subir uno, luego bajar.
pub fn stand_y(
    x: i32,
    z: i32,
    feet_y: i32,
    body_blocks: i32,
    allow_drop: bool,
    kind: &impl Fn(i32, i32, i32) -> u8,
) -> Option<i32> {
    let body_blocks = body_blocks.max(1);
    for dy in [0, 1, -1, -2, -3] {
        if dy < -1 && !allow_drop {
            continue;
        }
        let y = feet_y + dy;
        if fits(x, y, z, body_blocks, kind) {
            return Some(y);
        }
    }
    None
}

fn fits(x: i32, y: i32, z: i32, body_blocks: i32, kind: &impl Fn(i32, i32, i32) -> u8) -> bool {
    let clear = (0..body_blocks).all(|height| kind(x, y + height, z) != SOLID);
    if !clear {
        return false;
    }
    let below = kind(x, y - 1, z);
    below == SOLID || below == WATER || kind(x, y, z) == WATER
}

fn first_step(
    parent: &HashMap<(i32, i32, i32), (i32, i32, i32)>,
    origin: (i32, i32, i32),
    mut cursor: (i32, i32, i32),
) -> (i32, i32, i32) {
    loop {
        let previous = parent[&cursor];
        if previous == origin {
            return cursor;
        }
        cursor = previous;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground(wall: bool) -> impl Fn(i32, i32, i32) -> u8 {
        move |x, y, z| {
            if y < 64 {
                return SOLID;
            }
            if wall && x == 1 && (64..66).contains(&y) && (-1..=1).contains(&z) {
                return SOLID;
            }
            AIR
        }
    }

    #[test]
    fn an_open_path_steps_straight_toward_the_goal() {
        let step = next_step((0, 64, 0), (4, 0), 2, true, ground(false)).unwrap();
        assert_eq!(step, (1, 64, 0));
    }

    #[test]
    fn a_wall_sends_the_first_step_to_the_side() {
        let step = next_step((0, 64, 0), (4, 0), 2, true, ground(true)).unwrap();
        assert_ne!((step.0, step.2), (1, 0));
        assert!(step.2.abs() >= 1 || step.0 < 1, "{step:?}");
    }

    #[test]
    fn a_passive_does_not_step_off_a_cliff_a_monster_can() {
        let cliff = |x, y, _z| {
            if x >= 1 {
                if y < 62 {
                    SOLID
                } else {
                    AIR
                }
            } else if y < 64 {
                SOLID
            } else {
                AIR
            }
        };
        assert!(next_step((0, 64, 0), (2, 0), 2, false, cliff).is_none());
        let down = next_step((0, 64, 0), (2, 0), 2, true, cliff).unwrap();
        assert_eq!(down.0, 1);
        assert!(down.1 < 64);
    }

    #[test]
    fn hovering_over_the_next_step_keeps_going_down() {
        let stair = |x: i32, y: i32, _z: i32| {
            let floor = 70 - x.max(0).min(6);
            if y < floor { SOLID } else { AIR }
        };
        // El centro ya pisa la columna de altura 69, pero los pies siguen en 70.
        let step = next_step((1, 70, 0), (4, 0), 2, false, stair).unwrap();
        assert!(step.0 > 1, "volvió arriba: {step:?}");
        assert!(step.1 < 70, "no baja: {step:?}");
    }
}
