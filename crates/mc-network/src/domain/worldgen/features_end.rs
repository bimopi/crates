//! Islas pequeñas, planta de fruta coral, pilares y puerta de regreso del End.

use super::model::Ctx;
use super::random::BitRandom;

type Pos = (i32, i32, i32);

/// `Util.shuffle`, el mismo barajado que usa el liquen.
fn shuffle<T>(items: &mut [T], random: &mut impl BitRandom) {
    let mut i = items.len();
    while i > 1 {
        let swap = random.next_int_bounded(i as i32) as usize;
        items.swap(i - 1, swap);
        i -= 1;
    }
}

/// `Direction.values()`: abajo, arriba, norte, sur, oeste, este.
const DIRECTIONS: [(i32, i32, i32, &str); 6] = [
    (0, -1, 0, "down"),
    (0, 1, 0, "up"),
    (0, 0, -1, "north"),
    (0, 0, 1, "south"),
    (-1, 0, 0, "west"),
    (1, 0, 0, "east"),
];
/// Un pilar de obsidiana del End (`EndSpikeFeature.EndSpike`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndSpike {
    pub x: i32,
    pub z: i32,
    pub radius: i32,
    pub height: i32,
    pub guarded: bool,
}

/// `getSpikesForLevel` + `SpikeCacheLoader`: los diez pilares en círculo de radio 42, con
/// tamaños barajados con la semilla del mundo.
pub fn end_spikes(world_seed: i64) -> Vec<EndSpike> {
    let key = super::random::LegacyRandom::new(world_seed).next_long() & 65_535;
    let mut random = super::random::LegacyRandom::new(key);
    let mut sizes: Vec<i32> = (0..10).collect();
    shuffle(&mut sizes, &mut random);
    (0..10)
        .map(|i| {
            let angle = 2.0 * (-std::f64::consts::PI + std::f64::consts::PI / 10.0 * (i as f64));
            let size = sizes[i as usize];
            EndSpike {
                x: (42.0 * angle.cos()).floor() as i32,
                z: (42.0 * angle.sin()).floor() as i32,
                radius: 2 + size / 3,
                height: 76 + size * 3,
                guarded: size == 1 || size == 2,
            }
        })
        .collect()
}

/// `EndSpikeFeature.place`: los pilares cuyo centro cae en este chunk, con su jaula de
/// barrotes si está protegido y la roca madre con fuego donde iría el cristal.
pub fn place_end_spikes(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
    let obsidian = ctx.blocks.default_state("minecraft:obsidian").unwrap_or(0);
    let bars = ctx.blocks.default_state("minecraft:iron_bars").unwrap_or(0);
    let bedrock = ctx.blocks.default_state("minecraft:bedrock").unwrap_or(0);
    let fire = ctx.blocks.default_state("minecraft:fire").unwrap_or(0);
    let chunk = (origin.0.div_euclid(16), origin.2.div_euclid(16));
    for spike in end_spikes(ctx.seed) {
        if (spike.x.div_euclid(16), spike.z.div_euclid(16)) != chunk {
            continue;
        }
        let r = spike.radius;
        for z in spike.z - r..=spike.z + r {
            for y in ctx.region.min_y()..=spike.height + 10 {
                for x in spike.x - r..=spike.x + r {
                    let (dx, dz) = (i64::from(x - spike.x), i64::from(z - spike.z));
                    if dx * dx + dz * dz <= i64::from(r * r + 1) && y < spike.height {
                        ctx.set(x, y, z, obsidian);
                    } else if y > 65 {
                        ctx.set(x, y, z, 0);
                    }
                }
            }
        }
        if spike.guarded {
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    for dy in 0..=3 {
                        let top = dy == 3;
                        if dx.abs() == 2 || dz.abs() == 2 || top {
                            let x_edge = dx == -2 || dx == 2 || top;
                            let z_edge = dz == -2 || dz == 2 || top;
                            let flag = |value: bool| if value { "true" } else { "false" };
                            let mut state = bars;
                            for (key, value) in [
                                ("north", x_edge && dz != -2),
                                ("south", x_edge && dz != 2),
                                ("west", z_edge && dx != -2),
                                ("east", z_edge && dx != 2),
                            ] {
                                state = ctx
                                    .blocks
                                    .with_property(state, key, flag(value))
                                    .unwrap_or(state);
                            }
                            ctx.set(spike.x + dx, spike.height + dy, spike.z + dz, state);
                        }
                    }
                }
            }
        }
        // El cristal del End es una entidad: se gasta su giro y se ponen sus bloques.
        let _ = ctx.random.next_float();
        ctx.set(spike.x, spike.height, spike.z, bedrock);
        ctx.set(spike.x, spike.height + 1, spike.z, fire);
    }
    true
}

