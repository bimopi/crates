
fn features(biome: Biome) -> [Option<Feature>; 2] {
    let one = |spacing, salt, shape| {
        [
            Some(Feature {
                spacing,
                salt,
                shape,
            }),
            None,
        ]
    };
    match biome {
        Biome::Plains | Biome::SunflowerPlains | Biome::Meadow => one(
            24,
            1,
            Shape::Blob {
                log: OAK_LOG,
                leaves: OAK_LEAVES,
                min: 4,
                extra: 2,
            },
        ),
        Biome::Forest | Biome::WindsweptForest => one(
            8,
            2,
            Shape::Blob {
                log: OAK_LOG,
                leaves: OAK_LEAVES,
                min: 4,
                extra: 2,
            },
        ),
        Biome::FlowerForest => one(
            14,
            3,
            Shape::Blob {
                log: OAK_LOG,
                leaves: OAK_LEAVES,
                min: 4,
                extra: 2,
            },
        ),
        Biome::BirchForest => one(
            8,
            4,
            Shape::Blob {
                log: BIRCH_LOG,
                leaves: BIRCH_LEAVES,
                min: 5,
                extra: 2,
            },
        ),
        Biome::OldGrowthBirchForest => one(
            7,
            5,
            Shape::Blob {
                log: BIRCH_LOG,
                leaves: BIRCH_LEAVES,
                min: 7,
                extra: 3,
            },
        ),
        Biome::DarkForest => one(7, 6, Shape::DarkOak),
        Biome::PaleGarden => one(11, 7, Shape::Pale),
        Biome::CherryGrove => one(
            9,
            8,
            Shape::Blob {
                log: CHERRY_LOG,
                leaves: CHERRY_LEAVES,
                min: 5,
                extra: 2,
            },
        ),
        Biome::Savanna | Biome::SavannaPlateau | Biome::WindsweptSavanna => {
            one(15, 9, Shape::Acacia)
        }
        Biome::Jungle => one(10, 10, Shape::Jungle),
        Biome::SparseJungle => one(16, 11, Shape::Jungle),
        Biome::BambooJungle => [
            Some(Feature {
                spacing: 5,
                salt: 12,
                shape: Shape::Bamboo,
            }),
            Some(Feature {
                spacing: 18,
                salt: 13,
                shape: Shape::Jungle,
            }),
        ],
        Biome::Taiga | Biome::SnowyTaiga | Biome::Grove | Biome::SnowySlopes => one(
            9,
            14,
            Shape::Cone {
                log: SPRUCE_LOG,
                leaves: SPRUCE_LEAVES,
                min: 6,
                extra: 3,
            },
        ),
        Biome::OldGrowthSpruceTaiga | Biome::OldGrowthPineTaiga => one(
            8,
            15,
            Shape::Cone {
                log: SPRUCE_LOG,
                leaves: SPRUCE_LEAVES,
                min: 10,
                extra: 6,
            },
        ),
        Biome::Swamp => one(
            13,
            16,
            Shape::Blob {
                log: OAK_LOG,
                leaves: OAK_LEAVES,
                min: 5,
                extra: 2,
            },
        ),
        Biome::MangroveSwamp => one(8, 17, Shape::Mangrove),
        Biome::WoodedBadlands => one(
            12,
            18,
            Shape::Blob {
                log: OAK_LOG,
                leaves: OAK_LEAVES,
                min: 4,
                extra: 2,
            },
        ),
        Biome::Desert => one(9, 19, Shape::Cactus),
        Biome::IceSpikes => one(8, 20, Shape::IceSpike),
        Biome::MushroomFields => [
            Some(Feature {
                spacing: 9,
                salt: 21,
                shape: Shape::Mushroom {
                    cap: RED_MUSHROOM_BLOCK,
                },
            }),
            Some(Feature {
                spacing: 11,
                salt: 22,
                shape: Shape::Mushroom {
                    cap: BROWN_MUSHROOM_BLOCK,
                },
            }),
        ],
        _ => [None, None],
    }
}

