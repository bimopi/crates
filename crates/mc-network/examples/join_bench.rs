//! Mide las fases de una entrada al mundo sin red: generar, luz, cargas y codificar.
//! `cargo run --release -p mc-network --example join_bench -- <ruta a data/minecraft> [radio]`
use std::path::PathBuf;
use std::time::Instant;

use mc_network::adapters::json::StdJsonEncoder;
use mc_network::application::codec::{frame, packet};
use mc_network::application::worldgen_pool::WorldgenPool;
use mc_network::domain::vanilla_chunk::WORLD_SEED;
use mc_network::domain::{ClientboundPacket, WorldState};

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("ruta a data/minecraft"));
    let radius: i32 = std::env::args().nth(2).map_or(10, |r| r.parse().unwrap());
    let chunks: Vec<(i32, i32)> = (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |z| (x, z)))
        .collect();

    let started = Instant::now();
    let pool = WorldgenPool::start(
        &root,
        WORLD_SEED,
        mc_network::application::worldgen_pool::server_threads(),
    )
    .unwrap();
    println!(
        "grupo de generación ({} hilos): {:?}",
        pool.threads(),
        started.elapsed()
    );

    let started = Instant::now();
    let generated = pool.generate(&chunks).unwrap();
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

    // Hash FNV-1a de los bloques decorados: la decoración debe ser determinista (mismo
    // hash en cada ejecución, con cualquier número de hilos).
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for payload in &payloads {
        for state in &payload.block_states {
            for byte in state.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    println!("hash de los bloques decorados {hash:016x}");

    // Un tic de la simulación de bloques (ticks aleatorios de la fase 2) con un
    // jugador en el origen: tiene que caber de sobra en los 50 ms del tic.
    let started = Instant::now();
    for _ in 0..20 {
        world.step_blocks(&[(0.5, 0.5)], &[]);
    }
    println!("tic de bloques (media de 20): {:?}", started.elapsed() / 20);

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
    println!(
        "codificar + comprimir: {:?} ({} KB)",
        started.elapsed(),
        bytes / 1024
    );
}
