//! Estado compartido del servidor multijugador (`MinecraftServer` + `PlayerList` de
//! vanilla, en lo que toca a esta fase): configuración, listas de acceso, marcadores,
//! barras de jefe, quién está conectado y cómo mandarle órdenes, y las señales de
//! guardado y cierre. Lo comparten todas las sesiones, la consola, RCON y Query.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use mc_commands::domain::access::{AccessLists, NameAndId, DEFAULT_OP_LEVEL};
use mc_commands::domain::bossbar::BossBars;
use mc_commands::domain::scoreboard::Scoreboard;
use mc_commands::domain::text::Text;

use crate::domain::block_registry::BlockRegistry;
use crate::domain::Uuid;
use crate::ports::server_admin::{AccessStore, CommandHooks, NoHooks};

/// Ajustes del servidor que los comandos y el login necesitan (`server.properties`).
#[derive(Debug, Clone, PartialEq)]
pub struct ServerConfig {
    pub motd: String,
    pub max_players: i32,
    pub seed: i64,
    /// Nivel de permiso de `/op` (`op-permission-level`).
    pub op_permission_level: u8,
    /// Al activar la lista blanca se expulsa a quien no esté (`enforce-whitelist`).
    pub enforce_whitelist: bool,
    /// La lista de servidores no enseña quién está dentro (`hide-online-players`).
    pub hide_online_players: bool,
    /// Los comandos de la consola se anuncian a los operadores.
    pub broadcast_console_to_ops: bool,
    pub broadcast_rcon_to_ops: bool,
    /// Distancia en bloques del origen donde solo los operadores construyen.
    pub spawn_protection: i32,
    /// Anti-trampas de movimiento (`player-movement-check` también es regla de juego).
    pub movement_check: bool,
    /// Marca de `minecraft:brand`. "vanilla" solo si `server.properties` tiene vanilla=true.
    pub brand: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            motd: "A Minecraft Server".to_owned(),
            max_players: 20,
            seed: 0,
            op_permission_level: DEFAULT_OP_LEVEL,
            enforce_whitelist: false,
            hide_online_players: false,
            broadcast_console_to_ops: true,
            broadcast_rcon_to_ops: true,
            spawn_protection: 16,
            movement_check: true,
            brand: "vanilla".to_owned(),
        }
    }
}

/// Algo que una sesión tiene que hacer por orden de otra (o de la consola).
#[derive(Debug, Clone)]
pub enum PlayerOrder {
    Kick(Text),
    SetGameMode(u8),
    Teleport {
        x: f64,
        y: f64,
        z: f64,
        yaw: f32,
        pitch: f32,
    },
    Give {
        item_id: i32,
        count: i32,
    },
    /// Quita hasta `max` objetos (`None` = todo, `Some(0)` = solo contar) y responde cuántos.
    Clear {
        item: Option<i32>,
        max: Option<i32>,
        reply: SyncSender<i32>,
    },
    Kill,
    /// Su nivel de permiso cambió: reenviar el árbol de comandos.
    RefreshPermissions,
    /// Un mensaje de sistema solo para él.
    Message(Text),
    /// `/effect give`: efecto por id de registro, tics (-1 infinito), nivel y partículas.
    EffectGive {
        effect: i32,
        ticks: i32,
        amplifier: i32,
        particles: bool,
    },
    /// `/effect clear`: uno o todos.
    EffectClear {
        effect: Option<i32>,
    },
    /// `/xp add|set`, en puntos o en niveles.
    Experience {
        amount: i32,
        levels: bool,
        set: bool,
    },
    /// `/enchant` sobre la pila de la mano (nombre completo del encantamiento).
    Enchant {
        enchantment: String,
        level: i32,
    },
}

/// Lo que se sabe de un jugador conectado, más allá de su posición.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerInfo {
    pub entity_id: i32,
    pub uuid: Uuid,
    pub name: String,
    pub game_mode: u8,
    /// Latencia en ms medida con el keepalive.
    pub latency: i32,
    pub address: Option<String>,
    /// Id de su cola de difusión, para mandarle paquetes solo a él.
    pub subscription: u64,
    /// Nivel de experiencia y puntos dentro del nivel (`/xp query`), al día con lo que
    /// la sesión le manda al cliente.
    pub xp_level: i32,
    pub xp_points: i32,
}

struct PlayerLink {
    info: PlayerInfo,
    orders: Sender<PlayerOrder>,
}

