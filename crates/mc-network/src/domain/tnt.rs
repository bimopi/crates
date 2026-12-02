use super::block_breaking;
use super::redstone::signal::Signals;
use super::scheduled_ticks::TickRandom;
use super::survival;
use super::{BlockCoord, ClientboundPacket, Uuid};

/// Estados del bloque de TNT: `unstable=false` (por defecto) y `unstable=true`.
pub const TNT_STATES: &[i32] = &[3833, 3834];
/// Tipo de entidad `minecraft:tnt` en el registro de 26.3.
pub const TNT_ENTITY_TYPE: i32 = 136;
/// Cuatro segundos de mecha para el TNT encendido por redstone, como vanilla.
pub const PRIMED_FUSE_TICKS: i32 = 80;
const CHAIN_FUSE_MIN: i32 = 10;
const CHAIN_FUSE_RANGE: i32 = 20;
pub const RADIUS: i32 = 4;
/// Por encima de esta dureza el bloque sobrevive a la explosión (la obsidiana es 50).
const BLAST_HARDNESS_LIMIT: f32 = 50.0;
const GRAVITY: f64 = 0.04;
const DRAG: f64 = 0.98;
const GROUND_FRICTION: f64 = 0.7;
/// Dos radios: más allá de esta distancia la explosión no empuja el TNT.
const KNOCKBACK_RADIUS: f64 = 8.0;
/// Pequeño impulso hacia arriba que hace que el TNT empujado dé un salto.
const KNOCKBACK_HOP: f64 = 0.1;
const NEIGHBOURS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

pub fn is_tnt(state: i32) -> bool {
    TNT_STATES.contains(&state)
}

/// Los seis vecinos de `position`.
pub fn neighbours(position: BlockCoord) -> [BlockCoord; 6] {
    NEIGHBOURS.map(|delta| position.offset(delta))
}

/// ¿Le llega señal de redstone a `position`? (`hasNeighborSignal` de `TntBlock`:
/// palancas, antorchas, polvo que apunta hacia él, bloques alimentados...)
pub fn powered(state_at: impl Fn(BlockCoord) -> i32, position: BlockCoord) -> bool {
    Signals::new(&state_at).has_neighbor_signal(position)
}

/// Todas las casillas de la esfera de radio `RADIUS` alrededor de `center`, incluida la central.
pub fn explosion_cells(center: BlockCoord) -> Vec<BlockCoord> {
    let mut cells = Vec::new();
    for dx in -RADIUS..=RADIUS {
        for dy in -RADIUS..=RADIUS {
            for dz in -RADIUS..=RADIUS {
                if dx * dx + dy * dy + dz * dz <= RADIUS * RADIUS {
                    cells.push(center.offset((dx, dy, dz)));
                }
            }
        }
    }
    cells
}

/// Si la explosión puede quitar el bloque: rompible y menos duro que la obsidiana.
pub fn destructible(state: i32) -> bool {
    survival::break_time(state, None).is_some()
        && block_breaking::block_breaking(state)
            .is_some_and(|block| block.hardness < BLAST_HARDNESS_LIMIT)
}

/// Paquete que muestra un TNT encendido en `position`, centrado en su bloque.
pub fn add_entity_packet(entity_id: i32, position: BlockCoord) -> ClientboundPacket {
    ClientboundPacket::AddEntity {
        entity_id,
        uuid: Uuid::from_u128(0x7A00_0000_0000_0000 | u128::from(entity_id as u32)),
        entity_type: TNT_ENTITY_TYPE,
        x: f64::from(position.x) + 0.5,
        y: f64::from(position.y),
        z: f64::from(position.z) + 0.5,
        data: 0,
    }
}

/// Cuerpo de un TNT encendido: posición continua, velocidad y si descansa sobre un bloque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimedBody {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    pub on_ground: bool,
}

/// Mecha de un TNT que otra explosión enciende, al azar como `TntBlock.wasExploded`:
/// `nextInt(80 / 4) + 80 / 8`, de 10 a 29 tics. Antes dependía del id de la entidad.
pub fn chain_fuse(random: &mut TickRandom) -> i32 {
    random.next_int(CHAIN_FUSE_RANGE) + CHAIN_FUSE_MIN
}

