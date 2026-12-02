//! Árboles que crecen de un retoño. Es una versión simple de `TreeGrower`: tronco
//! recto con copa redonda (roble, abedul, jungla, acacia, cerezo) o cónica (abeto),
//! y solo si cabe. Las variantes grandes de vanilla (roble grande, 2×2 de roble
//! oscuro, abeto gigante y jungla grande, ramas de la acacia) no están: el roble
//! oscuro y el roble pálido, que necesitan cuatro retoños, no crecen.

use std::collections::HashMap;

use super::block_state::{self, tag};
use super::flat_world::BLOCK_STATE_AIR;
use super::level::BlockLevel;
use super::BlockCoord;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Crown {
    Round,
    Cone,
}

struct Species {
    log: &'static str,
    leaves: &'static str,
    base: i32,
    extra: i32,
    crown: Crown,
}

fn species(sapling: &str) -> Option<Species> {
    let (log, leaves, base, extra, crown) = match sapling {
        "oak_sapling" => ("oak_log", "oak_leaves", 4, 2, Crown::Round),
        "birch_sapling" => ("birch_log", "birch_leaves", 5, 2, Crown::Round),
        "jungle_sapling" => ("jungle_log", "jungle_leaves", 4, 8, Crown::Round),
        "acacia_sapling" => ("acacia_log", "acacia_leaves", 5, 2, Crown::Round),
        "cherry_sapling" => ("cherry_log", "cherry_leaves", 5, 2, Crown::Round),
        "spruce_sapling" => ("spruce_log", "spruce_leaves", 6, 3, Crown::Cone),
        _ => return None,
    };
    Some(Species {
        log,
        leaves,
        base,
        extra,
        crown,
    })
}

/// ¿Puede el árbol ocupar esta casilla? Aire, plantas sustituibles u hojas.
fn replaceable(state: i32) -> bool {
    state == BLOCK_STATE_AIR || block_state::in_tag(state, tag::REPLACEABLE_BY_TREES)
}

/// Hace crecer el retoño de `position` si cabe. Devuelve si creció.
pub fn grow<L: BlockLevel + ?Sized>(level: &mut L, position: BlockCoord, sapling: i32) -> bool {
    let Some(species) = species(block_state::name(sapling)) else {
        return false;
    };
    let height = species.base + level.random().next_int(species.extra + 1);
    let top = position.y + height;
    if !level.in_world(position.offset((0, height + 1, 0))) {
        return false;
    }
    if !block_state::in_tag(level.state(position.offset((0, -1, 0))), tag::DIRT)
        && !block_state::is(level.state(position.offset((0, -1, 0))), "farmland")
    {
        return false;
    }
    for y in 1..height {
        if !replaceable(level.state(position.offset((0, y, 0)))) {
            return false;
        }
    }

    // Copa: casillas y su distancia (Manhattan) al tronco, para que las hojas no se pudran.
    let mut crown: HashMap<BlockCoord, i32> = HashMap::new();
    match species.crown {
        Crown::Round => {
            // Como el roble clásico: dos capas de radio 2 y dos de radio 1, sin
            // algunas esquinas.
            for y in top - 3..=top {
                let layer = y - top;
                let radius = 1 - layer.div_euclid(2);
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        let corner = dx.abs() == radius && dz.abs() == radius;
                        if corner && (layer == 0 || level.random().next_int(2) == 0) {
                            continue;
                        }
                        crown.insert(BlockCoord::new(position.x + dx, y, position.z + dz), 0);
                    }
                }
            }
        }
        Crown::Cone => {
            let mut radius: i32 = 0;
            for y in (position.y + 2..=top).rev() {
                for dx in -radius..=radius {
                    for dz in -radius..=radius {
                        if radius > 0 && dx.abs() == radius && dz.abs() == radius {
                            continue;
                        }
                        crown.insert(BlockCoord::new(position.x + dx, y, position.z + dz), 0);
                    }
                }
                radius = if radius >= 2 { 1 } else { radius + 1 };
            }
            crown.insert(BlockCoord::new(position.x, top + 1, position.z), 0);
        }
    }

    // Tronco.
    if block_state::is(level.state(position.offset((0, -1, 0))), "grass_block") {
        level.set(
            position.offset((0, -1, 0)),
            block_state::default_state("dirt"),
        );
    }
    let log = block_state::default_state(species.log);
    for y in 0..height {
        level.set(position.offset((0, y, 0)), log);
    }
    let leaves = block_state::default_state(species.leaves);
    for (&cell, distance) in crown.iter_mut() {
        let horizontal = (cell.x - position.x).abs() + (cell.z - position.z).abs();
        let vertical = if cell.y >= top { cell.y - (top - 1) } else { 0 };
        *distance = (horizontal + vertical).clamp(1, 7);
        if replaceable(level.state(cell)) && !block_state::is(level.state(cell), species.log) {
            let placed = block_state::with_int(
                block_state::with_bool(leaves, "persistent", false),
                "distance",
                *distance,
            );
            level.set(cell, placed);
        }
    }
    true
}
