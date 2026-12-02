use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

/// `server.properties` con las claves de vanilla que este servidor usa. Las que falten
/// se añaden al final del archivo con su valor por defecto (vanilla reescribe el
/// archivo entero; aquí se respetan los comentarios y el orden del usuario).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerProperties {
    pub server_port: u16,
    /// IP en la que escuchar; vacío es todas (`0.0.0.0`), como vanilla.
    pub server_ip: String,
    pub max_players: i32,
    pub server_version: String,
    pub enable_java_compatibility: bool,
    pub enable_bedrock_compatibility: bool,
    pub motd: String,
    pub level_name: String,
    /// Semilla del mundo; vacía usa la de siempre de este servidor.
    pub level_seed: String,
    /// `survival`, `creative`, `adventure` o `spectator`.
    pub gamemode: String,
    /// `peaceful`, `easy`, `normal` o `hard`.
    pub difficulty: String,
    pub online_mode: bool,
    pub white_list: bool,
    pub enforce_whitelist: bool,
    pub op_permission_level: u8,
    /// Radio del cuadrado protegido alrededor del spawn (`spawn-protection`, vanilla 16).
    /// Cero lo desactiva.
    pub spawn_protection: i32,
    /// Distancia de simulación en chunks (`simulation-distance`, vanilla 10).
    pub simulation_distance: i32,
    /// Radio máximo del borde del mundo (`max-world-size`, vanilla 29999984).
    pub max_world_size: i32,
    pub hide_online_players: bool,
    pub enable_status: bool,
    pub enable_rcon: bool,
    pub rcon_port: u16,
    pub rcon_password: String,
    pub broadcast_rcon_to_ops: bool,
    pub broadcast_console_to_ops: bool,
    pub enable_query: bool,
    pub query_port: u16,
    pub view_distance: i32,
    pub player_movement_check: bool,
    /// Puerto UDP de la puerta Bedrock (RakNet). Solo se abre con la compatibilidad Bedrock.
    pub bedrock_port: u16,
    /// La marca que ve el cliente incluye `vanilla`. El mundo de Rust corre igual si es false.
    pub vanilla: bool,
    /// Busca jars de Paper en `plugins/`. No arranca una JVM.
    pub paper: bool,
    /// Busca jars de Fabric en `mods/`. No arranca una JVM.
    pub fabric: bool,
}

impl Default for ServerProperties {
    fn default() -> Self {
        Self {
            server_port: 25565,
            server_ip: String::new(),
            max_players: 20,
            server_version: "26.3".to_owned(),
            enable_java_compatibility: false,
            enable_bedrock_compatibility: false,
            motd: "A Minecraft Server".to_owned(),
            level_name: "world".to_owned(),
            level_seed: String::new(),
            gamemode: "survival".to_owned(),
            difficulty: "easy".to_owned(),
            online_mode: false,
            white_list: false,
            enforce_whitelist: false,
            op_permission_level: 4,
            spawn_protection: 16,
            simulation_distance: 10,
            max_world_size: 29_999_984,
            hide_online_players: false,
            enable_status: true,
            enable_rcon: false,
            rcon_port: 25575,
            rcon_password: String::new(),
            broadcast_rcon_to_ops: true,
            broadcast_console_to_ops: true,
            enable_query: false,
            query_port: 25565,
            view_distance: 10,
            player_movement_check: true,
            bedrock_port: 19132,
            vanilla: true,
            paper: false,
            fabric: false,
        }
    }
}

const GAMEMODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