/// Peticiones de guardado: `/save-all` y `/save-all flush`.
pub const SAVE_NONE: u8 = 0;
pub const SAVE_REQUESTED: u8 = 1;
pub const SAVE_FLUSH: u8 = 2;

pub struct ServerHub {
    pub config: ServerConfig,
    whitelist_enabled: AtomicBool,
    default_game_mode: AtomicU8,
    access: Mutex<AccessLists>,
    access_store: Option<Box<dyn AccessStore>>,
    scoreboard: Mutex<Scoreboard>,
    bossbars: Mutex<BossBars>,
    players: Mutex<HashMap<i32, PlayerLink>>,
    saving_disabled: AtomicBool,
    save_request: AtomicU8,
    stop_requested: AtomicBool,
    blocks: Option<Arc<BlockRegistry>>,
    hooks: RwLock<Arc<dyn CommandHooks>>,
    /// Guardado inmediato para `/save-all` (lo pone `mc-server`).
    saver: RwLock<Option<Saver>>,
}

/// Guarda el mundo ya; `true` si se pudo. El argumento es `flush`.
pub type Saver = Box<dyn Fn(bool) -> bool + Send + Sync>;

pub fn uuid_value(uuid: Uuid) -> u128 {
    u128::from_be_bytes(uuid.to_be_bytes())
}

/// Segundos Unix de ahora.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

impl ServerHub {
    pub fn new(config: ServerConfig) -> Self {
        Self {
            config,
            whitelist_enabled: AtomicBool::new(false),
            default_game_mode: AtomicU8::new(0),
            access: Mutex::new(AccessLists::default()),
            access_store: None,
            scoreboard: Mutex::new(Scoreboard::default()),
            bossbars: Mutex::new(BossBars::default()),
            players: Mutex::new(HashMap::new()),
            saving_disabled: AtomicBool::new(false),
            save_request: AtomicU8::new(SAVE_NONE),
            stop_requested: AtomicBool::new(false),
            blocks: None,
            hooks: RwLock::new(Arc::new(NoHooks)),
            saver: RwLock::new(None),
        }
    }

    /// Carga y guarda las listas de acceso en `store`.
    pub fn with_access_store(mut self, store: Box<dyn AccessStore>) -> Self {
        *self.access.lock().unwrap_or_else(PoisonError::into_inner) = store.load();
        self.access_store = Some(store);
        self
    }

    pub fn with_whitelist(self, enabled: bool) -> Self {
        self.whitelist_enabled.store(enabled, Ordering::SeqCst);
        self
    }

    pub fn with_default_game_mode(self, mode: u8) -> Self {
        self.default_game_mode.store(mode.min(3), Ordering::SeqCst);
        self
    }

    /// Registro de bloques para `/setblock`, `/fill` y `/clone`.
    pub fn with_blocks(mut self, blocks: Arc<BlockRegistry>) -> Self {
        self.blocks = Some(blocks);
        self
    }

    pub fn blocks(&self) -> Option<&BlockRegistry> {
        self.blocks.as_deref()
    }

    /// Los sistemas de efectos, experiencia, encantamientos o criaturas se enchufan aquí.
    pub fn set_hooks(&self, hooks: Arc<dyn CommandHooks>) {
        *self.hooks.write().unwrap_or_else(PoisonError::into_inner) = hooks;
    }

    pub fn hooks(&self) -> Arc<dyn CommandHooks> {
        Arc::clone(&self.hooks.read().unwrap_or_else(PoisonError::into_inner))
    }

    // ---------------------------------------------------------------- jugadores

