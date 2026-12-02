
/// `PortalForcer.createPortal`: busca dónde cabe un portal de 2×3 cerca de `origin` y
/// devuelve su esquina inferior y los bloques que hay que poner. Si no cabe en ningún
/// sitio, lo hace flotando con una plataforma de obsidiana de 3×2.
pub fn create_portal(
    world: &PortalWorld,
    origin: BlockCoord,
    axis: Axis,
) -> Option<(BlockCoord, Vec<(BlockCoord, i32)>)> {
    let direction = axis.step();
    let clockwise = axis.clockwise();
    let mut best_full: Option<(i64, BlockCoord)> = None;
    let mut best_partial: Option<(i64, BlockCoord)> = None;
    let distance = |cell: BlockCoord| {
        let (dx, dy, dz) = (
            i64::from(origin.x - cell.x),
            i64::from(origin.y - cell.y),
            i64::from(origin.z - cell.z),
        );
        dx * dx + dy * dy + dz * dz
    };
    for column in spiral_around(origin, 16) {
        let height = world
            .max_placeable_y
            .min((world.motion_blocking)(column.x, column.z));
        let mut y = height;
        while y >= world.min_y {
            let cell = BlockCoord::new(column.x, y, column.z);
            if can_replace((world.get)(cell)) {
                let first_empty = y;
                while y > world.min_y
                    && can_replace((world.get)(BlockCoord::new(column.x, y - 1, column.z)))
                {
                    y -= 1;
                }
                if y + 4 <= world.max_placeable_y {
                    let delta = first_empty - y;
                    if delta <= 0 || delta >= 3 {
                        let base = BlockCoord::new(column.x, y, column.z);
                        if world.can_host_frame(base, direction, clockwise, 0) {
                            let d = distance(base);
                            if world.can_host_frame(base, direction, clockwise, -1)
                                && world.can_host_frame(base, direction, clockwise, 1)
                                && best_full.is_none_or(|(best, _)| best > d)
                            {
                                best_full = Some((d, base));
                            }
                            if best_full.is_none() && best_partial.is_none_or(|(best, _)| best > d)
                            {
                                best_partial = Some((d, base));
                            }
                        }
                    }
                }
            }
            y -= 1;
        }
    }
    let mut changes = Vec::new();
    let corner = match best_full.or(best_partial) {
        Some((_, corner)) => corner,
        None => {
            let min_start = (world.min_y + 1).max(70);
            let max_start = world.max_placeable_y - 9;
            if max_start < min_start {
                return None;
            }
            let corner = BlockCoord::new(
                origin.x - direction.0,
                origin.y.clamp(min_start, max_start),
                origin.z - direction.1,
            );
            for side in -1..2 {
                for width in 0..2 {
                    for height in -1..3 {
                        let state = if height < 0 {
                            OBSIDIAN
                        } else {
                            BLOCK_STATE_AIR
                        };
                        let cell = corner.offset((
                            width * direction.0 + side * clockwise.0,
                            height,
                            width * direction.1 + side * clockwise.1,
                        ));
                        changes.push((cell, state));
                    }
                }
            }
            corner
        }
    };
    for width in -1..3 {
        for height in -1..4 {
            if width == -1 || width == 2 || height == -1 || height == 3 {
                changes.push((
                    corner.offset((width * direction.0, height, width * direction.1)),
                    OBSIDIAN,
                ));
            }
        }
    }
    let portal = portal_state(axis);
    for width in 0..2 {
        for height in 0..3 {
            changes.push((
                corner.offset((width * direction.0, height, width * direction.1)),
                portal,
            ));
        }
    }
    Some((corner, changes))
}

/// `PortalForcer.findClosestPortalPosition`: el bloque de portal más cercano dentro del
/// cuadrado de radio `radius` (sin límite vertical); a igual distancia, el más bajo.
pub fn closest_portal(
    portals: impl Iterator<Item = BlockCoord>,
    center: BlockCoord,
    radius: i32,
) -> Option<BlockCoord> {
    portals
        .filter(|p| (p.x - center.x).abs() <= radius && (p.z - center.z).abs() <= radius)
        .min_by_key(|p| {
            let (dx, dy, dz) = (
                i64::from(p.x - center.x),
                i64::from(p.y - center.y),
                i64::from(p.z - center.z),
            );
            (dx * dx + dy * dy + dz * dz, p.y)
        })
}

