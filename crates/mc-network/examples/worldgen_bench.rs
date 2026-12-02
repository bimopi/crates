//! Banco de pruebas reproducible de la generación de terreno desde cero.
//!
//! Genera dos zonas de chunks (alrededor del spawn y una lejana) e imprime el tiempo
//! total, los ms por chunk (de pared y de CPU por hilo) y un hash FNV-1a de los bloques
//! y los biomas generados. El hash sirve de referencia: una optimización solo vale si
//! lo deja igual bit a bit.
//!
//! `cargo run --release -p mc-network --example worldgen_bench -- [radio] [hilos]`
//!
//! - `radio`: radio de cada zona en chunks (10 = 441 chunks, como una entrada).
//! - `hilos`: hilos que reparten la zona (por defecto, todos los núcleos).
use std::time::{Duration, Instant};

use mc_network::adapters::data_pack::game_data_dir;
use mc_network::domain::vanilla_chunk::{GeneratedChunk, VanillaChunkGen, WORLD_SEED};

/// Centros de las zonas: el spawn y un sitio lejano (unos 32 000 bloques).
const ZONES: [(&str, i32, i32); 2] = [("spawn", 0, 0), ("lejos", 2000, -1500)];

/// Lo que devuelve cada hilo: su tiempo y sus chunks.
type ThreadResult = (Duration, Vec<((i32, i32), GeneratedChunk)>);

/// FNV-1a de 64 bits: sencillo, sin dependencias y estable entre plataformas.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

fn hash_chunk(hash: &mut Fnv, (x, z): (i32, i32), chunk: &GeneratedChunk) {
    hash.bytes(&x.to_le_bytes());
    hash.bytes(&z.to_le_bytes());
    for state in &chunk.block_states {
        hash.bytes(&state.to_le_bytes());
    }
    for biome in &chunk.biomes {
        hash.bytes(biome.as_bytes());
        hash.bytes(&[0]);
    }
}

fn main() {
    let radius: i32 = std::env::args()
        .nth(1)
        .map_or(10, |r| r.parse().expect("radio"));
    let threads: usize = std::env::args().nth(2).map_or_else(
        || std::thread::available_parallelism().map_or(1, |n| n.get()),
        |t| t.parse().expect("hilos"),
    );
    let root = game_data_dir().expect("sin datos del juego: define MC_DATA_DIR");

    let started = Instant::now();
    let mut generators: Vec<VanillaChunkGen> = (0..threads)
        .map(|_| VanillaChunkGen::new(&root, WORLD_SEED).expect("generador"))
        .collect();
    println!("generadores ({threads} hilos): {:?}", started.elapsed());

    let mut total_hash = Fnv::new();
    for (name, center_x, center_z) in ZONES {
        let chunks: Vec<(i32, i32)> = (-radius..=radius)
            .flat_map(|dz| (-radius..=radius).map(move |dx| (center_x + dx, center_z + dz)))
            .collect();
        let started = Instant::now();
        let per = chunks.len().div_ceil(threads);
        let results: Vec<ThreadResult> = std::thread::scope(|scope| {
            let handles: Vec<_> = generators
                .iter_mut()
                .zip(chunks.chunks(per))
                .map(|(generator, part)| {
                    scope.spawn(move || {
                        let started = Instant::now();
                        let out: Vec<_> = part
                            .iter()
                            .map(|&(x, z)| {
                                let chunk = generator.generate(x, z).expect("chunk");
                                generator.clear_caches();
                                ((x, z), chunk)
                            })
                            .collect();
                        (started.elapsed(), out)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("hilo"))
                .collect()
        });
        let wall = started.elapsed();
        let cpu: Duration = results.iter().map(|(time, _)| *time).sum();
        let mut generated: Vec<_> = results.into_iter().flat_map(|(_, out)| out).collect();
        generated.sort_by_key(|(position, _)| *position);
        let mut hash = Fnv::new();
        for (position, chunk) in &generated {
            hash_chunk(&mut hash, *position, chunk);
            hash_chunk(&mut total_hash, *position, chunk);
        }
        let count = generated.len() as f64;
        println!(
            "{name}: {} chunks en {:.2} s | {:.2} ms/chunk de pared | {:.2} ms/chunk por hilo | hash {:016x}",
            generated.len(),
            wall.as_secs_f64(),
            wall.as_secs_f64() * 1000.0 / count,
            cpu.as_secs_f64() * 1000.0 / count,
            hash.0
        );
    }
    println!("hash total {:016x}", total_hash.0);
}