/// Velocidad que una explosión en `center` añade a un TNT en `at`. `None` si está
/// fuera del radio o justo en el centro.
pub fn knockback(center: (f64, f64, f64), at: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
    let dx = at.0 - center.0;
    let dy = at.1 - center.1;
    let dz = at.2 - center.2;
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    if distance <= 0.0 || distance >= KNOCKBACK_RADIUS {
        return None;
    }
    let impact = 1.0 - distance / KNOCKBACK_RADIUS;
    Some((
        dx / distance * impact,
        dy / distance * impact + KNOCKBACK_HOP * impact,
        dz / distance * impact,
    ))
}

/// Daño de una explosión de potencia `RADIUS`, ajustado por distancia y por la
/// fracción del cuerpo que tiene línea de visión con el centro.
pub fn blast_damage(center: (f64, f64, f64), at: (f64, f64, f64), exposure: f64) -> f32 {
    let dx = at.0 - center.0;
    let dy = at.1 - center.1;
    let dz = at.2 - center.2;
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    let impact = (1.0 - distance / f64::from(RADIUS * 2)) * exposure.clamp(0.0, 1.0);
    if impact <= 0.0 {
        return 0.0;
    }
    (((impact * impact + impact) / 2.0 * 7.0 * f64::from(RADIUS * 2) + 1.0).floor()) as f32
}

/// Un tic de física del TNT: gravedad, choque con bloques (cada uno es un cubo),
/// aterrizaje y rozamiento.
pub fn step(body: &mut PrimedBody, solid: impl Fn(BlockCoord) -> bool) {
    body.vy -= GRAVITY;
    let mut nx = body.x + body.vx;
    let mut nz = body.z + body.vz;
    let mut ny = body.y + body.vy;
    if solid(cell(nx, body.y, body.z)) {
        nx = body.x;
        body.vx = 0.0;
    }
    if solid(cell(nx, body.y, nz)) {
        nz = body.z;
        body.vz = 0.0;
    }
    let mut on_ground = false;
    if body.vy < 0.0 {
        if let Some(top) = landing(nx, nz, body.y, ny, &solid) {
            ny = top;
            body.vy = 0.0;
            on_ground = true;
        }
    } else if solid(cell(nx, ny, nz)) {
        ny = body.y;
        body.vy = 0.0;
    }
    body.vx *= DRAG;
    body.vy *= DRAG;
    body.vz *= DRAG;
    if on_ground {
        body.vx *= GROUND_FRICTION;
        body.vz *= GROUND_FRICTION;
        body.vy = 0.0;
    }
    body.x = nx;
    body.y = ny;
    body.z = nz;
    body.on_ground = on_ground;
}

fn cell(x: f64, y: f64, z: f64) -> BlockCoord {
    BlockCoord::new(x.floor() as i32, y.floor() as i32, z.floor() as i32)
}