    /// Da de alta a un jugador que entra; devuelve su buzón de órdenes.
    pub fn join(&self, info: PlayerInfo) -> Receiver<PlayerOrder> {
        let (sender, receiver) = channel();
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                info.entity_id,
                PlayerLink {
                    info,
                    orders: sender,
                },
            );
        receiver
    }

    /// La conexión cambió de difusor (viajó a otra dimensión): apunta su id nuevo.
    pub fn set_subscription(&self, entity_id: i32, subscription: u64) {
        if let Some(link) = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&entity_id)
        {
            link.info.subscription = subscription;
        }
    }

    pub fn leave(&self, entity_id: i32) {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&entity_id);
    }

    pub fn players(&self) -> Vec<PlayerInfo> {
        let mut players: Vec<PlayerInfo> = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|link| link.info.clone())
            .collect();
        players.sort_by_key(|player| player.entity_id);
        players
    }

    pub fn player(&self, entity_id: i32) -> Option<PlayerInfo> {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&entity_id)
            .map(|link| link.info.clone())
    }

    pub fn player_by_name(&self, name: &str) -> Option<PlayerInfo> {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .find(|link| link.info.name.eq_ignore_ascii_case(name))
            .map(|link| link.info.clone())
    }

    pub fn update_player(&self, entity_id: i32, edit: impl FnOnce(&mut PlayerInfo)) {
        if let Some(link) = self
            .players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&entity_id)
        {
            edit(&mut link.info);
        }
    }

    /// Manda una orden a la sesión de un jugador. Falso si ya no está.
    pub fn order(&self, entity_id: i32, order: PlayerOrder) -> bool {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&entity_id)
            .is_some_and(|link| link.orders.send(order).is_ok())
    }

    // ---------------------------------------------------------------- permisos

    pub fn access(&self) -> MutexGuard<'_, AccessLists> {
        self.access.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Escribe las listas de acceso, si hay dónde.
    pub fn save_access(&self) {
        if let Some(store) = &self.access_store {
            let lists = self.access().clone();
            store.save(&lists);
        }
    }

    /// Vuelve a leer las listas del disco (`/whitelist reload`).
    pub fn reload_access(&self) {
        if let Some(store) = &self.access_store {
            *self.access() = store.load();
        }
    }

    pub fn permission_level(&self, uuid: Uuid) -> u8 {
        self.access().permission_level(uuid_value(uuid))
    }

    pub fn is_op(&self, uuid: Uuid) -> bool {
        self.permission_level(uuid) > 0
    }

    pub fn whitelist_enabled(&self) -> bool {
        self.whitelist_enabled.load(Ordering::SeqCst)
    }

    pub fn set_whitelist_enabled(&self, enabled: bool) {
        self.whitelist_enabled.store(enabled, Ordering::SeqCst);
    }

    /// `PlayerList.canPlayerLogin`: bloqueo, lista blanca, bloqueo de IP y servidor lleno.
    pub fn check_login(
        &self,
        uuid: Uuid,
        name: &str,
        address: Option<&str>,
        online: usize,
    ) -> Result<(), Box<Text>> {
        let now = unix_now();
        let id = uuid_value(uuid);
        let mut access = self.access();
        if let Some(ban) = access.player_ban(id, now) {
            return Err(Box::new(ban_message(
                "multiplayer.disconnect.banned.reason",
                ban.reason.as_deref(),
                ban.expires.as_deref(),
            )));
        }
        if self.whitelist_enabled() && !access.is_whitelisted(id, name) && access.op(id).is_none() {
            return Err(Box::new(Text::key(
                "multiplayer.disconnect.not_whitelisted",
            )));
        }
        if let Some(address) = address {
            if let Some(ban) = access.ip_ban(address, now) {
                return Err(Box::new(ban_message(
                    "multiplayer.disconnect.banned_ip.reason",
                    ban.reason.as_deref(),
                    ban.expires.as_deref(),
                )));
            }
        }
        let bypass = access
            .op(id)
            .is_some_and(|entry| entry.bypasses_player_limit);
        if online >= self.config.max_players.max(0) as usize && !bypass {
            return Err(Box::new(Text::key("multiplayer.disconnect.server_full")));
        }
        Ok(())
    }

    /// Hace operador a alguien con el nivel por defecto. Falso si ya lo era.
    pub fn op(&self, user: NameAndId) -> bool {
        let added = self.access().add_op(user, self.config.op_permission_level);
        if added {
            self.save_access();
        }
        added
    }

    pub fn default_game_mode(&self) -> u8 {
        self.default_game_mode.load(Ordering::SeqCst)
    }

    pub fn set_default_game_mode(&self, mode: u8) {
        self.default_game_mode.store(mode.min(3), Ordering::SeqCst);
    }

    // ---------------------------------------------------------------- marcadores

    pub fn scoreboard(&self) -> MutexGuard<'_, Scoreboard> {
        self.scoreboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn bossbars(&self) -> MutexGuard<'_, BossBars> {
        self.bossbars.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // ---------------------------------------------------------------- guardado y cierre

    pub fn saving_disabled(&self) -> bool {
        self.saving_disabled.load(Ordering::SeqCst)
    }

    /// `/save-off` y `/save-on`. Devuelve el valor anterior.
    pub fn set_saving_disabled(&self, disabled: bool) -> bool {
        self.saving_disabled.swap(disabled, Ordering::SeqCst)
    }

    /// `/save-all`: el bucle de guardado escribe en cuanto lo vea.
    pub fn request_save(&self, flush: bool) {
        let level = if flush { SAVE_FLUSH } else { SAVE_REQUESTED };
        self.save_request.fetch_max(level, Ordering::SeqCst);
    }

    pub fn set_saver(&self, saver: Saver) {
        *self.saver.write().unwrap_or_else(PoisonError::into_inner) = Some(saver);
    }

    /// `/save-all`: guarda ya si hay guardador; si no, lo pide al bucle de guardado.
    pub fn save_now(&self, flush: bool) -> bool {
        let saver = self.saver.read().unwrap_or_else(PoisonError::into_inner);
        match saver.as_ref() {
            Some(save) => save(flush),
            None => {
                self.request_save(flush);
                true
            }
        }
    }

    /// Recoge una petición de guardado pendiente.
    pub fn take_save_request(&self) -> u8 {
        self.save_request.swap(SAVE_NONE, Ordering::SeqCst)
    }

    pub fn request_stop(&self) {
        self.stop_requested.store(true, Ordering::SeqCst);
    }

    pub fn stop_requested(&self) -> bool {
        self.stop_requested.load(Ordering::SeqCst)
    }
}