/// Dónde se queda el jugador al salir por el portal que contiene `portal`: en el
/// centro del rectángulo de portal, a ras de su suelo.
pub fn arrival_point(get: &impl Fn(BlockCoord) -> i32, portal: BlockCoord) -> (f64, f64, f64) {
    let Some(axis) = portal_axis(get(portal)) else {
        return (
            f64::from(portal.x) + 0.5,
            f64::from(portal.y),
            f64::from(portal.z) + 0.5,
        );
    };
    let mut bottom = portal;
    while portal_axis(get(bottom.offset((0, -1, 0)))) == Some(axis) {
        bottom = bottom.offset((0, -1, 0));
    }
    let step = axis.step();
    let mut first = bottom;
    while portal_axis(get(moved(first, step, -1))) == Some(axis) {
        first = moved(first, step, -1);
    }
    let mut width = 1;
    while width < MAX_WIDTH && portal_axis(get(moved(first, step, width))) == Some(axis) {
        width += 1;
    }
    let along = f64::from(width) / 2.0;
    let (x, z) = match axis {
        Axis::X => (f64::from(first.x) + along, f64::from(first.z) + 0.5),
        Axis::Z => (f64::from(first.x) + 0.5, f64::from(first.z) + along),
    };
    (x, f64::from(first.y), z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Un marco de obsidiana de `width`×`height` de interior en el plano X, con la
    /// esquina inferior izquierda del interior en `corner`.
    fn frame(corner: BlockCoord, width: i32, height: i32) -> HashMap<BlockCoord, i32> {
        let mut blocks = HashMap::new();
        for along in -1..=width {
            for up in -1..=height {
                if along == -1 || along == width || up == -1 || up == height {
                    blocks.insert(corner.offset((along, up, 0)), OBSIDIAN);
                }
            }
        }
        blocks
    }

    fn getter(blocks: &HashMap<BlockCoord, i32>) -> impl Fn(BlockCoord) -> i32 + '_ {
        |position| blocks.get(&position).copied().unwrap_or(BLOCK_STATE_AIR)
    }

    #[test]
    fn un_marco_de_cuatro_por_cinco_se_enciende() {
        let blocks = frame(BlockCoord::new(10, 64, 5), 2, 3);
        let get = getter(&blocks);
        let shape =
            find_empty_shape(&get, BlockCoord::new(10, 64, 5), Axis::X, -64).expect("marco");
        assert_eq!(shape.axis, Axis::X);
        assert_eq!((shape.width, shape.height), (2, 3));
        assert_eq!(shape.portal_blocks().len(), 6);
        // `rightDir` es el oeste: la esquina es la casilla de más al este.
        assert_eq!(shape.bottom_left, BlockCoord::new(11, 64, 5));
        // Desde cualquier casilla del interior se encuentra el mismo marco.
        let other =
            find_empty_shape(&get, BlockCoord::new(11, 66, 5), Axis::Z, -64).expect("marco");
        assert_eq!(other.bottom_left, shape.bottom_left);
    }

    #[test]
    fn un_marco_incompleto_o_pequeño_no_vale() {
        let mut blocks = frame(BlockCoord::new(0, 64, 0), 2, 3);
        blocks.remove(&BlockCoord::new(0, 67, 0));
        let get = getter(&blocks);
        assert!(find_empty_shape(&get, BlockCoord::new(0, 64, 0), Axis::X, -64).is_none());
        let small = frame(BlockCoord::new(0, 64, 0), 1, 3);
        let get = getter(&small);
        assert!(find_empty_shape(&get, BlockCoord::new(0, 64, 0), Axis::X, -64).is_none());
        // Las esquinas del marco no hacen falta.
        let mut corners = frame(BlockCoord::new(0, 64, 0), 3, 4);
        for corner in [(-1, 63), (3, 63), (-1, 68), (3, 68)] {
            corners.remove(&BlockCoord::new(corner.0, corner.1, 0));
        }
        let get = getter(&corners);
        let shape = find_empty_shape(&get, BlockCoord::new(1, 65, 0), Axis::X, -64).expect("marco");
        assert_eq!((shape.width, shape.height), (3, 4));
    }

    #[test]
    fn romper_el_marco_apaga_el_portal() {
        let mut blocks = frame(BlockCoord::new(0, 64, 0), 2, 3);
        let shape = find_empty_shape(&getter(&blocks), BlockCoord::new(0, 64, 0), Axis::X, -64)
            .expect("marco");
        for (cell, state) in shape.portal_blocks() {
            blocks.insert(cell, state);
        }
        assert!(portal_survives(
            &getter(&blocks),
            BlockCoord::new(0, 65, 0),
            -64
        ));
        blocks.remove(&BlockCoord::new(2, 65, 0));
        assert!(!portal_survives(
            &getter(&blocks),
            BlockCoord::new(0, 65, 0),
            -64
        ));
    }

    #[test]
    fn la_espiral_empieza_junto_al_centro_y_cubre_el_cuadrado() {
        let cells = spiral_around(BlockCoord::new(0, 0, 0), 2);
        assert_eq!(cells[0], BlockCoord::new(0, 0, 0));
        assert_eq!(cells.len(), 25);
        let unique: std::collections::HashSet<_> = cells.iter().collect();
        assert_eq!(unique.len(), 25);
    }

    #[test]
    fn crea_el_portal_sobre_suelo_o_flotando() {
        // Suelo de piedra en y = 63.
        let get = |p: BlockCoord| if p.y <= 63 { 1 } else { BLOCK_STATE_AIR };
        let world = PortalWorld {
            get: &get,
            motion_blocking: &|_, _| 64,
            min_y: -64,
            max_placeable_y: 319,
        };
        let (corner, changes) =
            create_portal(&world, BlockCoord::new(0, 64, 0), Axis::X).expect("portal");
        assert_eq!(corner.y, 64, "sobre el suelo");
        assert_eq!(
            changes
                .iter()
                .filter(|(_, s)| *s == NETHER_PORTAL_X)
                .count(),
            6
        );
        assert_eq!(changes.iter().filter(|(_, s)| *s == OBSIDIAN).count(), 14);
        // Todo aire: se crea flotando con plataforma.
        let air = |_: BlockCoord| BLOCK_STATE_AIR;
        let world = PortalWorld {
            get: &air,
            motion_blocking: &|_, _| 0,
            min_y: 0,
            max_placeable_y: 127,
        };
        let (corner, changes) =
            create_portal(&world, BlockCoord::new(5, 30, 5), Axis::Z).expect("portal");
        assert_eq!(corner.y, 70);
        assert!(changes
            .iter()
            .any(|&(cell, state)| cell == corner.offset((0, -1, 0)) && state == OBSIDIAN));
    }

    #[test]
    fn el_portal_más_cercano_gana_y_a_igualdad_el_más_bajo() {
        let portals = [
            BlockCoord::new(100, 70, 0),
            BlockCoord::new(10, 80, 0),
            BlockCoord::new(10, 60, 0),
            BlockCoord::new(500, 70, 0),
        ];
        let found = closest_portal(portals.iter().copied(), BlockCoord::new(0, 70, 0), 128);
        assert_eq!(found, Some(BlockCoord::new(10, 60, 0)));
        assert_eq!(
            closest_portal(portals.iter().copied(), BlockCoord::new(1000, 70, 0), 16),
            None
        );
    }

    #[test]
    fn se_llega_al_centro_del_portal() {
        let mut blocks = frame(BlockCoord::new(0, 64, 0), 2, 3);
        let shape = find_empty_shape(&getter(&blocks), BlockCoord::new(0, 64, 0), Axis::X, -64)
            .expect("marco");
        for (cell, state) in shape.portal_blocks() {
            blocks.insert(cell, state);
        }
        let (x, y, z) = arrival_point(&getter(&blocks), BlockCoord::new(1, 66, 0));
        assert_eq!((x, y, z), (1.0, 64.0, 0.5));
    }
}