/// `EndIslandFeature.place`: una isla de piedra del End que se estrecha hacia abajo.
pub fn place_end_island(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
    let Some(end_stone) = ctx.blocks.default_state("minecraft:end_stone") else {
        return false;
    };
    let mut size = ctx.random.next_int_bounded(3) as f32 + 4.0;
    let mut y = 0;
    while size > 0.5 {
        let min = (-size).floor() as i32;
        let max = size.ceil() as i32;
        let limit = (size + 1.0) * (size + 1.0);
        for x in min..=max {
            for z in min..=max {
                if (x * x + z * z) as f32 <= limit {
                    ctx.set(origin.0 + x, origin.1 + y, origin.2 + z, end_stone);
                }
            }
        }
        size -= ctx.random.next_int_bounded(2) as f32 + 0.5;
        y -= 1;
    }
    true
}

/// Norte, este, sur, oeste: el orden de `Direction.Plane.HORIZONTAL`.
const HORIZONTAL: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// `ChorusPlantFeature.place` y `ChorusFlowerBlock.generatePlant`.
pub fn place_chorus_plant(ctx: &mut Ctx<'_, '_>, origin: Pos) -> bool {
    if ctx.blocks.default_state("minecraft:chorus_plant").is_none() {
        return false;
    }
    let (x, y, z) = origin;
    if !ctx.is_air(ctx.get(x, y, z))
        || !ctx
            .blocks
            .in_tag(ctx.get(x, y - 1, z), "minecraft:supports_chorus_plant")
    {
        return false;
    }
    write_chorus_plant(ctx, x, y, z);
    grow_chorus(ctx, origin, origin, 8, 0);
    true
}

fn horizontal_clear(ctx: &Ctx<'_, '_>, x: i32, y: i32, z: i32, ignore: Option<(i32, i32)>) -> bool {
    HORIZONTAL
        .iter()
        .all(|&dir| ignore == Some(dir) || ctx.is_air(ctx.get(x + dir.0, y, z + dir.1)))
}

fn chorus_plant_state(ctx: &Ctx<'_, '_>, x: i32, y: i32, z: i32) -> i32 {
    let Some(mut state) = ctx.blocks.default_state("minecraft:chorus_plant") else {
        return 0;
    };
    let connected = |dx, dy, dz, support| {
        let neighbor = ctx.get(x + dx, y + dy, z + dz);
        ctx.blocks.is(neighbor, "minecraft:chorus_plant")
            || ctx.blocks.is(neighbor, "minecraft:chorus_flower")
            || (support
                && ctx
                    .blocks
                    .in_tag(neighbor, "minecraft:supports_chorus_plant"))
    };
    for (key, dx, dy, dz, support) in [
        ("down", 0, -1, 0, true),
        ("up", 0, 1, 0, false),
        ("north", 0, 0, -1, false),
        ("east", 1, 0, 0, false),
        ("south", 0, 0, 1, false),
        ("west", -1, 0, 0, false),
    ] {
        let value = if connected(dx, dy, dz, support) {
            "true"
        } else {
            "false"
        };
        state = ctx.blocks.with_property(state, key, value).unwrap_or(state);
    }
    state
}

fn write_chorus_plant(ctx: &mut Ctx<'_, '_>, x: i32, y: i32, z: i32) {
    ctx.set(x, y, z, chorus_plant_state(ctx, x, y, z));
    for (dx, dy, dz, _) in DIRECTIONS {
        let (nx, ny, nz) = (x + dx, y + dy, z + dz);
        if ctx.blocks.is(ctx.get(nx, ny, nz), "minecraft:chorus_plant") {
            ctx.set(nx, ny, nz, chorus_plant_state(ctx, nx, ny, nz));
        }
    }
}

