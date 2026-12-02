//! El portal del Nether: la forma del marco (`PortalShape`), la búsqueda de un portal
//! de llegada y la creación de uno nuevo (`PortalForcer`).
//!
//! Todo es puro: lee bloques con un cierre y devuelve los cambios que hay que hacer,
//! así la sesión los aplica con su difusión de siempre.

use super::super::flat_world::BLOCK_STATE_AIR;
use super::super::{fluid, heightmap, BlockCoord};

pub const OBSIDIAN: i32 = 4_925;
/// `nether_portal[axis=x]`; el siguiente es `axis=z`.
pub const NETHER_PORTAL_X: i32 = 8_687;
pub const NETHER_PORTAL_Z: i32 = 8_688;
/// Todos los estados de `fire` y el único de `soul_fire` (tag `minecraft:fire`).
const FIRE_FIRST: i32 = 4_931;
const FIRE_LAST: i32 = 5_442;
const SOUL_FIRE: i32 = 5_443;

const MIN_WIDTH: i32 = 2;
const MAX_WIDTH: i32 = 21;
const MIN_HEIGHT: i32 = 3;
const MAX_HEIGHT: i32 = 21;
/// Radio de búsqueda de un portal de llegada (`PortalForcer`).
pub const NETHER_SEARCH_RADIUS: i32 = 16;
pub const OVERWORLD_SEARCH_RADIUS: i32 = 128;
/// Tics dentro del portal antes de cruzar (`NetherPortalBlock.getPortalTransitionTime`).
pub const SURVIVAL_TRANSITION_TICKS: u32 = 80;
pub const CREATIVE_TRANSITION_TICKS: u32 = 1;
/// Tics de enfriamiento tras cruzar (`Entity.getDimensionChangingDelay` del jugador).
pub const PORTAL_COOLDOWN_TICKS: u32 = 20;

/// Eje horizontal de un portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Z,
}

impl Axis {
    pub fn other(self) -> Self {
        match self {
            Axis::X => Axis::Z,
            Axis::Z => Axis::X,
        }
    }

    /// Paso unitario a lo largo del eje (la dirección positiva).
    fn step(self) -> (i32, i32) {
        match self {
            Axis::X => (1, 0),
            Axis::Z => (0, 1),
        }
    }

    /// `PortalShape.rightDir`: oeste para X, sur para Z.
    fn right(self) -> (i32, i32) {
        match self {
            Axis::X => (-1, 0),
            Axis::Z => (0, 1),
        }
    }

    /// `Direction.getClockWise` de la dirección positiva: este → sur, sur → oeste.
    fn clockwise(self) -> (i32, i32) {
        match self {
            Axis::X => (0, 1),
            Axis::Z => (-1, 0),
        }
    }
}

/// El estado del bloque de portal de un eje.
pub fn portal_state(axis: Axis) -> i32 {
    match axis {
        Axis::X => NETHER_PORTAL_X,
        Axis::Z => NETHER_PORTAL_Z,
    }
}

/// El eje de un bloque de portal, o `None` si no lo es.
pub fn portal_axis(state: i32) -> Option<Axis> {
    match state {
        NETHER_PORTAL_X => Some(Axis::X),
        NETHER_PORTAL_Z => Some(Axis::Z),
        _ => None,
    }
}

pub fn is_portal(state: i32) -> bool {
    portal_axis(state).is_some()
}

fn is_fire(state: i32) -> bool {
    (FIRE_FIRST..=FIRE_LAST).contains(&state) || state == SOUL_FIRE
}

/// `PortalShape.isEmpty`: aire, fuego o portal.
fn is_empty(state: i32) -> bool {
    heightmap::is_air(state) || is_fire(state) || is_portal(state)
}

/// Tag `nether_portal_frame`: la obsidiana.
fn is_frame(state: i32) -> bool {
    state == OBSIDIAN
}

fn moved(position: BlockCoord, (dx, dz): (i32, i32), distance: i32) -> BlockCoord {
    position.offset((dx * distance, 0, dz * distance))
}

