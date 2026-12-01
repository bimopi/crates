use std::collections::{BTreeMap, BTreeSet};
use std::io::BufRead;
mod world_layout;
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
            // Las entidades de bloque son de la overworld; si cambiaron, se exportan sus regiones.
            let (entities, mut full_regions) = if dimension == Dimension::Overworld {
                let map = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
                let touched = !only_if_dirty || map.is_dirty();
                let entities: Vec<(BlockCoord, BlockEntity)> = if touched || !changed.is_empty() {
                    map.positions()
                        .into_iter()
                        .filter_map(|position| map.get(position).map(|entity| (position, entity.clone())))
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
            } else {
                (Vec::new(), BTreeSet::new())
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

fn main() -> std::io::Result<()> {
    if let Some(path) = server_log::init(Path::new("logs")) {
        println!("registro en {}", path.display());
    }
    let properties =
        server_properties::ServerProperties::load(&PathBuf::from("server.properties"))?;
    properties.validate_compatibility_options()?;
    if properties.online_mode {
        server_log::warn(
            "online-mode=true todavía no está disponible (no hay sesión de Mojang): el servidor sigue en modo offline",
        );
    }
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
    let host = if properties.server_ip.is_empty() {
        "0.0.0.0".to_owned()
    } else {
        properties.server_ip.clone()
    };
    let address = (host.clone(), properties.server_port);
    let data_root = match game_data_dir_for(game_version.name) {
        Some(dir) => dir,
        None => {
            server_log::error(
                "No encuentro los datos del juego. Define MC_DATA_DIR con la carpeta \
                 `data/minecraft` de tu copia, o ponla en `data/minecraft` junto al proyecto.",
            );
            std::process::exit(1);
        }
    };
    server_log::info(&format!("datos del juego en {}", data_root.display()));
    let seed = properties.seed(WORLD_SEED);
    let explicit_world = std::env::var_os("MC_WORLD_FILE").map(PathBuf::from);
    let world_root = if let Some(path) = &explicit_world {
        path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf()
    } else {
        PathBuf::from(&properties.level_name)
    };
    if world_root.as_os_str().is_empty() {
        return Err(std::io::Error::other("level-name no puede estar vacío"));
    }
    if explicit_world.is_some()
        && !world_root.join("dimensions/minecraft").try_exists()?
        && ["region", "DIM-1", "DIM1"].iter().any(|name| world_root.join(name).exists())
    {
        return Err(std::io::Error::other("MC_WORLD_FILE apunta al diseño antiguo; desactívalo para migrar el guardado predeterminado"));
    }
    world_layout::prepare(&world_root, explicit_world.is_none().then_some(Path::new(".")))?;
    let _world_lock = world_layout::lock(&world_root)?;
    level_dat::ensure_world_gen_settings(&world_root, seed)?;
    let world_path = explicit_world.unwrap_or_else(|| world_root.join("world-overrides.txt"));
    let rules_path = std::env::var_os("MC_GAMERULES_FILE").map_or_else(
        || world_root.join("data/minecraft/game_rules.dat"), PathBuf::from,
    );
    // Vive lo que el proceso: lo comparten las sesiones Java y la puerta Bedrock.
    let catalog: &'static RegistryCatalog = Box::leak(Box::new(load_catalog(&data_root)?));
    // Botín de bloques de vanilla. Si el data pack no lo trae, cada bloque suelta su objeto.
    let block_drops = match loot_drops::LootBlockDrops::load(&data_root) {
        Ok((drops, summary)) => {
            server_log::info(&format!(
                "tablas de botín: {} ({} estados de bloque)",
                summary.tables, summary.block_states
            ));
            for error in &summary.errors {
                server_log::warn(&format!("tabla de botín ignorada: {error}"));
            }
            Some(std::sync::Arc::new(drops))
        }
        Err(error) => {
            server_log::warn(&format!("sin tablas de botín ({error}); cada bloque suelta su propio objeto"));
            None
        }
    };
    // Fase 6: recetas, encantamientos, logros y entidades de bloque (cofres, hornos...).
    let block_entities_path = std::env::var_os("MC_BLOCK_ENTITIES_FILE").map_or_else(
        || world_root.join("data/crate/block-entities.txt"), PathBuf::from,
    );
    let progress_dir = std::env::var_os("MC_PROGRESS_DIR").map_or_else(
        || world_root.join("players/data"), PathBuf::from,
    );
    let mut gameplay = Gameplay::load(&data_root, catalog, Some(block_entities_path), Some(progress_dir));
    if let Some(drops) = &block_drops {
        gameplay = gameplay.with_chest_loot(Box::new(loot_drops::ChestLoot(drops.clone())));
    }
    server_log::info(&format!(
        "recetas: {}, encantamientos: {}, logros: {}, entidades de bloque: {}",
        gameplay.recipes.len(),
        gameplay.enchantments.defs.len(),
        gameplay.advancements.len(),
        gameplay
            .block_entities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    ));
    for error in &gameplay.errors {
        server_log::warn(&format!("dato ignorado: {error}"));
    }
    // Vive lo que el proceso: el guardado de `/save-all` también escribe sus entidades.
    let gameplay: &'static Gameplay = Box::leak(Box::new(gameplay));
    let block_drops_leaked: Option<&'static loot_drops::LootBlockDrops> = block_drops.map(|drops| {
        let leaked: &'static Arc<loot_drops::LootBlockDrops> = Box::leak(Box::new(drops));
        &**leaked
    });
    let entity_drops: Option<&'static dyn mc_network::ports::EntityDrops> =
        block_drops_leaked.map(|drops| drops as &dyn mc_network::ports::EntityDrops);
    let block_drops: Option<&'static dyn mc_network::ports::BlockDrops> =
        block_drops_leaked.map(|drops| drops as &dyn mc_network::ports::BlockDrops);
    let blocks = match BlockRegistry::load(&data_root.join("blocks.json")) {
        Ok(blocks) => Some(Arc::new(blocks)),
        Err(error) => {
            server_log::warn(&format!("sin registro de bloques ({error}): /setblock, /fill y /clone no funcionarán"));
            None
        }
    };
    // Un mundo y un difusor por dimensión: overworld, Nether y End.
    let mut loaded = dimension_worlds::load_all_with_regions(&world_path)?;
    // `level.dat` manda sobre la hora: lo guarda también el servidor oficial al cerrar.
    if let Some(info) = level_dat::load(&world_root)? {
        let (difficulty, weather) = (loaded[0].difficulty(), loaded[0].weather());
        loaded[0].restore_settings(info.time, difficulty, weather);
    }
    // Entidades de bloque de la overworld guardadas en los `.mca`: se añaden las que el
    // texto `block-entities.txt` no tenga, sin pisar lo que Crate ya conoce.
    let imported_entities = anvil::import_block_entities(&dimension_worlds::region_dir(&world_root, Dimension::Overworld))?;
    if !imported_entities.is_empty() {
        let mut map = gameplay.block_entities.lock().unwrap_or_else(PoisonError::into_inner);
        let mut added = 0;
        for (position, entity) in imported_entities {
            if map.get(position).is_none() {
                map.insert(position, entity);
                added += 1;
            }
        }
        if added > 0 {
            map.mark_dirty();
            println!("overworld: {added} entidades de bloque importadas de Anvil (.mca)");
        }
    }
    let stored_rules = if rules_path.extension().is_some_and(|ext| ext == "dat") {
        match mc_network::adapters::game_rules_file::load(&rules_path) {
            Ok(rules) => Some(rules),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::read_to_string(world_root.join("data/crate/world-gamerules.txt")) {
                    Ok(text) => Some(GameRules::from_text(&text)),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        }
    } else {
        match std::fs::read_to_string(&rules_path) {
            Ok(text) => Some(GameRules::from_text(&text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        }
    };
    for world in &mut loaded {
        if let Some(rules) = &stored_rules {
            world.restore_game_rules(rules.clone());
        }
        // Como `forceDifficulty`: manda la dificultad de server.properties.
        world.set_difficulty(properties.difficulty_id());
    }
    // Los mundos viven lo que el proceso: así el guardado de `/save-all` puede verlos.
    let dimensions: &'static Dimensions<LocalChat> = Box::leak(Box::new(Dimensions::new(
        loaded,
        [LocalChat::default(), LocalChat::default(), LocalChat::default()],
    )));
    let world = dimensions.world(Dimension::Overworld);
    // La consola y RCON hablan con todos los jugadores, estén en la dimensión que estén.
    let chat: &'static AllDimensions<'static, LocalChat> = Box::leak(Box::new(AllDimensions(dimensions)));
    // Borde, protección del spawn y distancia de simulación de `server.properties`.
    let rules = WorldRules {
        border: WorldBorder::with_max_world_size(properties.max_world_size),
        spawn_protection: properties.spawn_protection,
        simulation_distance: properties.simulation_distance,
        view_distance: properties.view_distance,
        ..WorldRules::default()
    };
    let level_base: &'static LevelInfo = Box::leak(Box::new(LevelInfo {
        level_name: properties.level_name.clone(),
        game_type: match properties.gamemode.as_str() {
            "creative" => 1,
            "adventure" => 2,
            "spectator" => 3,
            _ => 0,
        },
        difficulty: 0,
        time: 0,
        spawn: (0, mc_network::domain::terrain::spawn_height(), 0),
    }));
    let players: &'static InMemoryPlayers = Box::leak(Box::new(InMemoryPlayers::default()));
    let (players_dir, legacy_players) = if let Some(path) = std::env::var_os("MC_PLAYERS_FILE") {
        let path = PathBuf::from(path);
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
        (dir, Some(path))
    } else {
        world_layout::migrate_player_positions(&world_root, Path::new("players.txt"))?;
        (world_root.join("players/data"), Some(world_root.join("players/data/players.txt")))
    };
    let positions: &'static PlayerPositions =
        Box::leak(Box::new(PlayerPositions::new(players_dir, legacy_players)?));
    let mut hub = ServerHub::new(ServerConfig {
        motd: properties.motd.clone(),
        max_players: properties.max_players,
        seed,
        op_permission_level: properties.op_permission_level,
        enforce_whitelist: properties.enforce_whitelist,
        hide_online_players: properties.hide_online_players,
        broadcast_console_to_ops: properties.broadcast_console_to_ops,
        broadcast_rcon_to_ops: properties.broadcast_rcon_to_ops,
        spawn_protection: properties.spawn_protection,
        movement_check: properties.player_movement_check,
        brand: properties.server_brand(),
    })
    .with_access_store(Box::new(JsonAccessStore::new(".")))
    .with_whitelist(properties.white_list)
    .with_default_game_mode(properties.gamemode_id());
    if let Some(blocks) = blocks {
        hub = hub.with_blocks(blocks);
    }
    {
        let world_path = world_path.clone();
        let rules_path = rules_path.clone();
        hub.set_saver(Box::new(move |_flush| {
            let saved = save_world(dimensions, &world_path, &rules_path, level_base, gameplay, false);
            gameplay.save_block_entities();
            saved
        }));
    }
    let listener = TcpListener::bind((address.0.as_str(), address.1))?;
    // Clientes Java 26.2 y 26.1 traducidos en el transporte (fase 10).
    let java_compatibility = JavaCompatibility {
        enabled: properties.enable_java_compatibility,
    };
    if java_compatibility.enabled {
        server_log::info(&format!("compatibilidad Java: se traducen clientes 26.2 y 26.1 a {}", game_version.name));
    }
    let status: &'static StaticStatus = Box::leak(Box::new(StaticStatus::new(ServerStatus {
        description: properties.motd.clone(),
        favicon: favicon(Path::new("server-icon.png")),
        players: Some(Players {
            max: properties.max_players,
            online: 0,
            sample: Vec::new(),
        }),
        version: Some(Version {
            name: game_version.name.to_owned(),
            protocol: game_version.protocol,
        }),
        enforces_secure_chat: false,
    })));
    let encoder: &'static StdJsonEncoder = Box::leak(Box::new(StdJsonEncoder));
    let profiles: &'static OfflineProfiles = Box::leak(Box::new(OfflineProfiles));
    server_log::info(&format!(
        "escuchando en {}:{} (Minecraft {}, {} registros sincronizados, {} grupos de tags)",
        address.0,
        address.1,
        game_version.name,
        catalog.registries.len(),
        catalog.tags.len()
    ));
    server_log::info(&format!("cambios del mundo en {}", world_path.display()));
    if !shutdown::install() {
        server_log::warn("aviso: no se pudo registrar el cierre con Ctrl+C");
    }
    // La consola: un hilo suelto lee la entrada (bloquea) y la pasa por un canal.
    let (console_tx, console_rx) = channel::<String>();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if console_tx.send(line).is_err() {
                break;
            }
        }
    });
    // Puerta Bedrock (fase 10): RakNet por UDP y NetherNet por TCP, en el mismo puerto.
    // El login de NetherNet arranca una sesión Java con el puente delante.
    let (bedrock, nethernet_config) = if properties.enable_bedrock_compatibility {
        let config = GatewayConfig::new(
            "Crate",
            properties.max_players,
            properties.bedrock_port,
            game_version.name,
        )
        .with_world(seed, properties.difficulty_id(), "world");
        // En la misma dirección que el servidor Java (`server-ip`).
        let bedrock_address = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), properties.bedrock_port))
            .ok()
            .and_then(|mut addresses| addresses.next())
            .unwrap_or_else(|| std::net::SocketAddr::from(([0, 0, 0, 0], properties.bedrock_port)));
        let udp = match BedrockGateway::bind(bedrock_address, config.clone()) {
            Ok(gateway) => {
                server_log::info(&format!(
                    "puerta Bedrock en UDP {host}:{}: acepta la conexión y el login, pero aún no traduce el mundo",
                    properties.bedrock_port
                ));
                Some(gateway)
            }
            Err(error) => {
                server_log::error(&format!("no se pudo abrir la puerta Bedrock en UDP {}: {error}", properties.bedrock_port));
                None
            }
        };
        (udp, Some((bedrock_address, config)))
    } else {
        (None, None)
    };

    // El hub vive lo que el proceso: los ganchos de comandos le mandan órdenes a las
    // sesiones desde cualquier hilo.
    let hub: &'static ServerHub = Box::leak(Box::new(hub));
    hub.set_hooks(std::sync::Arc::new(GameHooks::new(hub, &gameplay.enchantments)));
    // Sin jars en plugins/ o mods/ el bus no tiene oyentes y el tic no cruza a Java.
    let plugins: &'static PluginBus = Box::leak(Box::new(PluginBus::new()));
    server_log::info(&format!(
        "modos: vanilla={} paper={} fabric={} (marca \"{}\")",
        properties.vanilla, properties.paper, properties.fabric, hub.config.brand
    ));
    if !properties.vanilla && !properties.paper && !properties.fabric {
        server_log::info("vanilla, paper y fabric están en false: el mundo sigue y la marca no dice vanilla");
    }
    let plugin_report = mc_plugins::scan_dirs(
        Path::new("plugins"),
        Path::new("mods"),
        properties.paper,
        properties.fabric,
    );
    for line in plugin_report.lines() {
        server_log::info(&line);
    }
    if plugin_report.accepted().next().is_some() {
        server_log::warn(
            "hay jars compatibles, pero la fachada Java (paper-api y Fabric API sin Mixin) todavía no arranca una JVM: el bus de Rust sí está activo",
        );
    }
    // Arranca la sesión Java de cada jugador Bedrock con el puente delante. `mc-server`
    // es quien tiene el mundo, el difusor y los registros; `mc-bedrock` solo traduce.
    let session_data_root = data_root.clone();
    let factory: mc_bedrock::BedrockSessionFactory = std::sync::Arc::new(move |bridge, _peer| {
        let mut session = Session::new(
            bridge,
            status,
            encoder,
            profiles,
            catalog,
            game_version,
            dimensions.world(Dimension::Overworld),
            dimensions.broadcaster(Dimension::Overworld),
            players,
            positions,
            session_data_root.clone(),
            seed,
        )
        .with_hub(hub)
        .with_dimensions(dimensions)
        .with_world_rules(rules)
        .with_events(plugins);
        if let Some(drops) = block_drops {
            session = session.with_block_drops(drops);
        }
        session = session.with_gameplay(gameplay);
        if let Err(error) = session.run() {
            server_log::warn(&format!("sesión Bedrock terminada: {error:?}"));
        }
    });
    let stopping = || shutdown::requested() || hub.stop_requested();
    let nethernet = nethernet_config.map(|(address, config)| {
        NetherNetGateway::new(address, config, std::sync::Arc::clone(&factory))
    });
    thread::scope(|scope| {
        if let Some(mut gateway) = bedrock {
            scope.spawn(move || {
                if let Err(error) = gateway.run(stopping) {
                    server_log::error(&format!("la puerta Bedrock se cerró: {error}"));
                }
            });
        }
        if let Some(nethernet) = nethernet {
            scope.spawn(move || nethernet.run(stopping, server_log::info));
        }
        let world_path = &world_path;
        let rules_path = &rules_path;
        let stopping = &stopping;
        scope.spawn(move || {
            // Reloj por fecha límite: el trabajo del tic no se suma a la espera, así que el
            // mundo va a 20 tics por segundo de verdad (antes 50 ms + lo que tardara el tic).
            let mut next_tick = Instant::now() + TICK_INTERVAL;
            while !stopping() {
                for error in plugins.drain() {
                    server_log::warn(&format!("plugin: {error}"));
                }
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
                        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
                        guard.set_simulation_area(&around, rules.simulation_distance);
                        guard.step_drops(Instant::now())
                    };
                    world_tick::publish_drop_events(chat, encoder, &events);
                    world_tick::step_primed_with_drops(world, players, chat, encoder, block_drops);
                    world_tick::tick_falling(world, players, chat, encoder);
                    world_tick::tick_fluids(world, chat, encoder);
                    world_tick::tick_neighbor_updates_with_drops(world, players, chat, encoder, block_drops);
                    block_tick::tick_blocks_for(
                        world,
                        players,
                        &|entity_id| dimensions.player_dimension(entity_id) == dimension,
                        chat,
                        encoder,
                        block_drops,
                    );
                    // Criaturas, proyectiles, orbes y explosiones de creeper (con su botín).
                    mc_network::application::combat_tick::tick_for(
                        world,
                        players,
                        &|entity_id| dimensions.player_dimension(entity_id) == dimension,
                        chat,
                        encoder,
                        mc_network::application::combat_tick::Loot {
                            blocks: block_drops,
                            entities: entity_drops,
                        },
                    );
                    if dimension == Dimension::Overworld {
                        world_tick::tick_clock(world, chat, encoder);
                        world_tick::tick_weather(world, chat, encoder);
                        // Hornos, tolvas y compostadores: sus entidades de bloque son
                        // del overworld (ver `use_container_block`).
                        block_entity_tick::tick(world, gameplay, players, chat, encoder);
                    } else {
                        // Sin entidades de bloque fuera del overworld: los disparos de
                        // dispensadores no tienen inventario que vaciar.
                        world.lock().unwrap_or_else(PoisonError::into_inner).take_dispensed();
                    }
                }
            }
        });
        scope.spawn(move || {
            let mut last_save = Instant::now();
            while !stopping() {
                thread::sleep(SAVE_POLL);
                let request = hub.take_save_request();
                if request == SAVE_NONE && last_save.elapsed() < SAVE_INTERVAL {
                    continue;
                }
                last_save = Instant::now();
                // Memoria: el terreno que nadie puede ver se libera (lo que cambió se
                // guarda antes en su región; el resto se regenera igual).
                let snapshot = players.snapshot();
                for (dimension, world, _) in dimensions.each() {
                    let positions: Vec<(f64, f64)> = snapshot
                        .iter()
                        .filter(|player| dimensions.player_dimension(player.entity_id) == dimension)
                        .map(|player| (player.x, player.z))
                        .collect();
                    world
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .evict_far_terrain(&positions, TERRAIN_KEEP_RADIUS, TERRAIN_MIN_AGE, TERRAIN_MAX_CHUNKS);
                }
                // `/save-off` para el guardado automático; `/save-all` guarda igual.
                if hub.saving_disabled() && request == SAVE_NONE {
                    continue;
                }
                save_world(dimensions, world_path, rules_path, level_base, gameplay, request == SAVE_NONE);
                gameplay.save_block_entities();
            }
        });
        scope.spawn(move || {
            while !stopping() {
                let line = match console_rx.recv_timeout(SAVE_POLL) {
                    Ok(line) => line,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if line.trim().is_empty() {
                    continue;
                }
                server_log::write("INFO", &format!("> {line}"));
                let mut console = ConsoleHost::new(SourceKind::Console, hub, world, players, chat, encoder, catalog)
                    .with_world_broadcaster(dimensions.broadcaster(Dimension::Overworld));
                for output in console.run(&line) {
                    server_log::info(&output);
                }
            }
        });
        if properties.enable_rcon {
            if properties.rcon_password.is_empty() {
                server_log::warn("enable-rcon=true sin rcon.password: RCON no arranca");
            } else {
                match TcpListener::bind((host.as_str(), properties.rcon_port)) {
                    Ok(listener) => {
                        server_log::info(&format!("RCON en {host}:{}", properties.rcon_port));
                        let password = properties.rcon_password.clone();
                        scope.spawn(move || {
                            let execute = |line: &str| {
                                server_log::write("INFO", &format!("[rcon] > {line}"));
                                let mut console =
                                    ConsoleHost::new(SourceKind::Rcon, hub, world, players, chat, encoder, catalog)
                                        .with_world_broadcaster(dimensions.broadcaster(Dimension::Overworld));
                                console.run(line).join("\n")
                            };
                            if let Err(error) = rcon::serve(listener, &password, &execute, stopping) {
                                server_log::error(&format!("RCON se detuvo: {error}"));
                            }
                        });
                    }
                    Err(error) => server_log::error(&format!("no se pudo abrir RCON: {error}")),
                }
            }
        }
        if properties.enable_query {
            match UdpSocket::bind((host.as_str(), properties.query_port)) {
                Ok(socket) => {
                    server_log::info(&format!("Query en {host}:{}", properties.query_port));
                    let motd = properties.motd.clone();
                    let port = properties.server_port;
                    let ip = host.clone();
                    let version = game_version.name.to_owned();
                    let max_players = properties.max_players;
                    scope.spawn(move || {
                        let info = || query::QueryInfo {
                            motd: motd.clone(),
                            version: version.clone(),
                            map: "world".to_owned(),
                            players: players.snapshot().into_iter().map(|player| player.name).collect(),
                            max_players,
                            port,
                            ip: ip.clone(),
                        };
                        if let Err(error) = query::serve(socket, &info, stopping) {
                            server_log::error(&format!("Query se detuvo: {error}"));
                        }
                    });
                }
                Err(error) => server_log::error(&format!("no se pudo abrir Query: {error}")),
            }
        }

        // El bucle de aceptación no bloquea para poder mirar la señal de cierre.
        if let Err(error) = listener.set_nonblocking(true) {
            server_log::error(&format!("no se pudo poner el listener en modo no bloqueante: {error}"));
        }
        while !stopping() {
            match listener.accept() {
                Ok((stream, _)) => {
                    if let Err(error) = stream.set_nonblocking(false) {
                        server_log::error(&format!("no se pudo preparar la conexión: {error}"));
                        continue;
                    }
                    let data_root = &data_root;
                    scope.spawn(move || {
                        let peer = stream.peer_addr().ok();
                        let transport = match TcpTransport::new(stream)
                            .map(|tcp| TranslatingTransport::new(tcp, java_compatibility))
                        {
                            Ok(transport) => transport,
                            Err(error) => {
                                server_log::error(&format!("conexión {peer:?} no se pudo configurar: {error}"));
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
                            seed,
                        )
                        .with_hub(hub)
                        .with_dimensions(dimensions)
                        .with_world_rules(rules)
                        .with_events(plugins);
                        if let Some(drops) = block_drops {
                            session = session.with_block_drops(drops);
                        }
                        session = session.with_gameplay(gameplay);
                        if let Err(error) = session.run() {
                            server_log::warn(&format!("conexión {peer:?} terminada: {error:?}"));
                        }
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
                Err(error) => {
                    server_log::error(&format!("no se pudo aceptar una conexión: {error}"));
                    thread::sleep(ACCEPT_POLL_INTERVAL);
                }
            }
        }

        // Cierre que no corta un guardado: se echa a todos (cada sesión guarda a su
        // jugador al salir) y se espera a que se vayan antes de escribir el mundo.
        server_log::info("cerrando el servidor");
        hub.request_stop();
        let reason = Text::key("multiplayer.disconnect.server_shutdown");
        for player in hub.players() {
            hub.order(player.entity_id, PlayerOrder::Kick(reason.clone()));
        }
        let started = Instant::now();
        while players.count() > 0 && started.elapsed() < SHUTDOWN_GRACE {
            thread::sleep(ACCEPT_POLL_INTERVAL);
        }
        gameplay.save_block_entities();
    });

    // Salida limpia: el mundo queda escrito antes de terminar (también con `/save-off`).
    for (dimension, world, _) in dimensions.each() {
        if let Err(error) = world.lock().unwrap_or_else(PoisonError::into_inner).save_unsaved_chunks() {
            server_log::error(&format!("no se pudieron guardar los chunks de {} al salir: {error}", dimension.key()));
        }
    }
    save_world(dimensions, &world_path, &rules_path, level_base, gameplay, false);
    server_log::info("guardado; saliendo");
    Ok(())
}