fn write_chorus_flower(ctx: &mut Ctx<'_, '_>, x: i32, y: i32, z: i32) {
    let Some(flower) = ctx.blocks.default_state("minecraft:chorus_flower") else {
        return;
    };
    let state = ctx
        .blocks
        .with_property(flower, "age", "5")
        .unwrap_or(flower);
    ctx.set(x, y, z, state);
    for (dx, dy, dz, _) in DIRECTIONS {
        let (nx, ny, nz) = (x + dx, y + dy, z + dz);
        if ctx.blocks.is(ctx.get(nx, ny, nz), "minecraft:chorus_plant") {
            ctx.set(nx, ny, nz, chorus_plant_state(ctx, nx, ny, nz));
        }
    }
}

/// `growTreeRecursive`. `max_spread` es 8 en la característica.
fn grow_chorus(ctx: &mut Ctx<'_, '_>, current: Pos, start: Pos, max_spread: i32, depth: i32) {
    let mut height = ctx.random.next_int_bounded(4) + 1;
    if depth == 0 {
        height += 1;
    }
    for step in 0..height {
        let target_y = current.1 + step + 1;
        if !horizontal_clear(ctx, current.0, target_y, current.2, None) {
            return;
        }
        write_chorus_plant(ctx, current.0, target_y, current.2);
        write_chorus_plant(ctx, current.0, target_y - 1, current.2);
    }
    let mut placed_stem = false;
    if depth < 4 {
        let mut stems = ctx.random.next_int_bounded(4);
        if depth == 0 {
            stems += 1;
        }
        for _ in 0..stems {
            let dir = HORIZONTAL[ctx.random.next_int_bounded(HORIZONTAL.len() as i32) as usize];
            let target = (current.0 + dir.0, current.1 + height, current.2 + dir.1);
            let back = (-dir.0, -dir.1);
            if (target.0 - start.0).abs() < max_spread
                && (target.2 - start.2).abs() < max_spread
                && ctx.is_air(ctx.get(target.0, target.1, target.2))
                && ctx.is_air(ctx.get(target.0, target.1 - 1, target.2))
                && horizontal_clear(ctx, target.0, target.1, target.2, Some(back))
            {
                placed_stem = true;
                write_chorus_plant(ctx, target.0, target.1, target.2);
                write_chorus_plant(ctx, target.0 + back.0, target.1, target.2 + back.1);
                grow_chorus(ctx, target, start, max_spread, depth + 1);
            }
        }
    }
    if !placed_stem {
        write_chorus_flower(ctx, current.0, current.1 + height, current.2);
    }
}

/// `EndGatewayFeature.place`: el portal y su marco de roca madre. `exit` y `exact` son
/// el destino de la entidad; este servidor todavía no guarda esa entidad.
pub fn place_end_gateway(
    ctx: &mut Ctx<'_, '_>,
    origin: Pos,
    exit: Option<&Pos>,
    exact: bool,
) -> bool {
    let _ = (exit, exact);
    let Some(gateway) = ctx.blocks.default_state("minecraft:end_gateway") else {
        return false;
    };
    let bedrock = ctx.blocks.default_state("minecraft:bedrock").unwrap_or(0);
    let air = ctx.blocks.default_state("minecraft:air").unwrap_or(0);
    for y in -2i32..=2 {
        for z in -1..=1 {
            for x in -1..=1 {
                let same_x = x == 0;
                let same_y = y == 0;
                let same_z = z == 0;
                let cap = y.abs() == 2;
                let state = if same_x && same_y && same_z {
                    gateway
                } else if same_y {
                    air
                } else if cap && same_x && same_z {
                    bedrock
                } else if (same_x || same_z) && !cap {
                    bedrock
                } else {
                    air
                };
                ctx.set(origin.0 + x, origin.1 + y, origin.2 + z, state);
            }
        }
    }
    true
}

#[cfg(test)]
mod end_feature_tests {
    use super::*;
    use crate::domain::flat_world::{MIN_Y, WORLD_HEIGHT};
    use crate::domain::worldgen::model::Ctx;
    use crate::domain::worldgen::random::WorldgenRandom;
    use crate::domain::worldgen::region::Region;
    use crate::domain::worldgen::{blocks::BlockRegistry, library::Library};

