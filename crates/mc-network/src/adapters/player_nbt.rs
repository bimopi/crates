//! Datos de jugador como `players/data/<uuid>.dat` (NBT comprimido de Java 26.3).
//!
//! El UUID es el offline de vanilla (`OfflinePlayer:<nombre>`), que es el que usa el
//! servidor sin autenticación. Los componentes de objeto de Crate no tienen forma en
//! Java, así que van en `crate_components`, una clave que Java ignora.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use mc_registry::domain::item_registry;

use super::nbt_file::{self, Tag};
use crate::domain::dimensions::respawn::RespawnPoint;
use crate::domain::dimensions::Dimension;
use crate::domain::BlockCoord;
use crate::ports::player_store::{StoredPlayer, StoredPosition};

const DATA_VERSION: i32 = super::level_dat::DATA_VERSION;

/// UUID offline de vanilla: MD5 de `OfflinePlayer:<nombre>` con versión 3.
pub fn offline_uuid(name: &str) -> [u8; 16] {
    let mut bytes = md5::compute(format!("OfflinePlayer:{name}")).0;
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn file_name(name: &str) -> String {
    let b = offline_uuid(name);
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}.dat",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn to_tag(name: &str, player: &StoredPlayer) -> io::Result<Tag> {
    let p = &player.position;
    let mut items = Vec::new();
    for (slot, item, count) in &player.items {
        let item_name = item_registry::item_name(*item)
            .ok_or_else(|| invalid(format!("objeto {item} sin nombre en el registro")))?;
        let mut entry = vec![
            (
                "Slot".into(),
                Tag::Byte(i8::try_from(*slot).map_err(|_| invalid("casilla fuera de rango"))?),
            ),
            ("id".into(), Tag::String(format!("minecraft:{item_name}"))),
            ("count".into(), Tag::Int(*count)),
        ];
        if let Some((_, text)) = player.item_components.iter().find(|(at, _)| at == slot) {
            entry.push(("crate_components".into(), Tag::String(text.clone())));
        }
        items.push(Tag::Compound(entry));
    }
    let mut entries = vec![
        ("DataVersion".into(), Tag::Int(DATA_VERSION)),
        ("crate_name".into(), Tag::String(name.into())),
        (
            "Pos".into(),
            Tag::List(vec![Tag::Double(p.x), Tag::Double(p.y), Tag::Double(p.z)]),
        ),
        (
            "Rotation".into(),
            Tag::List(vec![Tag::Float(p.yaw), Tag::Float(p.pitch)]),
        ),
        (
            "Dimension".into(),
            Tag::String(player.dimension.key().into()),
        ),
        ("playerGameType".into(), Tag::Int(player.mode)),
        ("Health".into(), Tag::Float(player.health)),
        ("foodLevel".into(), Tag::Int(player.food)),
        ("foodSaturationLevel".into(), Tag::Float(player.saturation)),
        ("foodExhaustionLevel".into(), Tag::Float(player.exhaustion)),
        ("SelectedItemSlot".into(), Tag::Int(0)),
        ("seenCredits".into(), Tag::Byte(i8::from(player.seen_credits))),
        ("Inventory".into(), Tag::List(items)),
    ];
    if let Some(point) = player.respawn {
        entries.push((
            "respawn".into(),
            Tag::Compound(vec![
                (
                    "dimension".into(),
                    Tag::String(point.dimension.key().into()),
                ),
                (
                    "pos".into(),
                    Tag::List(vec![
                        Tag::Int(point.position.x),
                        Tag::Int(point.position.y),
                        Tag::Int(point.position.z),
                    ]),
                ),
                ("forced".into(), Tag::Byte(0)),
            ]),
        ));
    }
    Ok(Tag::Compound(entries))
}

fn doubles(tag: Option<&Tag>, key: &str) -> io::Result<Vec<f64>> {
    tag.and_then(Tag::as_list)
        .ok_or_else(|| invalid(format!("falta {key}")))?
        .iter()
        .map(|value| {
            value
                .as_double()
                .ok_or_else(|| invalid(format!("{key} no numérico")))
        })
        .collect()
}

