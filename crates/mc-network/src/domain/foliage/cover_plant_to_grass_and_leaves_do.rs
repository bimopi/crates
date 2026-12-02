
fn cover_plant(biome: Biome, roll: u64) -> Option<i32> {
    let pick = roll % 100;
    match biome {
        Biome::Plains | Biome::WindsweptForest => match pick {
            0..=32 => Some(SHORT_GRASS),
            33..=36 => Some(TALL_GRASS),
            37..=40 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            41 => Some(PUMPKIN),
            _ => None,
        },
        Biome::SunflowerPlains => match pick {
            0..=28 => Some(SHORT_GRASS),
            29..=40 => Some(SUNFLOWER),
            41..=46 => Some(DANDELION),
            _ => None,
        },
        Biome::Forest | Biome::BirchForest | Biome::OldGrowthBirchForest => match pick {
            0..=40 => Some(SHORT_GRASS),
            41..=44 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            45..=48 => Some(LEAF_LITTER),
            49 => Some(AZALEA),
            _ => None,
        },
        Biome::FlowerForest => match pick {
            0..=18 => Some(SHORT_GRASS),
            19..=55 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            56..=60 => Some(LILAC),
            61..=64 => Some(ROSE_BUSH),
            65..=67 => Some(PEONY),
            _ => None,
        },
        Biome::DarkForest => match pick {
            0..=24 => Some(SHORT_GRASS),
            25..=32 => Some(BROWN_MUSHROOM),
            33..=38 => Some(RED_MUSHROOM),
            39..=42 => Some(LEAF_LITTER),
            _ => None,
        },
        Biome::PaleGarden => match pick {
            0..=20 => Some(SHORT_GRASS),
            21..=30 => Some(MOSS_CARPET),
            31..=34 => Some(AZALEA),
            _ => None,
        },
        Biome::CherryGrove | Biome::Meadow => match pick {
            0..=24 => Some(SHORT_GRASS),
            25..=45 => Some(PINK_PETALS),
            46..=55 => Some(FLOWERS[(roll % FLOWERS.len() as u64) as usize]),
            56..=60 => Some(WILDFLOWERS),
            _ => None,
        },
        Biome::Desert => match pick {
            0..=8 => Some(DEAD_BUSH),
            _ => None,
        },
        Biome::Savanna | Biome::SavannaPlateau | Biome::WindsweptSavanna => match pick {
            0..=22 => Some(SHORT_GRASS),
            23..=26 => Some(DEAD_BUSH),
            _ => None,
        },
        Biome::Jungle | Biome::SparseJungle | Biome::BambooJungle => match pick {
            0..=36 => Some(SHORT_GRASS),
            37..=42 => Some(FERN),
            43..=46 => Some(MELON),
            47..=50 => Some(MOSS_CARPET),
            51 => Some(PUMPKIN),
            _ => None,
        },
        Biome::Taiga | Biome::OldGrowthSpruceTaiga | Biome::OldGrowthPineTaiga | Biome::Grove => {
            match pick {
                0..=34 => Some(FERN),
                35..=40 => Some(LARGE_FERN),
                41..=44 => Some(BROWN_MUSHROOM),
                45..=47 => Some(RED_MUSHROOM),
                _ => None,
            }
        }
        Biome::Swamp => match pick {
            0..=20 => Some(SHORT_GRASS),
            21..=30 => Some(BLUE_ORCHID),
            31..=33 => Some(FIREFLY_BUSH),
            34..=36 => Some(BROWN_MUSHROOM),
            _ => None,
        },
        Biome::MangroveSwamp => match pick {
            0..=16 => Some(MOSS_CARPET),
            17..=20 => Some(FLOWERING_AZALEA),
            _ => None,
        },
        Biome::MushroomFields => match pick {
            0..=12 => Some(RED_MUSHROOM),
            13..=24 => Some(BROWN_MUSHROOM),
            _ => None,
        },
        Biome::WoodedBadlands | Biome::Badlands | Biome::ErodedBadlands => match pick {
            0..=6 => Some(DEAD_BUSH),
            _ => None,
        },
        _ => None,
    }
}

fn cane_spot(canvas: &Canvas, x: i32, z: i32, column: Column) -> bool {
    if column.height < SEA_LEVEL - 2 || column.biome.submerged() {
        return false;
    }
    [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .any(|(dx, dz)| {
            let beside = (canvas.columns)(x + dx, z + dz);
            beside.biome.submerged() && beside.height < SEA_LEVEL
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grass_and_leaves_do_not_block_and_a_trunk_does() {
        assert!(passes_through(SHORT_GRASS));
        assert!(passes_through(OAK_LEAVES));
        assert!(passes_through(SNOW_LAYER));
        assert!(!passes_through(OAK_LOG));
        assert!(!passes_through(CACTUS));
        assert_eq!(opacity(SHORT_GRASS), 0);
        assert_eq!(opacity(OAK_LEAVES), 1);
        assert_eq!(opacity(OAK_LOG), 15);
    }
}
