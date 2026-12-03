use std::collections::{BTreeMap, BTreeSet};
use std::io::BufRead;
use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use mc_commands::domain::gamerules::GameRules;
use mc_commands::domain::text::Text;
use mc_network::adapters::access_json::JsonAccessStore;
use mc_network::adapters::data_pack::{game_data_dir_for, load_catalog};
use mc_network::adapters::json::StdJsonEncoder;
use mc_network::adapters::local_chat::LocalChat;
use mc_network::adapters::offline_profiles::OfflineProfiles;
use mc_network::adapters::anvil;
use mc_network::adapters::level_dat::{self, LevelInfo};
use mc_network::adapters::player_positions::PlayerPositions;
use mc_network::adapters::players::InMemoryPlayers;
use mc_network::adapters::static_status::StaticStatus;
use mc_network::adapters::tcp::TcpTransport;
use mc_network::adapters::{atomic_file, dimension_worlds, query, rcon, world_file};
use mc_network::application::commands::SourceKind;
use mc_network::application::console::ConsoleHost;
use mc_network::application::dimensions::{AllDimensions, Dimensions};
use mc_network::application::hub::{PlayerOrder, ServerConfig, ServerHub, SAVE_NONE};
use mc_network::application::{block_tick, world_tick};
use mc_network::domain::dimensions::Dimension;
use mc_network::application::game_hooks::GameHooks;
use mc_network::application::gameplay::Gameplay;
use mc_network::domain::containers::block_entities::BlockEntity;
use mc_network::domain::BlockCoord;
use mc_network::application::block_entity_tick;
use mc_network::application::Session;
use mc_network::domain::block_registry::BlockRegistry;
use mc_network::domain::game_version::GameVersion;
use mc_network::domain::vanilla_chunk::WORLD_SEED;
use mc_network::domain::world_rules::{WorldBorder, WorldRules};
use mc_plugins::PluginBus;
use mc_network::domain::{Players, RegistryCatalog, ServerStatus, Version};
use mc_network::ports::PlayerRegistry;
use mc_bedrock::{BedrockGateway, GatewayConfig, NetherNetGateway};
use mc_protocol_java::{JavaCompatibility, TranslatingTransport};
mod world_layout;

mod entity_loot;
mod loot_drops;
mod server_log;
mod server_properties;

const SAVE_INTERVAL: Duration = Duration::from_secs(2);
const SAVE_POLL: Duration = Duration::from_millis(100);
const TICK_INTERVAL: Duration = Duration::from_millis(50);
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Al cerrar, cuánto se espera a que cada sesión guarde a su jugador y se vaya.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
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

