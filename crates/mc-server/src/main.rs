use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use mc_network::adapters::data_pack::{game_data_dir_for, load_catalog};
use mc_network::adapters::json::StdJsonEncoder;
use mc_network::adapters::local_chat::LocalChat;
use mc_network::adapters::offline_profiles::OfflineProfiles;
use mc_network::adapters::player_positions::PlayerPositions;
use mc_network::adapters::players::InMemoryPlayers;
use mc_network::adapters::static_status::StaticStatus;
use mc_network::adapters::tcp::TcpTransport;
use mc_network::adapters::{dimension_worlds, world_file};
use mc_network::application::dimensions::Dimensions;
use mc_network::application::{block_tick, world_tick};
use mc_network::domain::dimensions::Dimension;
use mc_network::application::Session;
use mc_network::domain::game_version::GameVersion;
use mc_network::domain::vanilla_chunk::WORLD_SEED;
use mc_network::domain::world_rules::{WorldBorder, WorldRules};
use mc_network::domain::{Players, ServerStatus, Version};
use mc_network::ports::PlayerRegistry;

mod loot_drops;
mod server_properties;

const SAVE_INTERVAL: Duration = Duration::from_secs(2);
const TICK_INTERVAL: Duration = Duration::from_millis(50);
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// El terreno a más de esta distancia (en chunks) de todo jugador se libera: la
/// distancia de vista máxima y dos de margen.
const TERRAIN_KEEP_RADIUS: i32 = mc_network::domain::flat_world::MAX_VIEW_DISTANCE + 2;
/// Chunks de terreno que se guardan en memoria antes de liberar los más lejanos
/// (~200 KB de bloques + ~100 KB de luz cada uno: unos 600 MB como mucho). Cubre de
/// sobra la zona de varios jugadores y lo visitado hace poco, que no se regenera.
const TERRAIN_MAX_CHUNKS: usize = 2048;
/// Un chunk recién generado no se libera antes de esto.
const TERRAIN_MIN_AGE: Duration = Duration::from_secs(60);

/// Cierre limpio: Ctrl+C pide guardar y salir en vez de cortar el proceso.
#[cfg(windows)]
mod shutdown {
    use std::sync::atomic::{AtomicBool, Ordering};

    static REQUESTED: AtomicBool = AtomicBool::new(false);

    extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    extern "system" fn handler(_control: u32) -> i32 {
        REQUESTED.store(true, Ordering::SeqCst);
        1
    }

    /// Registra el manejador de Ctrl+C. Devuelve falso si el sistema lo rechaza.
    pub fn install() -> bool {
        unsafe { SetConsoleCtrlHandler(Some(handler), 1) != 0 }
    }

    pub fn requested() -> bool {
        REQUESTED.load(Ordering::SeqCst)
    }
}

#[cfg(not(windows))]
mod shutdown {
    pub fn install() -> bool {
        false
    }

    pub fn requested() -> bool {
        false
    }
}

