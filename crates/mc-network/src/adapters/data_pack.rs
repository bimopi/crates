use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::domain::game_version::GAME_VERSION_NAME;
use crate::domain::{NetworkTag, NetworkTagRegistry, RegistryCatalog, SynchronizedRegistry};

const SYNCHRONIZED_REGISTRIES: &[&str] = &[
    "worldgen/biome",
    "chat_type",
    "trim_pattern",
    "trim_material",
    "wolf_variant",
    "wolf_sound_variant",
    "pig_variant",
    "pig_sound_variant",
    "frog_variant",
    "cat_variant",
    "cat_sound_variant",
    "cow_sound_variant",
    "cow_variant",
    "chicken_sound_variant",
    "chicken_variant",
    "zombie_nautilus_variant",
    "painting_variant",
    "sulfur_cube_archetype",
    "dimension_type",
    "damage_type",
    "banner_pattern",
    "enchantment",
    "jukebox_song",
    "instrument",
    "test_environment",
    "test_instance",
    "dialog",
    "world_clock",
    "timeline",
    "decorated_pot_pattern",
    "block_transformer",
    "worldgen/block_state_provider",
];

const UNRESOLVED_TAG_REGISTRIES: &[&str] = &[
    "block",
    "fluid",
    "item",
    "entity_type",
    "game_event",
    "potion",
    "point_of_interest_type",
];

const MAX_REFERENCE_DEPTH: usize = 32;

/// La carpeta `data/minecraft` del juego. No se apunta a ninguna instalación concreta:
/// se toma de `MC_DATA_DIR`, de la carpeta versionada junto al proyecto, de
/// `original/src/data/minecraft` en este repo o de `data/minecraft`.
/// Devuelve `None` si no hay datos (el llamante decide qué hacer).
pub fn game_data_dir() -> Option<std::path::PathBuf> {
    game_data_dir_for(GAME_VERSION_NAME)
}

/// Datos del juego para el perfil elegido. `MC_DATA_DIR` sigue teniendo prioridad
/// como ruta explícita; si falta, busca la carpeta de versión junto al proyecto.
pub fn game_data_dir_for(version: &str) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("MC_DATA_DIR") {
        let path = PathBuf::from(dir);
        if path.is_dir() {
            return Some(path);
        }
    }
    let adjacent = PathBuf::from("../server")
        .join(format!("minecraft-{version}"))
        .join("data/minecraft");
    if adjacent.is_dir() {
        return Some(adjacent);
    }
    // La copia que vive en el repo es la de la versión que se está portando.
    if version == GAME_VERSION_NAME {
        let vendored = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../original/src/data/minecraft");
        if vendored.is_dir() {
            return Some(vendored);
        }
    }
    let local = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/minecraft");
    local.is_dir().then_some(local)
}

pub fn load_catalog(data_root: &Path) -> io::Result<RegistryCatalog> {
    let registries = load_synchronized_registries(data_root)?;
    let tags = load_tags(data_root, &registries)?;
    Ok(RegistryCatalog { registries, tags })
}

fn load_synchronized_registries(data_root: &Path) -> io::Result<Vec<SynchronizedRegistry>> {
    let mut registries = Vec::with_capacity(SYNCHRONIZED_REGISTRIES.len());
    for &path in SYNCHRONIZED_REGISTRIES {
        let dir = data_root.join(path);
        if !dir.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no existe el directorio de datos: {}", dir.display()),
            ));
        }
        let mut entry_ids = Vec::new();
        for file in fs::read_dir(&dir)? {
            let file = file?.path();
            if file
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                if let Some(name) = file.file_stem().and_then(|stem| stem.to_str()) {
                    entry_ids.push(format!("minecraft:{name}"));
                }
            }
        }
        entry_ids.sort();
        registries.push(SynchronizedRegistry {
            key: format!("minecraft:{path}"),
            entry_ids,
        });
    }
    Ok(registries)
}

fn load_tags(
    data_root: &Path,
    registries: &[SynchronizedRegistry],
) -> io::Result<Vec<NetworkTagRegistry>> {
    let tags_root = data_root.join("tags");
    let mut files = Vec::new();
    collect_json_files(&tags_root, &mut files)?;

    let mut raw: HashMap<(String, String), Vec<String>> = HashMap::new();
    for file in files {
        let relative = file
            .strip_prefix(&tags_root)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?
            .to_string_lossy()
            .replace('\\', "/");
        let Some((registry_key, name)) = split_tag_path(&relative) else {
            continue;
        };
        let text = fs::read_to_string(&file)?;
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", file.display()),
            )
        })?;
        let values = json["values"]
            .as_array()
            .map(|items| items.iter().filter_map(tag_value).collect())
            .unwrap_or_default();
        raw.insert((registry_key, format!("minecraft:{name}")), values);
    }

    let mut by_registry: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (registry_key, name) in raw.keys() {
        by_registry
            .entry(registry_key.clone())
            .or_default()
            .push(name.clone());
    }

    let mut result = Vec::with_capacity(by_registry.len());
    for (key, mut names) in by_registry {
        names.sort();
        let entries = registries
            .iter()
            .find(|registry| registry.key == key)
            .map(|registry| registry.entry_ids.as_slice());
        let tags = names
            .into_iter()
            .map(|name| {
                let ids = resolve_tag(&raw, entries, &key, &name, 0);
                NetworkTag { name, ids }
            })
            .collect();
        result.push(NetworkTagRegistry { key, tags });
    }
    Ok(result)
}

fn collect_json_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_json_files(&path, files)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            files.push(path);
        }
    }
    Ok(())
}

fn split_tag_path(relative: &str) -> Option<(String, String)> {
    let path = relative.strip_suffix(".json")?;

    let mut best: Option<&str> = None;
    for &registry in SYNCHRONIZED_REGISTRIES {
        let matches =
            path.starts_with(registry) && path.as_bytes().get(registry.len()) == Some(&b'/');
        if matches && best.is_none_or(|current| registry.len() > current.len()) {
            best = Some(registry);
        }
    }
    if let Some(registry) = best {
        return Some((
            format!("minecraft:{registry}"),
            path[registry.len() + 1..].to_owned(),
        ));
    }

    let (first, rest) = path.split_once('/')?;
    if UNRESOLVED_TAG_REGISTRIES.contains(&first) {
        return Some((format!("minecraft:{first}"), rest.to_owned()));
    }
    None
}

fn tag_value(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Object(object) => object
            .get("id")
            .and_then(|id| id.as_str())
            .map(str::to_owned),
        _ => None,
    }
}

fn resolve_tag(
    raw: &HashMap<(String, String), Vec<String>>,
    entries: Option<&[String]>,
    registry_key: &str,
    name: &str,
    depth: usize,
) -> Vec<i32> {
    if depth > MAX_REFERENCE_DEPTH {
        return Vec::new();
    }
    let Some(values) = raw.get(&(registry_key.to_owned(), name.to_owned())) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for value in values {
        if let Some(reference) = value.strip_prefix('#') {
            ids.extend(resolve_tag(
                raw,
                entries,
                registry_key,
                reference,
                depth + 1,
            ));
        } else if let Some(entries) = entries {
            if let Some(index) = entries.iter().position(|entry| entry == value) {
                ids.push(index as i32);
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}