fn blob(canvas: &mut Canvas, x: i32, z: i32, top: i32, radius: i32, leaves: i32) {
    for dy in -2..=1 {
        let reach = if dy >= 1 { 1 } else { radius };
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                if dx == 0 && dz == 0 && dy <= 0 {
                    continue;
                }
                if dx.abs() + dz.abs() > reach + 1 {
                    continue;
                }
                put(canvas, x + dx, top + dy, z + dz, leaves, false);
            }
        }
    }
}

fn cone(canvas: &mut Canvas, x: i32, z: i32, floor: i32, height: i32, leaves: i32) {
    let mut radius: i32 = 0;
    for dy in (1..=height).rev() {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx == 0 && dz == 0 {
                    continue;
                }
                if dx.abs() + dz.abs() > radius + 1 {
                    continue;
                }
                put(canvas, x + dx, floor + dy, z + dz, leaves, false);
            }
        }
        if dy % 2 == 0 {
            radius = (radius + 1).min(3);
        }
    }
    put(canvas, x, floor + height + 1, z, leaves, false);
}

fn canopy(canvas: &mut Canvas, x: i32, z: i32, top: i32, radius: i32, depth: i32, leaves: i32) {
    for dy in 0..depth {
        let reach = if dy == 0 { radius - 1 } else { radius };
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                if dx == 0 && dz == 0 && dy > 0 {
                    continue;
                }
                if dx * dx + dz * dz > reach * reach + 1 {
                    continue;
                }
                put(canvas, x + dx, top - dy, z + dz, leaves, false);
            }
        }
    }
}

fn acacia(canvas: &mut Canvas, x: i32, z: i32, floor: i32, roll: u64) {
    let dx: i32 = if roll & 1 == 0 { 2 } else { -2 };
    let dz: i32 = if roll & 2 == 0 { 1 } else { -1 };
    trunk(canvas, x, z, floor, 4, ACACIA_LOG);
    put(canvas, x + dx.signum(), floor + 4, z, ACACIA_LOG, true);
    put(canvas, x + dx, floor + 5, z + dz.signum(), ACACIA_LOG, true);
    canopy(canvas, x + dx, z + dz, floor + 6, 3, 2, ACACIA_LEAVES);
}

fn dark_oak(canvas: &mut Canvas, x: i32, z: i32, floor: i32) {
    for dx in 0..2 {
        for dz in 0..2 {
            trunk(canvas, x + dx, z + dz, floor, 6, DARK_OAK_LOG);
        }
    }
    canopy(canvas, x, z, floor + 7, 3, 4, DARK_OAK_LEAVES);
    canopy(canvas, x + 1, z + 1, floor + 7, 3, 3, DARK_OAK_LEAVES);
}

fn mangrove(canvas: &mut Canvas, x: i32, z: i32, floor: i32, roll: u64) {
    let height = 4 + (roll % 3) as i32;
    trunk(canvas, x, z, floor, height, MANGROVE_LOG);
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        put(canvas, x + dx, floor + 1, z + dz, MANGROVE_LOG, true);
    }
    blob(canvas, x, z, floor + height, 2, MANGROVE_LEAVES);
}

fn mushroom(canvas: &mut Canvas, x: i32, z: i32, floor: i32, cap: i32, roll: u64) {
    let height = 4 + (roll % 3) as i32;
    trunk(canvas, x, z, floor, height, MUSHROOM_STEM);
    for dx in -2i32..=2 {
        for dz in -2i32..=2 {
            if dx.abs() == 2 && dz.abs() == 2 {
                continue;
            }
            put(canvas, x + dx, floor + height, z + dz, cap, true);
            if dx.abs() <= 1 && dz.abs() <= 1 {
                put(canvas, x + dx, floor + height + 1, z + dz, cap, true);
            }
        }
    }
}