fn from_tag(root: &Tag) -> io::Result<(String, StoredPlayer)> {
    let name = root
        .get("crate_name")
        .and_then(Tag::as_str)
        .ok_or_else(|| invalid("falta crate_name"))?
        .to_owned();
    let pos = doubles(root.get("Pos"), "Pos")?;
    let rot = doubles(root.get("Rotation"), "Rotation")?;
    let [x, y, z] = pos[..] else {
        return Err(invalid("Pos debe tener tres valores"));
    };
    let [yaw, pitch] = rot[..] else {
        return Err(invalid("Rotation debe tener dos valores"));
    };
    let dimension_key = root
        .get("Dimension")
        .and_then(Tag::as_str)
        .ok_or_else(|| invalid("falta Dimension"))?;
    let dimension =
        Dimension::from_key(dimension_key).ok_or_else(|| invalid("dimensión desconocida"))?;
    let mut items = Vec::new();
    let mut item_components = Vec::new();
    for entry in root.get("Inventory").and_then(Tag::as_list).unwrap_or(&[]) {
        let slot = entry
            .get("Slot")
            .and_then(Tag::as_int)
            .ok_or_else(|| invalid("Slot"))?;
        let id = entry
            .get("id")
            .and_then(Tag::as_str)
            .ok_or_else(|| invalid("id de objeto"))?;
        let bare = id.strip_prefix("minecraft:").unwrap_or(id);
        let item = item_registry::item_id(bare)
            .ok_or_else(|| invalid(format!("objeto desconocido {id}")))?;
        let count = entry
            .get("count")
            .and_then(Tag::as_int)
            .ok_or_else(|| invalid("count"))?;
        let slot = usize::try_from(slot).map_err(|_| invalid("casilla negativa"))?;
        if let Some(text) = entry.get("crate_components").and_then(Tag::as_str) {
            item_components.push((slot, text.to_owned()));
        }
        items.push((slot, item, count));
    }
    let respawn = match root.get("respawn") {
        None => None,
        Some(point) => {
            let key = point
                .get("dimension")
                .and_then(Tag::as_str)
                .ok_or_else(|| invalid("respawn.dimension"))?;
            let at = point
                .get("pos")
                .and_then(Tag::as_list)
                .ok_or_else(|| invalid("respawn.pos"))?;
            let [px, py, pz] = at else {
                return Err(invalid("respawn.pos debe tener tres valores"));
            };
            Some(RespawnPoint {
                dimension: Dimension::from_key(key)
                    .ok_or_else(|| invalid("respawn.dimension desconocida"))?,
                position: BlockCoord::new(
                    px.as_int().ok_or_else(|| invalid("respawn.x"))?,
                    py.as_int().ok_or_else(|| invalid("respawn.y"))?,
                    pz.as_int().ok_or_else(|| invalid("respawn.z"))?,
                ),
            })
        }
    };
    let player = StoredPlayer {
        position: StoredPosition {
            x,
            y,
            z,
            yaw: yaw as f32,
            pitch: pitch as f32,
        },
        mode: root
            .get("playerGameType")
            .and_then(Tag::as_int)
            .unwrap_or(1),
        health: root.get("Health").and_then(Tag::as_float).unwrap_or(20.0),
        food: root.get("foodLevel").and_then(Tag::as_int).unwrap_or(20),
        saturation: root
            .get("foodSaturationLevel")
            .and_then(Tag::as_float)
            .unwrap_or(5.0),
        exhaustion: root
            .get("foodExhaustionLevel")
            .and_then(Tag::as_float)
            .unwrap_or(0.0),
        items,
        dimension,
        respawn,
        item_components,
        seen_credits: root
            .get("seenCredits")
            .and_then(Tag::as_int)
            .is_some_and(|flag| flag != 0),
    };
    Ok((name, player))
}

/// Escribe el jugador en `dir/<uuid>.dat`.
pub fn write_player(dir: &Path, name: &str, player: &StoredPlayer) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    nbt_file::write_gzip(&dir.join(file_name(name)), &to_tag(name, player)?)
}

/// Lee todos los `*.dat` de `dir`. Un archivo dañado es un error, no se omite en silencio.
pub fn load_dir(dir: &Path) -> io::Result<HashMap<String, StoredPlayer>> {
    let mut players = HashMap::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(players),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path: PathBuf = entry?.path();
        if path.extension().is_none_or(|ext| ext != "dat") {
            continue;
        }
        let (name, player) = nbt_file::read_gzip(&path)
            .and_then(|tag| from_tag(&tag))
            .map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            })?;
        players.insert(name, player);
    }
    Ok(players)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_vanilla_for_a_known_name() {
        let bytes = offline_uuid("Notch");
        assert_eq!(bytes[6] >> 4, 3);
        assert_eq!(bytes[8] >> 6, 0b10);
        assert_eq!(file_name("Notch").len(), 36 + 4);
    }

    #[test]
    fn a_damaged_player_file_is_an_error_and_is_not_dropped_silently() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-player-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("0123.dat"), b"roto")?;
        let error = load_dir(&dir).expect_err("un jugador dañado debe detener la carga");
        assert!(error.to_string().contains("0123.dat"), "{error}");
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn a_player_survives_a_write_and_a_read() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-player-nbt-{}", std::process::id()));
        let player = StoredPlayer {
            position: StoredPosition {
                x: 1.5,
                y: 64.0,
                z: -3.25,
                yaw: 90.0,
                pitch: 10.0,
            },
            mode: 0,
            health: 12.5,
            food: 17,
            saturation: 2.0,
            exhaustion: 1.0,
            items: vec![(0, item_registry::item_id("stone").unwrap_or(1), 64)],
            dimension: Dimension::Nether,
            respawn: Some(RespawnPoint {
                dimension: Dimension::Overworld,
                position: BlockCoord::new(4, 70, 8),
            }),
            item_components: vec![],
            seen_credits: true,
        };
        write_player(&dir, "Ana", &player)?;
        let loaded = load_dir(&dir)?;
        assert_eq!(loaded.get("Ana"), Some(&player));
        std::fs::remove_dir_all(dir)
    }
}
