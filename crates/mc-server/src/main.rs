use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use mc_network::adapters::data_pack::load_catalog;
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
use mc_network::domain::game_version::{GAME_VERSION_NAME, PROTOCOL_VERSION};
use mc_network::domain::{Players, ServerStatus, Version};

const SAVE_INTERVAL: Duration = Duration::from_secs(2);
const TICK_INTERVAL: Duration = Duration::from_millis(50);

fn main() -> std::io::Result<()> {
    let address = "0.0.0.0:25565";
    let data_root = std::env::var("MC_DATA_DIR")
        .unwrap_or_else(|_| "../server/minecraft-26.3/data/minecraft".to_owned());
    let world_path = PathBuf::from(
        std::env::var("MC_WORLD_FILE").unwrap_or_else(|_| "world-overrides.txt".to_owned()),
    );
    let catalog = load_catalog(Path::new(&data_root))?;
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
        players: Some(Players { max: 20, online: 0 }),
        version: Some(Version {
            name: GAME_VERSION_NAME.to_owned(),
            protocol: PROTOCOL_VERSION,
        }),
        enforces_secure_chat: false,
    });
    let encoder = StdJsonEncoder;
    let profiles = OfflineProfiles;
    println!(
        "escuchando en {address} ({} registros sincronizados, {} grupos de tags)",
        catalog.registries.len(),
        catalog.tags.len()
    );
    println!("cambios del mundo en {}", world_path.display());
    println!("reloj del mundo a 20 ticks por segundo");

    thread::scope(|scope| {
        let world = &world;
        let chat = &chat;
        let players = &players;
        let positions = &positions;
        let world_path = &world_path;
        scope.spawn(move || {
            let encoder = StdJsonEncoder;
            loop {
                thread::sleep(TICK_INTERVAL);
                let events = world
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .step_drops(Instant::now());
                world_tick::publish_drop_events(chat, &encoder, &events);
            }
        });
        scope.spawn(move || loop {
            thread::sleep(SAVE_INTERVAL);
            let mut guard = world
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.take_dirty() {
                if let Err(error) = world_file::save(world_path, guard.overrides()) {
                    eprintln!("no se pudo guardar el mundo: {error}");
                }
            }
        });

        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let status = &status;
                    let encoder = &encoder;
                    let profiles = &profiles;
                    let catalog = &catalog;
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
                            transport, status, encoder, profiles, catalog, world, chat, players,
                            positions,
                        );
                        if let Err(error) = session.run() {
                            eprintln!("conexión {peer:?} terminada con error: {error:?}");
                        }
                    });
                }
                Err(error) => eprintln!("no se pudo aceptar una conexión: {error}"),
            }
        }
    });
    Ok(())
}