/// Cara superior del bloque sólido más alto que el cuerpo atraviesa al bajar de `y`
/// a `next_y` en su columna. `None` si no hay suelo entre medias.
fn landing(
    x: f64,
    z: f64,
    y: f64,
    next_y: f64,
    solid: &impl Fn(BlockCoord) -> bool,
) -> Option<f64> {
    let (column_x, column_z) = (x.floor() as i32, z.floor() as i32);
    let highest = y.floor() as i32 - 1;
    let lowest = next_y.floor() as i32;
    (lowest..=highest)
        .rev()
        .find(|&layer| solid(BlockCoord::new(column_x, layer, column_z)))
        .map(|layer| f64::from(layer + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::redstone_states::{wire_state, LEVER_POWERED, LEVER_UNPOWERED};

    fn floor_below_64(cell: BlockCoord) -> bool {
        cell.y <= 63
    }

    fn falling_at(x: f64, y: f64, z: f64) -> PrimedBody {
        PrimedBody {
            x,
            y,
            z,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            on_ground: false,
        }
    }

    #[test]
    fn both_tnt_states_are_tnt_and_air_or_stone_are_not() {
        assert!(is_tnt(3833));
        assert!(is_tnt(3834));
        assert!(!is_tnt(0));
        assert!(!is_tnt(1));
    }

    #[test]
    fn the_blast_is_a_sphere_of_257_cells() {
        let centre = BlockCoord::new(0, 64, 0);
        let cells = explosion_cells(centre);
        assert_eq!(cells.len(), 257);
        assert!(cells.contains(&centre));
        assert!(cells.contains(&BlockCoord::new(4, 64, 0)));
        assert!(!cells.contains(&BlockCoord::new(4, 65, 0)));
    }

    #[test]
    fn stone_is_destroyed_but_obsidian_and_bedrock_are_not() {
        assert!(destructible(1));
        assert!(!destructible(4925));
        assert!(!destructible(88));
        assert!(!destructible(0));
    }

    #[test]
    fn a_lit_lever_or_charged_dust_next_to_tnt_powers_it() {
        let tnt = BlockCoord::new(0, 64, 0);
        let lever = tnt.offset((0, 1, 0));
        assert!(powered(
            |near| if near == lever { LEVER_POWERED[0] } else { 0 },
            tnt
        ));
        assert!(!powered(
            |near| if near == lever { LEVER_UNPOWERED[0] } else { 0 },
            tnt
        ));
        let wire = tnt.offset((1, 0, 0));
        // Como vanilla, el polvo solo alimenta hacia donde apunta: aquí, al oeste (el TNT).
        let charged = wire_state(5, [false, false, false, true]).expect("estado de polvo");
        assert!(powered(|near| if near == wire { charged } else { 0 }, tnt));
        let empty = wire_state(0, [false; 4]).expect("estado de polvo");
        assert!(!powered(|near| if near == wire { empty } else { 0 }, tnt));
        assert!(!powered(|_| 0, tnt));
    }

    #[test]
    fn chain_fuse_is_random_between_10_and_29_ticks() {
        let mut random = TickRandom::new(9);
        let fuses: Vec<i32> = (0..500).map(|_| chain_fuse(&mut random)).collect();
        assert!(fuses.iter().all(|fuse| (10..=29).contains(fuse)));
        assert!(
            fuses.contains(&10) && fuses.contains(&29),
            "cubre todo el rango"
        );
    }

    #[test]
    fn knockback_is_absent_at_the_centre_and_beyond_eight_blocks() {
        let centre = (0.0, 64.0, 0.0);
        assert_eq!(knockback(centre, centre), None);
        assert_eq!(knockback(centre, (8.0, 64.0, 0.0)), None);
        assert_eq!(knockback(centre, (9.0, 64.0, 0.0)), None);
        assert!(knockback(centre, (7.9, 64.0, 0.0)).is_some());
    }

    #[test]
    fn knockback_is_stronger_up_close_and_points_away_from_the_blast() {
        let centre = (0.0, 64.0, 0.0);
        let near = knockback(centre, (2.0, 64.0, 0.0)).expect("dentro del radio");
        let far = knockback(centre, (6.0, 64.0, 0.0)).expect("dentro del radio");
        assert!(near.0 > far.0 && far.0 > 0.0);
        assert!((near.0 - 0.75).abs() < 1e-9);
        let (x, _, z) = knockback(centre, (-3.0, 64.0, 0.0)).expect("dentro del radio");
        assert!(x < 0.0);
        assert!(z.abs() < 1e-9);
    }

    #[test]
    fn blast_damage_falls_with_distance_and_exposure() {
        let centre = (0.0, 64.0, 0.0);
        assert_eq!(blast_damage(centre, centre, 1.0), 57.0);
        assert_eq!(blast_damage(centre, (4.0, 64.0, 0.0), 1.0), 22.0);
        assert_eq!(blast_damage(centre, centre, 0.0), 0.0);
        assert_eq!(blast_damage(centre, (8.0, 64.0, 0.0), 1.0), 0.0);
    }

    #[test]
    fn gravity_pulls_a_free_body_down_with_drag() {
        let mut body = falling_at(0.5, 70.0, 0.5);
        step(&mut body, |_| false);
        assert!((body.vy + 0.04 * 0.98).abs() < 1e-9);
        assert!(body.y < 70.0);
        assert!(!body.on_ground);
    }

    #[test]
    fn a_body_dropped_five_blocks_lands_on_the_floor() {
        let mut body = falling_at(0.5, 69.0, 0.5);
        for _ in 0..20 {
            step(&mut body, floor_below_64);
            if body.on_ground {
                break;
            }
        }
        assert!(body.on_ground);
        assert_eq!(body.y, 64.0);
        assert_eq!(body.vy, 0.0);
        step(&mut body, floor_below_64);
        assert!(body.on_ground);
        assert_eq!(body.y, 64.0);
    }

    #[test]
    fn a_wall_stops_horizontal_motion_on_that_axis() {
        let wall = |cell: BlockCoord| cell.x >= 2;
        let mut body = PrimedBody {
            vx: 1.0,
            ..falling_at(0.5, 70.0, 0.5)
        };
        for _ in 0..10 {
            step(&mut body, wall);
        }
        assert!(body.x < 2.0);
        assert_eq!(body.vx, 0.0);
        assert!(body.y < 70.0);
    }
}