fn main() -> std::io::Result<()> {
    let properties =
        server_properties::ServerProperties::load(&PathBuf::from("server.properties"))?;
    properties.validate_compatibility_options()?;
    let game_version = GameVersion::from_name(&properties.server_version).ok_or_else(|| {
        let supported = GameVersion::SUPPORTED
            .iter()
            .map(|version| version.name)
            .collect::<Vec<_>>()
            .join(", ");
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "versión {} no disponible; las versiones compiladas son: {supported}",
                properties.server_version,
            ),
        )
    })?;
    let address = ("0.0.0.0", properties.server_port);
    let data_root = match game_data_dir_for(game_version.name) {
        Some(dir) => dir,
        None => {
            eprintln!(
                "No encuentro los datos del juego. Define MC_DATA_DIR con la carpeta \
                 `data/minecraft` de tu copia, o ponla en `data/minecraft` junto al proyecto."
            );
            std::process::exit(1);
        }
    };
    println!("datos del juego en {}", data_root.display());
    let world_path = PathBuf::from(
        std::env::var("MC_WORLD_FILE").unwrap_or_else(|_| "world-overrides.txt".to_owned()),
    );
    let catalog = load_catalog(&data_root)?;
    // Botín de bloques de vanilla. Si el data pack no lo trae, cada bloque suelta su objeto.
    let block_drops = match loot_drops::LootBlockDrops::load(&data_root) {
        Ok((drops, summary)) => {
            println!(
                "tablas de botín: {} ({} estados de bloque)",
                summary.tables, summary.block_states
            );
            for error in &summary.errors {
                eprintln!("tabla de botín ignorada: {error}");
            }
            Some(drops)
        }
        Err(error) => {
            eprintln!("sin tablas de botín ({error}); cada bloque suelta su propio objeto");
            None
        }
    };
    let block_drops: Option<&dyn mc_network::ports::BlockDrops> =
        block_drops.as_ref().map(|drops| drops as _);
    // Un mundo y un difusor por dimensión: overworld, Nether y End.
    let dimensions = Dimensions::new(
        dimension_worlds::load_all_with_regions(&world_path)?,
        [LocalChat::default(), LocalChat::default(), LocalChat::default()],
    );
    // Borde, protección del spawn y distancia de simulación de `server.properties`.
    let rules = WorldRules {
        border: WorldBorder::with_max_world_size(properties.max_world_size),
        spawn_protection: properties.spawn_protection,
        simulation_distance: properties.simulation_distance,
        ..WorldRules::default()
    };
    let players = InMemoryPlayers::default();
    let positions_path = PathBuf::from(
        std::env::var("MC_PLAYERS_FILE").unwrap_or_else(|_| "players.txt".to_owned()),
    );
    let positions = PlayerPositions::new(positions_path)?;
    let listener = TcpListener::bind(address)?;
    let status = StaticStatus::new(ServerStatus {
        description: "Servidor de prueba en Rust".to_owned(),
        players: Some(Players {
            max: properties.max_players,
            online: 0,
        }),
        version: Some(Version {
            name: game_version.name.to_owned(),
            protocol: game_version.protocol,
        }),
        enforces_secure_chat: false,
    });
    let encoder = StdJsonEncoder;
    let profiles = OfflineProfiles;
    println!(
        "escuchando en {}:{} (Minecraft {}, {} registros sincronizados, {} grupos de tags)",
        address.0,
        address.1,
        game_version.name,
        catalog.registries.len(),
        catalog.tags.len()
    );
    println!("cambios del mundo en {}", world_path.display());
    println!("reloj del mundo a 20 ticks por segundo");
    if !shutdown::install() {
        println!("aviso: no se pudo registrar el cierre con Ctrl+C");
    }

    thread::scope(|scope| {
        let dimensions = &dimensions;
        let players = &players;
        let positions = &positions;
        let world_path = &world_path;
        scope.spawn(move || {
            let encoder = StdJsonEncoder;
            // Reloj por fecha límite: el trabajo del tic no se suma a la espera, así que el
            // mundo va a 20 tics por segundo de verdad (antes 50 ms + lo que tardara el tic).
            let mut next_tick = Instant::now() + TICK_INTERVAL;
            while !shutdown::requested() {
                let now = Instant::now();
                if next_tick > now {
                    thread::sleep(next_tick - now);
                    next_tick += TICK_INTERVAL;
                } else if now - next_tick > TICK_INTERVAL * 20 {
                    // Más de un segundo atrás (pausa del sistema): se sigue desde ahora en
                    // vez de encadenar cientos de tics seguidos.
                    next_tick = now + TICK_INTERVAL;
                } else {
                    next_tick += TICK_INTERVAL;
                }
                // Cada dimensión simula su mundo y avisa solo a los suyos. La hora y el
                // clima solo avanzan en el overworld: el Nether y el End tienen la hora
                // fija y no llueve.
                let snapshot = players.snapshot();
                for (dimension, world, chat) in dimensions.each() {
                    // Solo avanza lo que está a la distancia de simulación de algún jugador
                    // de esta dimensión.
                    let around: Vec<(f64, f64)> = snapshot
                        .iter()
                        .filter(|player| dimensions.player_dimension(player.entity_id) == dimension)
                        .map(|player| (player.x, player.z))
                        .collect();
                    let events = {
                        let mut guard = world.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.set_simulation_area(&around, rules.simulation_distance);
                        guard.step_drops(Instant::now())
                    };
                    world_tick::publish_drop_events(chat, &encoder, &events);
                    world_tick::step_primed_with_drops(world, players, chat, &encoder, block_drops);
                    world_tick::tick_falling(world, players, chat, &encoder);
                    world_tick::tick_fluids(world, chat, &encoder);
                    world_tick::tick_neighbor_updates_with_drops(world, players, chat, &encoder, block_drops);
                    block_tick::tick_blocks_for(
                        world,
                        players,
                        &|entity_id| dimensions.player_dimension(entity_id) == dimension,
                        chat,
                        &encoder,
                        block_drops,
                    );
                    if dimension == Dimension::Overworld {
                        world_tick::tick_clock(world, chat, &encoder);
                        world_tick::tick_weather(world, chat, &encoder);
                        world_tick::tick_mobs(world, players, chat, &encoder);
                    }
                }
            }
        });
        scope.spawn(move || {
            while !shutdown::requested() {
                thread::sleep(SAVE_INTERVAL);
                let snapshot = players.snapshot();
                for (dimension, world, _) in dimensions.each() {
                    // Solo el texto se arma con el mundo bloqueado; el disco va después.
                    let positions: Vec<(f64, f64)> = snapshot
                        .iter()
                        .filter(|player| dimensions.player_dimension(player.entity_id) == dimension)
                        .map(|player| (player.x, player.z))
                        .collect();
                    let (text, chunks, store) = {
                        let mut guard = world
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        // Memoria: el terreno que nadie puede ver se libera (lo que cambió
                        // se guarda antes en su región; el resto se regenera igual).
                        guard.evict_far_terrain(
                            &positions,
                            TERRAIN_KEEP_RADIUS,
                            TERRAIN_MIN_AGE,
                            TERRAIN_MAX_CHUNKS,
                        );
                        (
                            guard.take_dirty().then(|| world_file::render(&guard)),
                            guard.take_unsaved_chunks(),
                            guard.chunk_store(),
                        )
                    };
                    // Los chunks se comprimen y escriben sin el mundo bloqueado.
                    if let Some(store) = store {
                        let mut failed = Vec::new();
                        for (chunk, data) in &chunks {
                            if let Err(error) = store.save(*chunk, data) {
                                eprintln!("no se pudo guardar el chunk {chunk:?}: {error}");
                                failed.push(*chunk);
                            }
                        }
                        if !failed.is_empty() {
                            world
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .requeue_unsaved(&failed);
                        }
                    }
                    if let Some(text) = text {
                        if let Err(error) = dimension_worlds::write_rendered(world_path, dimension, &text) {
                            eprintln!("no se pudo guardar {}: {error}", dimension.key());
                        }
                    }
                }
            }
        });

        // El bucle de aceptación no bloquea para poder mirar la señal de cierre.
        if let Err(error) = listener.set_nonblocking(true) {
            eprintln!("no se pudo poner el listener en modo no bloqueante: {error}");
        }
        while !shutdown::requested() {
            match listener.accept() {
                Ok((stream, _)) => {
                    if let Err(error) = stream.set_nonblocking(false) {
                        eprintln!("no se pudo preparar la conexión: {error}");
                        continue;
                    }
                    let status = &status;
                    let encoder = &encoder;
                    let profiles = &profiles;
                    let catalog = &catalog;
                    let data_root = &data_root;
                    scope.spawn(move || {
                        let peer = stream.peer_addr().ok();
                        let transport = match TcpTransport::new(stream) {
                            Ok(transport) => transport,
                            Err(error) => {
                                eprintln!("conexión {peer:?} no se pudo configurar: {error}");
                                return;
                            }
                        };
                        let mut session = Session::new(
                            transport,
                            status,
                            encoder,
                            profiles,
                            catalog,
                            game_version,
                            dimensions.world(Dimension::Overworld),
                            dimensions.broadcaster(Dimension::Overworld),
                            players,
                            positions,
                            data_root.clone(),
                            WORLD_SEED,
                        );
                        session = session.with_dimensions(dimensions).with_world_rules(rules);
                        if let Some(drops) = block_drops {
                            session = session.with_block_drops(drops);
                        }
                        if let Err(error) = session.run() {
                            eprintln!("conexión {peer:?} terminada con error: {error:?}");
                        }
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
                Err(error) => {
                    eprintln!("no se pudo aceptar una conexión: {error}");
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
            }
        }

        // Salida limpia: el mundo queda escrito antes de terminar.
        for (dimension, world, _) in dimensions.each() {
            let mut guard = world.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Err(error) = guard.save_unsaved_chunks() {
                eprintln!("no se pudieron guardar los chunks de {} al salir: {error}", dimension.key());
            }
            let text = world_file::render(&guard);
            if let Err(error) = dimension_worlds::write_rendered(world_path, dimension, &text) {
                eprintln!("no se pudo guardar {} al salir: {error}", dimension.key());
            }
        }
        println!("guardado; saliendo");
        std::process::exit(0);
    });
    Ok(())
}
