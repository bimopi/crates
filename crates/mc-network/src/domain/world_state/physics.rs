pub fn is_in_world(y: i32) -> bool {
    y >= MIN_Y && y < MIN_Y + WORLD_HEIGHT as i32
}

struct SteppedItem {
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    on_ground: bool,
}

fn step_item(drop: GroundDrop, solid: impl Fn(BlockCoord) -> bool) -> SteppedItem {
    let mut vy = drop.vy - GRAVITY;
    let mut nx = drop.x + drop.vx;
    let mut ny = drop.y + vy;
    let mut nz = drop.z + drop.vz;
    let mut vx = drop.vx;
    let mut vz = drop.vz;
    let mut on_ground = false;
    if item_hits(nx, drop.y, drop.z, &solid) {
        nx = drop.x;
        vx = 0.0;
    }
    if item_hits(nx, drop.y, nz, &solid) {
        nz = drop.z;
        vz = 0.0;
    }
    if vy < 0.0 {
        if let Some(top) = floor_crossed(nx, nz, drop.y, ny, &solid) {
            ny = top;
            vy = 0.0;
            on_ground = true;
        }
    } else if item_hits(nx, ny, nz, &solid) {
        ny = drop.y;
        vy = 0.0;
    }
    vx *= AIR_DRAG;
    vy *= AIR_DRAG;
    vz *= AIR_DRAG;
    if on_ground || supported(nx, ny, nz, &solid) {
        on_ground = true;
        vx *= GROUND_FRICTION;
        vz *= GROUND_FRICTION;
        if vy < 0.0 {
            vy = 0.0;
        }
    }
    if vx.abs() < 1e-4 {
        vx = 0.0;
    }
    if vy.abs() < 1e-4 {
        vy = 0.0;
    }
    if vz.abs() < 1e-4 {
        vz = 0.0;
    }
    SteppedItem {
        x: nx,
        y: ny,
        z: nz,
        vx,
        vy,
        vz,
        on_ground,
    }
}

fn item_hits(x: f64, y: f64, z: f64, solid: &impl Fn(BlockCoord) -> bool) -> bool {
    box_hits(
        x - ITEM_HALF_WIDTH + BOX_INSET,
        y + BOX_INSET,
        z - ITEM_HALF_WIDTH + BOX_INSET,
        x + ITEM_HALF_WIDTH - BOX_INSET,
        y + ITEM_HEIGHT - BOX_INSET,
        z + ITEM_HALF_WIDTH - BOX_INSET,
        solid,
    )
}

fn supported(x: f64, y: f64, z: f64, solid: &impl Fn(BlockCoord) -> bool) -> bool {
    box_hits(
        x - ITEM_HALF_WIDTH + BOX_INSET,
        y - 0.05,
        z - ITEM_HALF_WIDTH + BOX_INSET,
        x + ITEM_HALF_WIDTH - BOX_INSET,
        y,
        z + ITEM_HALF_WIDTH - BOX_INSET,
        solid,
    )
}

fn floor_crossed(
    x: f64,
    z: f64,
    y: f64,
    next_y: f64,
    solid: &impl Fn(BlockCoord) -> bool,
) -> Option<f64> {
    if next_y >= y {
        return None;
    }
    let start = (y + BOX_INSET).floor() as i32;
    let end = (next_y + BOX_INSET).floor() as i32;
    let mut layer = start;
    let limit = end.max(MIN_Y - 1);
    while layer >= limit {
        if footprint_hits(x, z, layer, solid) {
            let top = f64::from(layer + 1);
            if next_y < top && top <= y + BOX_INSET {
                return Some(top);
            }
        }
        if layer == i32::MIN {
            break;
        }
        layer -= 1;
    }
    None
}

fn footprint_hits(x: f64, z: f64, layer: i32, solid: &impl Fn(BlockCoord) -> bool) -> bool {
    let min_x = x - ITEM_HALF_WIDTH + BOX_INSET;
    let max_x = x + ITEM_HALF_WIDTH - BOX_INSET;
    let min_z = z - ITEM_HALF_WIDTH + BOX_INSET;
    let max_z = z + ITEM_HALF_WIDTH - BOX_INSET;
    let x0 = min_x.floor() as i32;
    let x1 = (max_x - 1e-9).floor() as i32;
    let z0 = min_z.floor() as i32;
    let z1 = (max_z - 1e-9).floor() as i32;
    for block_x in x0..=x1 {
        for block_z in z0..=z1 {
            if solid(BlockCoord::new(block_x, layer, block_z)) {
                return true;
            }
        }
    }
    false
}

fn box_hits(
    min_x: f64,
    min_y: f64,
    min_z: f64,
    max_x: f64,
    max_y: f64,
    max_z: f64,
    solid: &impl Fn(BlockCoord) -> bool,
) -> bool {
    if max_x <= min_x || max_y <= min_y || max_z <= min_z {
        return false;
    }
    let x0 = min_x.floor() as i32;
    let y0 = min_y.floor() as i32;
    let z0 = min_z.floor() as i32;
    let x1 = (max_x - 1e-9).floor() as i32;
    let y1 = (max_y - 1e-9).floor() as i32;
    let z1 = (max_z - 1e-9).floor() as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if solid(BlockCoord::new(x, y, z)) {
                    return true;
                }
            }
        }
    }
    false
}

fn linear_delta(from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<(i16, i16, i16)> {
    let dx = encode_block(to.0) - encode_block(from.0);
    let dy = encode_block(to.1) - encode_block(from.1);
    let dz = encode_block(to.2) - encode_block(from.2);
    Some((
        i16::try_from(dx).ok()?,
        i16::try_from(dy).ok()?,
        i16::try_from(dz).ok()?,
    ))
}

fn encode_block(coord: f64) -> i64 {
    (coord * 4096.0 + 0.5).floor() as i64
}
