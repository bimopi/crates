//! Grupo de hilos de generación de terreno, uno para todo el servidor.
//!
//! Antes cada conexión creaba hasta 8 generadores y los usaba en hilos propios: dos
//! jugadores entrando a la vez lanzaban 16 hilos que se peleaban por los núcleos, y dos
//! sesiones que pedían el mismo chunk lo generaban dos veces. Ahora:
//!
//! - Hay un grupo por datos, semilla y dimensión, con un hilo por núcleo y un
//!   generador por hilo (`DimensionGen`: en el overworld lo caro, el árbol compilado y
//!   las reglas, ya es común con `Arc`). El del Nether y el del End se crean la primera
//!   vez que alguien entra en ellos.
//! - Las peticiones urgentes (lo que una sesión va a mandar ya) pasan delante de las de
//!   fondo (los anillos siguientes, que se adelantan para cuando el jugador se mueva).
//! - Un chunk pedido por varias sesiones se genera una sola vez; si ya estaba en la
//!   cola de fondo, sube a la urgente.
//! - Lo generado de fondo espera en una reserva acotada hasta que alguien lo pide.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crate::domain::dimensions::generator::DimensionGen;
use crate::domain::dimensions::Dimension;
use crate::domain::vanilla_chunk::GeneratedChunk;

/// Chunks generados de fondo que se guardan como mucho a la espera (~400 KB cada uno).
/// Si se llena, se tira el más antiguo: se volverá a generar si de verdad hace falta.
const MAX_PREFETCHED: usize = 512;

type Coord = (i32, i32);

/// Un chunk terminado, o el error del generador.
type Outcome = Result<GeneratedChunk, String>;

#[derive(Default)]
struct State {
    urgent: VecDeque<Coord>,
    background: VecDeque<Coord>,
    /// En cola o generándose ahora mismo.
    in_flight: HashSet<Coord>,
    /// Sesiones que esperan cada chunk urgente.
    waiters: HashMap<Coord, usize>,
    /// Terminados y aún no recogidos.
    ready: HashMap<Coord, Outcome>,
    /// Orden de llegada de lo generado de fondo, para descartar lo más viejo.
    prefetched: VecDeque<Coord>,
}

struct Shared {
    state: Mutex<State>,
    /// Avisa a los hilos de que hay trabajo.
    work: Condvar,
    /// Avisa a las sesiones de que algo terminó.
    done: Condvar,
}

/// El grupo de generación de un mundo (datos y semilla).
pub struct WorldgenPool {
    shared: Arc<Shared>,
    threads: usize,
}

type PoolKey = (PathBuf, i64, Dimension);

static POOLS: Mutex<Vec<(PoolKey, Arc<WorldgenPool>)>> = Mutex::new(Vec::new());

/// Hilos de generación (y de decoración) del servidor: uno por núcleo menos uno, que
/// queda para el tic. Con todos los núcleos generando, el tic de bloques llegaba a
/// tardar 40–80 ms mientras un jugador entraba.
pub fn server_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().saturating_sub(1).max(1))
}

/// El grupo de la dimensión, creado la primera vez con `server_threads` hilos.
pub fn pool_for(
    data_root: &Path,
    seed: i64,
    dimension: Dimension,
) -> Result<Arc<WorldgenPool>, String> {
    let mut pools = POOLS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, pool)) = pools
        .iter()
        .find(|((root, stored, dim), _)| root == data_root && *stored == seed && *dim == dimension)
    {
        return Ok(Arc::clone(pool));
    }
    let threads = server_threads();
    let pool = Arc::new(WorldgenPool::start_dimension(
        data_root, seed, dimension, threads,
    )?);
    pools.push((
        (data_root.to_path_buf(), seed, dimension),
        Arc::clone(&pool),
    ));
    Ok(pool)
}

impl WorldgenPool {
    /// Arranca `threads` hilos con el generador del overworld.
    pub fn start(data_root: &Path, seed: i64, threads: usize) -> Result<Self, String> {
        Self::start_dimension(data_root, seed, Dimension::Overworld, threads)
    }

