use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Mutex;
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
use mc_network::adapters::world_file;
use mc_network::application::world_tick;
use mc_network::application::Session;
use mc_network::domain::game_version::GameVersion;
use mc_network::domain::vanilla_chunk::WORLD_SEED;
use mc_network::domain::{Players, ServerStatus, Version};

mod loot_drops;
mod server_properties;

const SAVE_INTERVAL: Duration = Duration::from_secs(2);
const TICK_INTERVAL: Duration = Duration::from_millis(50);
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(50);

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
    let world = Mutex::new(world_file::load(&world_path)?);
    let chat = LocalChat::default();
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
        let world = &world;
        let chat = &chat;
        let players = &players;
        let positions = &positions;
        let world_path = &world_path;
        scope.spawn(move || {
            let encoder = StdJsonEncoder;
            while !shutdown::requested() {
                thread::sleep(TICK_INTERVAL);
                let events = world
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .step_drops(Instant::now());
                world_tick::publish_drop_events(chat, &encoder, &events);
                world_tick::step_primed_with_drops(world, players, chat, &encoder, block_drops);
                world_tick::tick_falling(world, players, chat, &encoder);
                world_tick::tick_fluids(world, chat, &encoder);
                world_tick::tick_neighbor_updates(world, players, chat, &encoder);
                world_tick::tick_clock(world, chat, &encoder);
                world_tick::tick_weather(world, chat, &encoder);
                world_tick::tick_mobs(world, players, chat, &encoder);
            }
        });
        scope.spawn(move || {
            while !shutdown::requested() {
                thread::sleep(SAVE_INTERVAL);
                let mut guard = world
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if guard.take_dirty() {
                    if let Err(error) = world_file::save(world_path, &guard) {
                        eprintln!("no se pudo guardar el mundo: {error}");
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
                            world,
                            chat,
                            players,
                            positions,
                            data_root.clone(),
                            WORLD_SEED,
                        );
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
        {
            let guard = world
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Err(error) = world_file::save(world_path, &guard) {
                eprintln!("no se pudo guardar el mundo al salir: {error}");
            }
        }
        println!("guardado; saliendo");
        std::process::exit(0);
    });
    Ok(())
}