/// `server-icon.png` como `data:image/png;base64,...` para la lista de servidores.
fn favicon(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("data:image/png;base64,");
    for chunk in bytes.chunks(3) {
        let triple = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(ALPHABET[((triple >> (18 - 6 * index)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    Some(out)
}

/// Escribe las tres dimensiones (chunks en sus regiones y ediciones en su texto) y las
/// reglas de juego, que viven en el overworld. Falso si algo falló. Los chunks se
/// comprimen y escriben sin el mundo bloqueado.
fn save_world(
    dimensions: &Dimensions<LocalChat>,
    world_path: &Path,
    rules_path: &Path,
    level: &LevelInfo,
    gameplay: &Gameplay,
    only_if_dirty: bool,
) -> bool {
    // El guardado automático y `/save-all` pueden coincidir. No deben leer y
    // reemplazar por separado el mismo .mca con dos lotes de cambios distintos.
    static SAVING: Mutex<()> = Mutex::new(());
    let _saving = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut ok = true;
    let mut overworld_clock = None;
    for (dimension, world, _) in dimensions.each() {
        let (text, chunks, store, rules, clock) = {
            let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
            let dirty = guard.take_dirty();
            let text = (!only_if_dirty || dirty).then(|| world_file::render(&guard));
            let rules = (dimension == Dimension::Overworld && text.is_some()).then(|| guard.game_rules().clone());
            let clock = (dimension == Dimension::Overworld && (!only_if_dirty || dirty))
                .then(|| (guard.time(), guard.difficulty()));
            (text, guard.take_unsaved_chunks(), guard.chunk_store(), rules, clock)
        };
        overworld_clock = overworld_clock.or(clock);
        if let Some(store) = store {
            let mut failed = Vec::new();
            for (chunk, data) in &chunks {
                if let Err(error) = store.save(*chunk, data) {
                    server_log::error(&format!("no se pudo guardar el chunk {chunk:?}: {error}"));
                    failed.push(*chunk);
                }
            }
            let mut changed: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
            for &((x, z), _) in &chunks {
                changed.entry((x.div_euclid(32), z.div_euclid(32))).or_default().insert((x, z));
            }
            // Las regiones tocadas se exportan también a Anvil para el servidor oficial.
            let root = match world_path.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent,
                _ => Path::new("."),
            };
            let region_dir = dimension_worlds::region_dir(root, dimension);
            // Entidades de bloque de esta dimensión. Si cambiaron, se exportan sus regiones.
            let (entities, mut full_regions) = {
                let map = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
                let touched = !only_if_dirty || map.is_dirty();
                let entities: Vec<(BlockCoord, BlockEntity)> = if touched || !changed.is_empty() {
                    map.positions_in(dimension)
                        .into_iter()
                        .filter_map(|position| map.get(dimension, position).map(|entity| (position, entity.clone())))
                        .collect()
                } else {
                    Vec::new()
                };
                let regions = if touched {
                    anvil::regions_of(entities.iter().map(|(p, _)| (p.x.div_euclid(16), p.z.div_euclid(16))))
                } else {
                    BTreeSet::new()
                };
                (entities, regions)
            };
            if !only_if_dirty {
                match anvil::missing_exports(&region_dir) {
                    Ok(missing) => full_regions.extend(missing),
                    Err(error) => {
                        server_log::error(&format!("no se pudieron listar las regiones Anvil de {}: {error}", dimension.key()));
                        ok = false;
                    }
                }
            }
            let regions: BTreeSet<_> = changed.keys().copied().chain(full_regions.iter().copied()).collect();
            for region in regions {
                let result = if full_regions.contains(&region) {
                    anvil::export_region_with(store.as_ref(), dimension, region, &region_dir, &entities)
                } else {
                    anvil::export_changed_chunks(store.as_ref(), dimension, region, &region_dir, &entities, &changed[&region])
                };
                if let Err(error) = result {
                    server_log::error(&format!("no se pudo exportar la región {region:?} de {} a Anvil: {error}", dimension.key()));
                    if let Some(chunks) = changed.get(&region) {
                        failed.extend(chunks.iter().copied());
                    }
                    ok = false;
                }
            }
            if !failed.is_empty() {
                ok = false;
                world.lock().unwrap_or_else(PoisonError::into_inner).requeue_unsaved(&failed);
            }
        }
        if let Some(text) = text {
            if let Err(error) = dimension_worlds::write_rendered(world_path, dimension, &text) {
                server_log::error(&format!("no se pudo guardar {}: {error}", dimension.key()));
                ok = false;
            }
        }
        if let Some(rules) = rules {
            let result = if rules_path.extension().is_some_and(|ext| ext == "dat") {
                mc_network::adapters::game_rules_file::save(rules_path, &rules)
            } else {
                atomic_file::write(rules_path, &rules.to_text())
            };
            if let Err(error) = result {
                server_log::error(&format!("no se pudieron guardar las reglas de juego: {error}"));
                ok = false;
            }
        }
    }
    if let Some((time, difficulty)) = overworld_clock {
        let info = LevelInfo {
            time,
            difficulty,
            ..level.clone()
        };
        let root = match world_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        if let Err(error) = level_dat::save(root, &info) {
            server_log::error(&format!("no se pudo guardar level.dat: {error}"));
            ok = false;
        }
    }
    ok
}

struct Boot {
    properties: server_properties::ServerProperties,
    game_version: GameVersion,
    host: String,
    address: (String, u16),
    seed: i64,
    data_root: PathBuf,
    world_path: PathBuf,
    rules_path: PathBuf,
    catalog: &'static RegistryCatalog,
    gameplay: &'static Gameplay,
    block_drops: Option<&'static dyn mc_network::ports::BlockDrops>,
    entity_drops: Option<&'static dyn mc_network::ports::EntityDrops>,
    dimensions: &'static Dimensions<LocalChat>,
    world: &'static std::sync::Mutex<mc_network::domain::world_state::WorldState>,
    chat: &'static AllDimensions<'static, LocalChat>,
    rules: WorldRules,
    level_base: &'static LevelInfo,
    players: &'static InMemoryPlayers,
    positions: &'static PlayerPositions,
    hub: ServerHub,
    card: server_log::Card,
}

fn main() -> std::io::Result<()> {
    serve(boot()?)
}
include!("main/boot.rs");
include!("main/serve.rs");