fn cactus(canvas: &mut Canvas, x: i32, z: i32, column: Column, roll: u64) {
    if column.biome != Biome::Desert {
        return;
    }
    let height = 1 + (roll % 3) as i32;
    trunk(canvas, x, z, column.height, height, CACTUS);
    if roll.is_multiple_of(2) {
        put(
            canvas,
            x,
            column.height + height + 1,
            z,
            CACTUS_FLOWER,
            false,
        );
    }
}

fn ice_spike(canvas: &mut Canvas, x: i32, z: i32, floor: i32, roll: u64) {
    let height = 8 + (roll % 10) as i32;
    for dy in 1..=height {
        let state = if dy > height - 3 {
            PACKED_ICE
        } else {
            BLUE_ICE
        };
        put(canvas, x, floor + dy, z, state, true);
        if dy < height / 2 {
            put(canvas, x + 1, floor + dy, z, PACKED_ICE, true);
            put(canvas, x, floor + dy, z + 1, PACKED_ICE, true);
        }
    }
}

/// `solid` sustituye agua (raíces, tronco). Las hojas solo ocupan aire y no tapan un tronco.
fn put(canvas: &mut Canvas, x: i32, y: i32, z: i32, state: i32, solid: bool) {
    if !(MIN_Y..MIN_Y + WORLD_HEIGHT as i32).contains(&y) {
        return;
    }
    let lx = x - canvas.chunk_x * 16;
    let lz = z - canvas.chunk_z * 16;
    if !(0..16).contains(&lx) || !(0..16).contains(&lz) {
        return;
    }
    let local = (lz * 16 + lx) as u8;
    let key = (local, y);
    if canvas.blocks.contains_key(&key) && !solid {
        return;
    }
    let ground = block_in_column((canvas.columns)(x, z), y);
    let free = ground == BLOCK_STATE_AIR || (solid && fluid::is_water(ground));
    if !free {
        return;
    }
    if !solid && canvas.blocks.contains_key(&key) {
        return;
    }
    canvas.blocks.insert(key, state);
    let cell = local as usize;
    if y > canvas.sky[cell] {
        canvas.sky[cell] = y;
    }
}

fn grow_cover(canvas: &mut Canvas, columns: &[Column; 256]) {
    for (index, &column) in columns.iter().enumerate() {
        let x = canvas.chunk_x * 16 + (index % 16) as i32;
        let z = canvas.chunk_z * 16 + (index / 16) as i32;
        let y = column.height + 1;
        if canvas.blocks.contains_key(&(index as u8, y)) {
            continue;
        }
        if block_in_column(column, y) != BLOCK_STATE_AIR {
            continue;
        }
        if column.biome.snowy() {
            plant(canvas, index, y, SNOW_LAYER);
            continue;
        }
        let roll = terrain::mix(x, z, 80);
        if let Some(state) = cover_plant(column.biome, roll) {
            if is_double(state) {
                if block_in_column(column, y + 1) == BLOCK_STATE_AIR
                    && !canvas.blocks.contains_key(&(index as u8, y + 1))
                {
                    plant(canvas, index, y, state);
                    plant(canvas, index, y + 1, state - 1);
                }
            } else {
                plant(canvas, index, y, state);
            }
        }
        if roll.is_multiple_of(11) && cane_spot(canvas, x, z, column) {
            let height = 2 + (roll % 2) as i32;
            for dy in 0..height {
                let cell_y = y + dy;
                // Una hoja o un tronco ya puestos no se sustituyen. El pasto sí:
                // la caña crece en la misma celda.
                if canvas
                    .blocks
                    .get(&(index as u8, cell_y))
                    .is_some_and(|state| !is_plant(*state))
                {
                    break;
                }
                if block_in_column(column, cell_y) == BLOCK_STATE_AIR {
                    plant(canvas, index, cell_y, SUGAR_CANE);
                }
            }
        }
    }
}

fn plant(canvas: &mut Canvas, index: usize, y: i32, state: i32) {
    canvas.blocks.insert((index as u8, y), state);
    if y > canvas.sky[index] {
        canvas.sky[index] = y;
    }
}
