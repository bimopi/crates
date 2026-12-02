//! `ops.json`, `whitelist.json`, `banned-players.json` y `banned-ips.json` con el mismo
//! formato que vanilla (`StoredUserList`), así se pueden copiar de un servidor oficial.
//! Se escriben de forma atómica; un archivo roto se avisa y se trata como vacío.

use std::fs;
use std::path::{Path, PathBuf};

use mc_commands::domain::access::{AccessLists, BanEntry, NameAndId, OpEntry};
use mc_commands::domain::selector::{format_uuid, parse_uuid};
use serde_json::{json, Value};

use super::atomic_file;
use crate::ports::server_admin::AccessStore;

pub const OPS_FILE: &str = "ops.json";
pub const WHITELIST_FILE: &str = "whitelist.json";
pub const BANNED_PLAYERS_FILE: &str = "banned-players.json";
pub const BANNED_IPS_FILE: &str = "banned-ips.json";

pub struct JsonAccessStore {
    dir: PathBuf,
}

impl JsonAccessStore {
    /// Las listas viven en `dir` (la carpeta del servidor).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn read(&self, name: &str) -> Vec<Value> {
        let path = self.dir.join(name);
        let Ok(text) = fs::read_to_string(&path) else {
            return Vec::new();
        };
        match serde_json::from_str::<Value>(&text) {
            Ok(Value::Array(items)) => items,
            _ => {
                eprintln!("{} no es una lista JSON válida; se ignora", path.display());
                Vec::new()
            }
        }
    }

    fn write(&self, name: &str, items: Vec<Value>) {
        let path = self.dir.join(name);
        let text =
            serde_json::to_string_pretty(&Value::Array(items)).unwrap_or_else(|_| "[]".to_owned());
        if let Err(error) = atomic_file::write(&path, &text) {
            eprintln!("no se pudo escribir {}: {error}", path.display());
        }
    }
}

fn user(value: &Value) -> Option<NameAndId> {
    let uuid = parse_uuid(value.get("uuid")?.as_str()?)?;
    let name = value.get("name")?.as_str()?.to_owned();
    Some(NameAndId { uuid, name })
}

fn user_json(user: &NameAndId) -> serde_json::Map<String, Value> {
    let mut object = serde_json::Map::new();
    object.insert("uuid".to_owned(), json!(format_uuid(user.uuid)));
    object.insert("name".to_owned(), json!(user.name));
    object
}

fn ban_fields<T>(value: &Value, target: T) -> BanEntry<T> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    BanEntry {
        target,
        created: text("created").unwrap_or_default(),
        source: text("source").unwrap_or_else(|| "(Unknown)".to_owned()),
        expires: text("expires").filter(|expires| expires != "forever"),
        reason: text("reason"),
    }
}

fn ban_json<T>(object: &mut serde_json::Map<String, Value>, entry: &BanEntry<T>) {
    object.insert("created".to_owned(), json!(entry.created));
    object.insert("source".to_owned(), json!(entry.source));
    object.insert(
        "expires".to_owned(),
        json!(entry
            .expires
            .clone()
            .unwrap_or_else(|| "forever".to_owned())),
    );
    object.insert(
        "reason".to_owned(),
        entry
            .reason
            .as_ref()
            .map_or(Value::Null, |reason| json!(reason)),
    );
}

pub fn parse_lists(
    ops: &[Value],
    whitelist: &[Value],
    players: &[Value],
    ips: &[Value],
) -> AccessLists {
    AccessLists {
        ops: ops
            .iter()
            .filter_map(|value| {
                Some(OpEntry {
                    user: user(value)?,
                    level: value
                        .get("level")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .min(4) as u8,
                    bypasses_player_limit: value
                        .get("bypassesPlayerLimit")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
            })
            .collect(),
        whitelist: whitelist.iter().filter_map(user).collect(),
        banned_players: players
            .iter()
            .filter_map(|value| Some(ban_fields(value, user(value)?)))
            .collect(),
        banned_ips: ips
            .iter()
            .filter_map(|value| Some(ban_fields(value, value.get("ip")?.as_str()?.to_owned())))
            .collect(),
    }
}

pub fn render_lists(lists: &AccessLists) -> [Vec<Value>; 4] {
    let ops = lists
        .ops
        .iter()
        .map(|entry| {
            let mut object = user_json(&entry.user);
            object.insert("level".to_owned(), json!(entry.level));
            object.insert(
                "bypassesPlayerLimit".to_owned(),
                json!(entry.bypasses_player_limit),
            );
            Value::Object(object)
        })
        .collect();
    let whitelist = lists
        .whitelist
        .iter()
        .map(|entry| Value::Object(user_json(entry)))
        .collect();
    let players = lists
        .banned_players
        .iter()
        .map(|entry| {
            let mut object = user_json(&entry.target);
            ban_json(&mut object, entry);
            Value::Object(object)
        })
        .collect();
    let ips = lists
        .banned_ips
        .iter()
        .map(|entry| {
            let mut object = serde_json::Map::new();
            object.insert("ip".to_owned(), json!(entry.target));
            ban_json(&mut object, entry);
            Value::Object(object)
        })
        .collect();
    [ops, whitelist, players, ips]
}

impl AccessStore for JsonAccessStore {
    fn load(&self) -> AccessLists {
        parse_lists(
            &self.read(OPS_FILE),
            &self.read(WHITELIST_FILE),
            &self.read(BANNED_PLAYERS_FILE),
            &self.read(BANNED_IPS_FILE),
        )
    }

    fn save(&self, lists: &AccessLists) {
        let [ops, whitelist, players, ips] = render_lists(lists);
        self.write(OPS_FILE, ops);
        self.write(WHITELIST_FILE, whitelist);
        self.write(BANNED_PLAYERS_FILE, players);
        self.write(BANNED_IPS_FILE, ips);
    }
}

/// ¿Existe al menos uno de los archivos? (para avisar al arrancar).
pub fn any_exists(dir: &Path) -> bool {
    [
        OPS_FILE,
        WHITELIST_FILE,
        BANNED_PLAYERS_FILE,
        BANNED_IPS_FILE,
    ]
    .iter()
    .any(|name| dir.join(name).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_files_round_trip() {
        let ops: Value = serde_json::from_str(
            r#"[{"uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","name":"Notch","level":4,"bypassesPlayerLimit":false}]"#,
        )
        .unwrap();
        let bans: Value = serde_json::from_str(
            r#"[{"uuid":"00000000-0000-0000-0000-000000000002","name":"Griefer","created":"2026-11-16 12:00:00 +0000","source":"Server","expires":"forever","reason":"Banned by an operator."}]"#,
        )
        .unwrap();
        let ips: Value = serde_json::from_str(
            r#"[{"ip":"10.0.0.1","created":"2026-11-16 12:00:00 +0000","source":"Server","expires":"forever","reason":null}]"#,
        )
        .unwrap();
        let lists = parse_lists(
            ops.as_array().unwrap(),
            &[],
            bans.as_array().unwrap(),
            ips.as_array().unwrap(),
        );
        assert_eq!(lists.ops[0].user.name, "Notch");
        assert_eq!(lists.ops[0].level, 4);
        assert_eq!(lists.banned_players[0].expires, None);
        assert_eq!(lists.banned_ips[0].reason, None);
        let [ops_out, _, bans_out, ips_out] = render_lists(&lists);
        assert_eq!(Value::Array(ops_out), ops);
        assert_eq!(Value::Array(bans_out), bans);
        assert_eq!(Value::Array(ips_out), ips);
    }
}
