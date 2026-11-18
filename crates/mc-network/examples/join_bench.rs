//! Mide las fases de una entrada al mundo sin red: generar, luz, cargas y codificar.
//! `cargo run --release -p mc-network --example join_bench -- <ruta a data/minecraft> [radio]`
use std::path::PathBuf;
use std::time::Instant;

use mc_network::adapters::json::StdJsonEncoder;
use mc_network::application::codec::{frame, packet};
use mc_network::domain::vanilla_chunk::{VanillaChunkGen, WORLD_SEED};
use mc_network::domain::{ClientboundPacket, WorldState};

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("ruta a data/minecraft"));
    let radius: i32 = std::env::args().nth(2).map_or(10, |r| r.parse().unwrap());
    let chunks: Vec<(i32, i32)> = (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |z| (x, z)))
        .collect();

    let started = Instant::now();
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let mut generators: Vec<VanillaChunkGen> = (0..workers)
        .map(|_| VanillaChunkGen::new(&root, WORLD_SEED).unwrap())
        .collect();
    println!("generadores ({workers}): {:?}", started.elapsed());

    let started = Instant::now();
    let per = chunks.len().div_ceil(workers);
    let generated: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = generators
            .iter_mut()
            .zip(chunks.chunks(per))
            .map(|(generator, part)| {
                scope.spawn(move || {
                    part.iter()
                        .map(|&(x, z)| {
                            let chunk = generator.generate(x, z).unwrap();
                            generator.clear_caches();
                            ((x, z), chunk)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    println!("generar {} chunks: {:?}", chunks.len(), started.elapsed());

    let mut world = WorldState::default();
    let started = Instant::now();
    for ((x, z), chunk) in generated {
        world.insert_terrain(x, z, chunk);
    }
    println!("insertar terreno: {:?}", started.elapsed());

    // Decoración (árboles, menas...): cada chunk con sus ocho vecinos generados.
    let started = Instant::now();
    let decorator = mc_network::domain::world_state::decorator_for(
        &root,
        WORLD_SEED,
        mc_network::domain::dimensions::Dimension::Overworld,
    )
    .unwrap();
    println!("cargar decoración: {:?}", started.elapsed());
    let started = Instant::now();
    let decorated = world.decorate_chunks(&decorator, &chunks);
    println!("decorar {decorated} chunks: {:?}", started.elapsed());

    let started = Instant::now();
    world.prefill_light(&chunks);
    let payloads = world.chunk_payloads(&chunks);
    println!("luz + cargas: {:?}", started.elapsed());

    let started = Instant::now();
    let mut bytes = 0usize;
    for (&(x, z), payload) in chunks.iter().zip(payloads) {
        let packet = ClientboundPacket::LevelChunkWithLight {
            x,
            z,
            biomes: [0; 16],
            block_states: payload.block_states,
            light: payload.light,
        };
        let encoded = packet::encode_clientbound(&packet, &StdJsonEncoder).unwrap();
        bytes += frame::encode_compressed(&encoded).len();
    }
    println!("codificar + comprimir: {:?} ({} KB)", started.elapsed(), bytes / 1024);
}