/// Un marco medido: el interior va de `bottom_left` hacia `right` y hacia arriba.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortalShape {
    pub axis: Axis,
    pub bottom_left: BlockCoord,
    pub width: i32,
    pub height: i32,
    /// Casillas del interior que ya son portal.
    pub portal_blocks: i32,
}

impl PortalShape {
    pub fn is_valid(&self) -> bool {
        (MIN_WIDTH..=MAX_WIDTH).contains(&self.width)
            && (MIN_HEIGHT..=MAX_HEIGHT).contains(&self.height)
    }

    /// `PortalShape.isComplete`: todo el interior es portal.
    pub fn is_complete(&self) -> bool {
        self.is_valid() && self.portal_blocks == self.width * self.height
    }

    /// Las casillas del interior, de abajo arriba.
    pub fn cells(&self) -> Vec<BlockCoord> {
        let right = self.axis.right();
        let mut cells = Vec::with_capacity((self.width * self.height) as usize);
        for up in 0..self.height {
            for along in 0..self.width {
                cells.push(moved(self.bottom_left.offset((0, up, 0)), right, along));
            }
        }
        cells
    }

    /// `createPortalBlocks`: los cambios que encienden el portal.
    pub fn portal_blocks(&self) -> Vec<(BlockCoord, i32)> {
        let state = portal_state(self.axis);
        self.cells().into_iter().map(|cell| (cell, state)).collect()
    }
}

/// `PortalShape.findAnyShape`.
pub fn find_any_shape(
    get: &impl Fn(BlockCoord) -> i32,
    position: BlockCoord,
    axis: Axis,
    min_y: i32,
) -> PortalShape {
    let right = axis.right();
    let empty = |bottom_left| PortalShape {
        axis,
        bottom_left,
        width: 0,
        height: 0,
        portal_blocks: 0,
    };
    let Some(bottom_left) = bottom_left(get, right, position, min_y) else {
        return empty(position);
    };
    let width = distance_until_edge(get, bottom_left, right);
    if !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
        return empty(bottom_left);
    }
    let (height, portal_blocks) = height_of(get, bottom_left, right, width);
    PortalShape {
        axis,
        bottom_left,
        width,
        height,
        portal_blocks,
    }
}

/// `PortalShape.findEmptyPortalShape`: un marco válido y vacío, primero en el eje
/// preferido y luego en el otro.
pub fn find_empty_shape(
    get: &impl Fn(BlockCoord) -> i32,
    position: BlockCoord,
    preferred: Axis,
    min_y: i32,
) -> Option<PortalShape> {
    [preferred, preferred.other()]
        .into_iter()
        .map(|axis| find_any_shape(get, position, axis, min_y))
        .find(|shape| shape.is_valid() && shape.portal_blocks == 0)
}

fn bottom_left(
    get: &impl Fn(BlockCoord) -> i32,
    right: (i32, i32),
    mut position: BlockCoord,
    min_y: i32,
) -> Option<BlockCoord> {
    let lowest = min_y.max(position.y - 21);
    while position.y > lowest && is_empty(get(position.offset((0, -1, 0)))) {
        position = position.offset((0, -1, 0));
    }
    let left = (-right.0, -right.1);
    let edge = distance_until_edge(get, position, left) - 1;
    (edge >= 0).then(|| moved(position, left, edge))
}

/// `getDistanceUntilEdgeAboveFrame`.
fn distance_until_edge(
    get: &impl Fn(BlockCoord) -> i32,
    position: BlockCoord,
    direction: (i32, i32),
) -> i32 {
    for width in 0..=MAX_WIDTH {
        let cell = moved(position, direction, width);
        let state = get(cell);
        if !is_empty(state) {
            return if is_frame(state) { width } else { 0 };
        }
        if !is_frame(get(cell.offset((0, -1, 0)))) {
            break;
        }
    }
    0
}