    #[test]
    fn el_end_coloca_isla_coral_y_puerta() {
        let Some(root) = crate::domain::worldgen::tests::data_root() else {
            return;
        };
        let Ok(blocks) = BlockRegistry::load(&root) else {
            return;
        };
        let blocks = std::sync::Arc::new(blocks);
        let biomes = [
            "minecraft:end_highlands".to_owned(),
            "minecraft:small_end_islands".to_owned(),
        ];
        let library = Library::load(&root, blocks.clone(), &biomes, 0);
        for missing in ["end_island", "chorus_plant", "end_gateway"] {
            assert!(
                !library.unsupported.contains_key(missing),
                "{missing} sigue sin portar"
            );
        }
        let gateway = library.placed("minecraft:end_gateway_return").cloned();
        assert!(gateway.is_some(), "la puerta de regreso no cargó");
        match gateway.as_ref().map(|placed| placed.feature.as_ref()) {
            Some(super::super::features::Feature::EndGateway {
                exit: Some((100, 50, 0)),
                exact: true,
            }) => {}
            other => panic!("puerta inesperada: {other:?}"),
        }

        let mut arrays: Vec<Vec<u16>> = (0..9).map(|_| vec![0u16; WORLD_HEIGHT * 256]).collect();
        let names: [String; 16] = std::array::from_fn(|_| "minecraft:end_highlands".to_owned());
        let end_stone = blocks
            .default_state("minecraft:end_stone")
            .expect("piedra del end");
        let column = ((64 - MIN_Y) as usize) * 256 + 8 * 16 + 8;
        arrays[4][column] = end_stone as u16;
        let mut region = Region::new((0, 0), MIN_Y, WORLD_HEIGHT as i32);
        for (slot, array) in arrays.iter_mut().enumerate() {
            region.attach(
                ((slot % 3) as i32 - 1, (slot / 3) as i32 - 1),
                array,
                &names,
            );
        }
        let mut random = WorldgenRandom::new(7);
        let mut ctx = Ctx {
            region: &mut region,
            blocks: &blocks,
            random: &mut random,
            library: &library,
            seed: 7,
        };
        assert!(place_chorus_plant(&mut ctx, (8, 65, 8)));
        let mut chorus = false;
        for y in 65..80 {
            let state = ctx.get(8, y, 8);
            chorus |= blocks.is(state, "minecraft:chorus_plant")
                || blocks.is(state, "minecraft:chorus_flower");
        }
        assert!(chorus, "el coral no creció sobre la piedra del end");

        assert!(place_end_island(&mut ctx, (8, 60, 8)));
        assert!(
            blocks.is(ctx.get(8, 60, 8), "minecraft:end_stone"),
            "la isla no puso piedra del end"
        );

        assert!(place_end_gateway(
            &mut ctx,
            (8, 70, 8),
            Some(&(100, 50, 0)),
            true
        ));
        assert!(blocks.is(ctx.get(8, 70, 8), "minecraft:end_gateway"));
        assert!(blocks.is(ctx.get(8, 72, 8), "minecraft:bedrock"));
        assert!(blocks.is(ctx.get(8, 68, 8), "minecraft:bedrock"));
        assert!(blocks.is(ctx.get(9, 70, 8), "minecraft:air") || ctx.get(9, 70, 8) == 0);
    }
}
#[cfg(test)]
mod spike_tests {
    use super::*;

    #[test]
    fn los_diez_pilares_del_end_rodean_el_origen() {
        let spikes = end_spikes(12_345);
        assert_eq!(spikes.len(), 10);
        let mut heights: Vec<i32> = spikes.iter().map(|spike| spike.height).collect();
        heights.sort_unstable();
        assert_eq!(
            heights,
            (0..10).map(|size| 76 + size * 3).collect::<Vec<_>>()
        );
        for spike in &spikes {
            let distance = f64::from(spike.x * spike.x + spike.z * spike.z).sqrt();
            assert!((40.0..=43.0).contains(&distance), "pilar fuera del círculo");
        }
        assert_eq!(spikes.iter().filter(|spike| spike.guarded).count(), 2);
        assert_eq!(
            spikes,
            end_spikes(12_345),
            "la misma semilla da los mismos pilares"
        );
    }
}