fn ban_message(key: &str, reason: Option<&str>, expires: Option<&str>) -> Text {
    let reason = match reason {
        Some(reason) => Text::literal(reason),
        None => Text::key("multiplayer.disconnect.banned.reason.default"),
    };
    let mut message = Text::translatable(key, vec![reason]);
    if let Some(expires) = expires {
        message = message.append(Text::translatable(
            "multiplayer.disconnect.banned.expiration",
            vec![Text::literal(expires)],
        ));
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_commands::domain::access::{format_date, BanEntry};

    fn info(entity_id: i32, name: &str) -> PlayerInfo {
        PlayerInfo {
            entity_id,
            uuid: Uuid::from_u128(entity_id as u128),
            name: name.to_owned(),
            game_mode: 0,
            latency: 0,
            address: None,
            subscription: entity_id as u64,
            xp_level: 0,
            xp_points: 0,
        }
    }

    #[test]
    fn orders_reach_the_player_inbox() {
        let hub = ServerHub::new(ServerConfig::default());
        let inbox = hub.join(info(1, "Steve"));
        assert!(hub.order(1, PlayerOrder::Kill));
        assert!(matches!(inbox.try_recv(), Ok(PlayerOrder::Kill)));
        assert_eq!(hub.player_by_name("steve").map(|p| p.entity_id), Some(1));
        hub.leave(1);
        assert!(!hub.order(1, PlayerOrder::Kill));
    }

    #[test]
    fn login_checks_follow_vanilla_order() {
        let hub = ServerHub::new(ServerConfig {
            max_players: 1,
            ..ServerConfig::default()
        });
        let steve = Uuid::from_u128(5);
        assert!(hub.check_login(steve, "Steve", None, 0).is_ok());
        assert_eq!(
            hub.check_login(steve, "Steve", None, 1),
            Err(Box::new(Text::key("multiplayer.disconnect.server_full")))
        );
        hub.set_whitelist_enabled(true);
        assert_eq!(
            hub.check_login(steve, "Steve", None, 0),
            Err(Box::new(Text::key(
                "multiplayer.disconnect.not_whitelisted"
            )))
        );
        hub.access().ban_player(BanEntry {
            target: NameAndId {
                uuid: 5,
                name: "Steve".to_owned(),
            },
            created: format_date(0),
            source: "Server".to_owned(),
            expires: None,
            reason: Some("griefing".to_owned()),
        });
        let error = hub.check_login(steve, "Steve", None, 0).unwrap_err();
        assert_eq!(
            error.plain(),
            "You are banned from this server.\nReason: griefing"
        );
    }

    #[test]
    fn save_requests_keep_the_strongest() {
        let hub = ServerHub::new(ServerConfig::default());
        hub.request_save(false);
        hub.request_save(true);
        hub.request_save(false);
        assert_eq!(hub.take_save_request(), SAVE_FLUSH);
        assert_eq!(hub.take_save_request(), SAVE_NONE);
    }
}