impl ServerProperties {
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => {
                let properties = Self::parse(&text)?;
                let missing = properties.missing_lines(&text);
                if !missing.is_empty() {
                    let mut updated = text.clone();
                    if !updated.ends_with('\n') {
                        updated.push('\n');
                    }
                    updated.push_str(&missing);
                    fs::write(path, updated)?;
                }
                Ok(properties)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let defaults = Self::default();
                fs::write(path, defaults.to_properties())?;
                Ok(defaults)
            }
            Err(error) => Err(error),
        }
    }

    fn parse(text: &str) -> io::Result<Self> {
        let values = parse_properties(text)?;
        let defaults = Self::default();
        let server_port = parse_value(&values, "server-port", defaults.server_port)?;
        if server_port == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "server-port debe estar entre 1 y 65535",
            ));
        }
        let max_players = parse_value(&values, "max-players", defaults.max_players)?;
        if max_players <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "max-players debe ser mayor que cero",
            ));
        }
        let spawn_protection =
            parse_value(&values, "spawn-protection", defaults.spawn_protection)?.max(0);
        // Vanilla acota la distancia de simulación a 3..=32 (`DedicatedServerProperties`)
        // y el tamaño del mundo a 1..=29999984.
        let simulation_distance =
            parse_value(&values, "simulation-distance", defaults.simulation_distance)?.clamp(3, 32);
        let max_world_size = parse_value(&values, "max-world-size", defaults.max_world_size)?
            .clamp(1, defaults.max_world_size);
        let text_value = |key: &str, default: &str| values.get(key).cloned().unwrap_or_else(|| default.to_owned());
        let gamemode = text_value("gamemode", &defaults.gamemode);
        if !GAMEMODES.contains(&gamemode.as_str()) && gamemode.parse::<u8>().map_or(true, |id| id > 3) {
            return Err(invalid_value("gamemode", &gamemode));
        }
        let difficulty = text_value("difficulty", &defaults.difficulty);
        if !DIFFICULTIES.contains(&difficulty.as_str()) && difficulty.parse::<u8>().map_or(true, |id| id > 3) {
            return Err(invalid_value("difficulty", &difficulty));
        }
        let op_permission_level: u8 = parse_value(&values, "op-permission-level", defaults.op_permission_level)?;
        let bedrock_port = parse_value(&values, "bedrock-port", defaults.bedrock_port)?;
        if bedrock_port == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "bedrock-port debe estar entre 1 y 65535",
            ));
        }
        Ok(Self {
            spawn_protection,
            simulation_distance,
            max_world_size,
            server_port,
            server_ip: text_value("server-ip", &defaults.server_ip),
            max_players,
            server_version: text_value("server-version", &defaults.server_version),
            enable_java_compatibility: parse_bool(&values, "enable-java-compatibility", defaults.enable_java_compatibility)?,
            enable_bedrock_compatibility: parse_bool(
                &values,
                "enable-bedrock-compatibility",
                defaults.enable_bedrock_compatibility,
            )?,
            motd: text_value("motd", &defaults.motd),
            level_name: text_value("level-name", &defaults.level_name),
            level_seed: text_value("level-seed", &defaults.level_seed),
            gamemode,
            difficulty,
            online_mode: parse_bool(&values, "online-mode", defaults.online_mode)?,
            white_list: parse_bool(&values, "white-list", defaults.white_list)?,
            enforce_whitelist: parse_bool(&values, "enforce-whitelist", defaults.enforce_whitelist)?,
            op_permission_level: op_permission_level.clamp(1, 4),
            hide_online_players: parse_bool(&values, "hide-online-players", defaults.hide_online_players)?,
            enable_status: parse_bool(&values, "enable-status", defaults.enable_status)?,
            enable_rcon: parse_bool(&values, "enable-rcon", defaults.enable_rcon)?,
            rcon_port: parse_value(&values, "rcon.port", defaults.rcon_port)?,
            rcon_password: text_value("rcon.password", &defaults.rcon_password),
            broadcast_rcon_to_ops: parse_bool(&values, "broadcast-rcon-to-ops", defaults.broadcast_rcon_to_ops)?,
            broadcast_console_to_ops: parse_bool(&values, "broadcast-console-to-ops", defaults.broadcast_console_to_ops)?,
            enable_query: parse_bool(&values, "enable-query", defaults.enable_query)?,
            query_port: parse_value(&values, "query.port", defaults.query_port)?,
            view_distance: parse_value(&values, "view-distance", defaults.view_distance)?,
            player_movement_check: parse_bool(&values, "player-movement-check", defaults.player_movement_check)?,
            bedrock_port,
            vanilla: parse_bool(&values, "vanilla", defaults.vanilla)?,
            paper: parse_bool(&values, "paper", defaults.paper)?,
            fabric: parse_bool(&values, "fabric", defaults.fabric)?,
        })
    }

    /// Marca de `minecraft:brand`. `vanilla` entra solo si esa clave está activa.
    /// Sin ninguna de las tres, el cliente no ve la palabra vanilla.
    pub fn server_brand(&self) -> String {
        let mut parts = Vec::new();
        if self.vanilla {
            parts.push("vanilla");
        }
        if self.paper {
            parts.push("paper");
        }
        if self.fabric {
            parts.push("fabric");
        }
        if parts.is_empty() {
            "server-rust".to_owned()
        } else {
            parts.join(",")
        }
    }

    /// La traducción Java solo existe para perfiles completos: hoy, servidor 26.3 con
    /// clientes 26.2 y 26.1 (`mc-protocol-java`). La puerta Bedrock se puede encender:
    /// acepta la conexión RakNet y el login y explica al cliente lo que aún falta.
    pub fn validate_compatibility_options(&self) -> io::Result<()> {
        if self.enable_java_compatibility && self.server_version != JAVA_TRANSLATION_BASE {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!(
                    "la traducción entre versiones Java solo existe con server-version={JAVA_TRANSLATION_BASE}, no con {}",
                    self.server_version
                ),
            ));
        }
        if self.enable_bedrock_compatibility && self.bedrock_port == self.server_port {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "bedrock-port no puede ser el mismo que server-port",
            ));
        }
        Ok(())
    }

    /// Modo por defecto (0–3); acepta el nombre o el número antiguo.
    pub fn gamemode_id(&self) -> u8 {
        GAMEMODES
            .iter()
            .position(|name| *name == self.gamemode)
            .map(|index| index as u8)
            .or_else(|| self.gamemode.parse().ok())
            .unwrap_or(0)
            .min(3)
    }

    pub fn difficulty_id(&self) -> i32 {
        DIFFICULTIES
            .iter()
            .position(|name| *name == self.difficulty)
            .map(|index| index as i32)
            .or_else(|| self.difficulty.parse().ok())
            .unwrap_or(1)
            .clamp(0, 3)
    }

    /// Semilla: un número, o el `hashCode` de Java del texto (como `WorldOptions.parseSeed`).
    pub fn seed(&self, fallback: i64) -> i64 {
        let text = self.level_seed.trim();
        if text.is_empty() {
            return fallback;
        }
        text.parse::<i64>().unwrap_or_else(|_| {
            let hash = text
                .encode_utf16()
                .fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
            i64::from(hash)
        })
    }

    fn entries(&self) -> Vec<(&'static str, String)> {
        vec![
            ("server-port", self.server_port.to_string()),
            ("server-ip", self.server_ip.clone()),
            ("max-players", self.max_players.to_string()),
            ("server-version", self.server_version.clone()),
            ("enable-java-compatibility", self.enable_java_compatibility.to_string()),
            ("enable-bedrock-compatibility", self.enable_bedrock_compatibility.to_string()),
            ("bedrock-port", self.bedrock_port.to_string()),
            ("motd", self.motd.clone()),
            ("level-name", self.level_name.clone()),
            ("level-seed", self.level_seed.clone()),
            ("gamemode", self.gamemode.clone()),
            ("difficulty", self.difficulty.clone()),
            ("online-mode", self.online_mode.to_string()),
            ("white-list", self.white_list.to_string()),
            ("enforce-whitelist", self.enforce_whitelist.to_string()),
            ("op-permission-level", self.op_permission_level.to_string()),
            ("spawn-protection", self.spawn_protection.to_string()),
            ("simulation-distance", self.simulation_distance.to_string()),
            ("max-world-size", self.max_world_size.to_string()),
            ("hide-online-players", self.hide_online_players.to_string()),
            ("enable-status", self.enable_status.to_string()),
            ("enable-rcon", self.enable_rcon.to_string()),
            ("rcon.port", self.rcon_port.to_string()),
            ("rcon.password", self.rcon_password.clone()),
            ("broadcast-rcon-to-ops", self.broadcast_rcon_to_ops.to_string()),
            ("broadcast-console-to-ops", self.broadcast_console_to_ops.to_string()),
            ("enable-query", self.enable_query.to_string()),
            ("query.port", self.query_port.to_string()),
            ("view-distance", self.view_distance.to_string()),
            ("player-movement-check", self.player_movement_check.to_string()),
            ("vanilla", self.vanilla.to_string()),
            ("paper", self.paper.to_string()),
            ("fabric", self.fabric.to_string()),
        ]
    }

    fn to_properties(&self) -> String {
        let mut out = String::from("# Configuración de Crate\n");
        for (key, value) in self.entries() {
            out.push_str(&format!("{key}={value}\n"));
        }
        out
    }

    /// Las líneas de las claves que el archivo no tiene.
    fn missing_lines(&self, text: &str) -> String {
        let present = parse_properties(text).unwrap_or_default();
        let mut out = String::new();
        let mut noted_modes = false;
        for (key, value) in self.entries() {
            if !present.contains_key(key) {
                if matches!(key, "vanilla" | "paper" | "fabric") && !noted_modes {
                    out.push_str("# vanilla, paper y fabric: true o false. Por defecto solo vanilla.\n");
                    noted_modes = true;
                }
                out.push_str(&format!("{key}={value}\n"));
            }
        }
        out
    }
}
include!("server_properties/parse_properties_to_missing_keys_are_appended.rs");