    /// Arranca `threads` hilos con su generador de la dimensión. El primero lee el data
    /// pack; si falla, el error sale aquí y no se crea ningún hilo.
    pub fn start_dimension(
        data_root: &Path,
        seed: i64,
        dimension: Dimension,
        threads: usize,
    ) -> Result<Self, String> {
        let threads = threads.max(1);
        let mut generators = Vec::with_capacity(threads);
        for _ in 0..threads {
            generators.push(DimensionGen::new(data_root, seed, dimension)?);
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            work: Condvar::new(),
            done: Condvar::new(),
        });
        for (index, generator) in generators.into_iter().enumerate() {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name(format!("terreno-{index}"))
                .spawn(move || worker(&shared, generator))
                .map_err(|error| format!("no se pudo crear un hilo de generación: {error}"))?;
        }
        println!(
            "[mundo] generador de terreno de {dimension:?} listo con {threads} hilos compartidos"
        );
        Ok(Self { shared, threads })
    }

    /// Hilos del grupo.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Genera los chunks pedidos (con prioridad) y los devuelve cuando están todos.
    /// Lo que ya estuviera hecho de fondo se entrega al momento.
    pub fn generate(&self, chunks: &[Coord]) -> Result<Vec<(Coord, GeneratedChunk)>, String> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut wanted: Vec<Coord> = Vec::with_capacity(chunks.len());
        let mut seen = HashSet::with_capacity(chunks.len());
        let mut queued = false;
        for &chunk in chunks {
            if !seen.insert(chunk) {
                continue;
            }
            wanted.push(chunk);
            *state.waiters.entry(chunk).or_insert(0) += 1;
            if state.ready.contains_key(&chunk) {
                continue;
            }
            if state.in_flight.contains(&chunk) {
                // Si esperaba de fondo, pasa a la cola urgente.
                if let Some(position) = state.background.iter().position(|&queued| queued == chunk)
                {
                    state.background.remove(position);
                    state.urgent.push_back(chunk);
                    queued = true;
                }
                continue;
            }
            state.in_flight.insert(chunk);
            state.urgent.push_back(chunk);
            queued = true;
        }
        if queued {
            self.shared.work.notify_all();
        }
        while !wanted.iter().all(|chunk| state.ready.contains_key(chunk)) {
            state = self
                .shared
                .done
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let mut out = Vec::with_capacity(wanted.len());
        let mut failure = None;
        for chunk in wanted {
            let left = state.waiters.get_mut(&chunk).map_or(0, |count| {
                *count -= 1;
                *count
            });
            let outcome = if left == 0 {
                state.waiters.remove(&chunk);
                state.ready.remove(&chunk).expect("el chunk está listo")
            } else {
                // Otra sesión también lo espera: se queda una copia para ella.
                state
                    .ready
                    .get(&chunk)
                    .cloned()
                    .expect("el chunk está listo")
            };
            match outcome {
                Ok(generated) => out.push((chunk, generated)),
                Err(error) => failure = Some(error),
            }
        }
        match failure {
            Some(error) => Err(error),
            None => Ok(out),
        }
    }

    /// Encola chunks de fondo, si no están ya en cola ni hechos. No espera.
    pub fn prefetch(&self, chunks: &[Coord]) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut queued = false;
        for &chunk in chunks {
            if state.in_flight.contains(&chunk) || state.ready.contains_key(&chunk) {
                continue;
            }
            state.in_flight.insert(chunk);
            state.background.push_back(chunk);
            queued = true;
        }
        if queued {
            self.shared.work.notify_all();
        }
    }
}

/// Bucle de un hilo: lo urgente primero, luego lo de fondo.
fn worker(shared: &Shared, mut generator: DimensionGen) {
    loop {
        let chunk = {
            let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(chunk) = state
                    .urgent
                    .pop_front()
                    .or_else(|| state.background.pop_front())
                {
                    break chunk;
                }
                state = shared
                    .work
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        // Un fallo del generador no debe dejar colgadas a las sesiones que esperan.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let generated = generator.generate(chunk.0, chunk.1);
            // La memoria por bloque del generador de ruido (Nether, End) crece con el mundo.
            generator.clear_caches();
            generated
        }))
        .unwrap_or_else(|_| Err(format!("el generador falló en el chunk {chunk:?}")));
        let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.in_flight.remove(&chunk);
        if !state.waiters.contains_key(&chunk) {
            // Nadie lo espera todavía: queda en la reserva de fondo, acotada.
            state.prefetched.push_back(chunk);
            while state.prefetched.len() > MAX_PREFETCHED {
                let Some(oldest) = state.prefetched.pop_front() else {
                    break;
                };
                if !state.waiters.contains_key(&oldest) {
                    state.ready.remove(&oldest);
                }
            }
        }
        state.ready.insert(chunk, outcome);
        drop(state);
        shared.done.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::data_pack::game_data_dir;
    use crate::domain::vanilla_chunk::{VanillaChunkGen, WORLD_SEED};

    #[test]
    fn the_pool_gives_the_same_chunks_as_a_lone_generator() {
        let Some(root) = game_data_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let pool = WorldgenPool::start(&root, WORLD_SEED, 3).expect("grupo");
        let chunks = [(0, 0), (1, 0), (0, 1), (1, 0), (-1, -1)];
        pool.prefetch(&[(-1, -1), (5, 5)]);
        let mut generated = pool.generate(&chunks).expect("chunks");
        generated.sort_by_key(|(chunk, _)| *chunk);
        assert_eq!(generated.len(), 4, "los repetidos se piden una vez");
        let mut alone = VanillaChunkGen::new(&root, WORLD_SEED).expect("generador");
        for (chunk, from_pool) in &generated {
            assert_eq!(
                *from_pool,
                alone.generate(chunk.0, chunk.1).unwrap(),
                "chunk {chunk:?}"
            );
        }
        // Lo de fondo también se entrega después.
        let late = pool.generate(&[(5, 5)]).expect("chunk de fondo");
        assert_eq!(late[0].1, alone.generate(5, 5).unwrap());
    }

    #[test]
    fn two_sessions_waiting_for_the_same_chunk_both_get_it() {
        let Some(root) = game_data_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let pool = Arc::new(WorldgenPool::start(&root, WORLD_SEED, 2).expect("grupo"));
        let handles: Vec<_> = (0..3)
            .map(|_| {
                let pool = Arc::clone(&pool);
                std::thread::spawn(move || {
                    pool.generate(&[(7, -3), (8, -3)]).expect("chunks").len()
                })
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().unwrap(), 2);
        }
    }
}