/// `calculateHeight`: la altura del interior y cuántas casillas son ya portal.
fn height_of(
    get: &impl Fn(BlockCoord) -> i32,
    bottom_left: BlockCoord,
    right: (i32, i32),
    width: i32,
) -> (i32, i32) {
    let mut portal_blocks = 0;
    let mut height = MAX_HEIGHT;
    'rows: for up in 0..MAX_HEIGHT {
        let row = bottom_left.offset((0, up, 0));
        if !is_frame(get(moved(row, right, -1))) || !is_frame(get(moved(row, right, width))) {
            height = up;
            break;
        }
        for along in 0..width {
            let state = get(moved(row, right, along));
            if !is_empty(state) {
                height = up;
                break 'rows;
            }
            if is_portal(state) {
                portal_blocks += 1;
            }
        }
    }
    let top = bottom_left.offset((0, height, 0));
    let has_top = (0..width).all(|along| is_frame(get(moved(top, right, along))));
    if (MIN_HEIGHT..=MAX_HEIGHT).contains(&height) && has_top {
        (height, portal_blocks)
    } else {
        (0, portal_blocks)
    }
}

/// ¿Sigue en pie el portal de esta casilla? `NetherPortalBlock.updateShape`: si su
/// marco deja de estar completo, el portal se apaga.
pub fn portal_survives(get: &impl Fn(BlockCoord) -> i32, position: BlockCoord, min_y: i32) -> bool {
    let Some(axis) = portal_axis(get(position)) else {
        return true;
    };
    find_any_shape(get, position, axis, min_y).is_complete()
}

/// `BlockPos.spiralAround(center, radius, EAST, SOUTH)`: columnas en espiral.
pub fn spiral_around(center: BlockCoord, radius: i32) -> Vec<BlockCoord> {
    let directions = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let legs = 4 * radius;
    let mut out = Vec::new();
    let mut last = center.offset((0, 0, 1));
    let mut leg: i32 = -1;
    let mut leg_size = 0;
    let mut leg_index = 0;
    loop {
        let (dx, dz) = directions[((leg + 4) % 4) as usize];
        last = last.offset((dx, 0, dz));
        if leg_index >= leg_size {
            if leg >= legs {
                return out;
            }
            leg += 1;
            leg_index = 0;
            leg_size = leg / 2 + 1;
        }
        leg_index += 1;
        out.push(last);
    }
}

/// `canPortalReplaceBlock`: reemplazable y sin fluido. Se toma como reemplazable lo
/// que no bloquea el movimiento (aire, hierba, flores, nieve fina...).
fn can_replace(state: i32) -> bool {
    !fluid::is_fluid(state)
        && !heightmap::blocks_motion(state)
        && !heightmap::is_motion_blocking(state)
}

/// `isSolid`: bloquea el movimiento.
fn is_solid(state: i32) -> bool {
    heightmap::blocks_motion(state)
}

/// Lo que necesita `PortalForcer.createPortal` del mundo de destino.
pub struct PortalWorld<'a> {
    pub get: &'a dyn Fn(BlockCoord) -> i32,
    /// Altura `MOTION_BLOCKING` de una columna (la `y` del primer hueco).
    pub motion_blocking: &'a dyn Fn(i32, i32) -> i32,
    pub min_y: i32,
    /// `min(maxY, minY + logicalHeight - 1)`.
    pub max_placeable_y: i32,
}

impl PortalWorld<'_> {
    fn can_host_frame(
        &self,
        origin: BlockCoord,
        direction: (i32, i32),
        clockwise: (i32, i32),
        offset: i32,
    ) -> bool {
        for width in -1..3 {
            for height in -1..4 {
                let cell = origin.offset((
                    direction.0 * width + clockwise.0 * offset,
                    height,
                    direction.1 * width + clockwise.1 * offset,
                ));
                let state = (self.get)(cell);
                if height < 0 && !is_solid(state) {
                    return false;
                }
                if height >= 0 && !can_replace(state) {
                    return false;
                }
            }
        }
        true
    }
}
include!("nether_portal/create_portal_to_se_llega_al_centro.rs");
