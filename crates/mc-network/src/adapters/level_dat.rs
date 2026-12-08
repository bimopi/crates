//! `level.dat` de Java 26.3: los metadatos del mundo. Antes de reemplazarlo se copia el
//! anterior a `level.dat_old`. Si el `level.dat` actual no se puede leer no se
//! sobrescribe: el guardado falla y el archivo dañado queda para revisarlo.

use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::nbt_file::{self, Tag};

/// Versión de datos de 26.3 (`DataVersion` del ejemplo oficial).
pub const DATA_VERSION: i32 = 5023;
const VERSION_NAME: &str = "26.3";
const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

#[derive(Debug, Clone, PartialEq)]
pub struct LevelInfo {
    pub level_name: String,
    /// 0 supervivencia, 1 creativo, 2 aventura, 3 espectador.
    pub game_type: i32,
    /// 0 pacífico a 3 difícil.
    pub difficulty: i32,
    /// Tics totales del mundo (`Time`).
    pub time: i64,
    /// Punto de aparición del overworld: `(x, y, z)`.
    pub spawn: (i32, i32, i32),
}

fn to_tag(info: &LevelInfo, last_played_ms: i64) -> Tag {
    let difficulty = DIFFICULTIES[info.difficulty.clamp(0, 3) as usize];
    let (x, y, z) = info.spawn;
    Tag::Compound(vec![(
        "Data".into(),
        Tag::Compound(vec![
            ("DataVersion".into(), Tag::Int(DATA_VERSION)),
            (
                "Version".into(),
                Tag::Compound(vec![
                    ("Id".into(), Tag::Int(DATA_VERSION)),
                    ("Name".into(), Tag::String(VERSION_NAME.into())),
                    ("Snapshot".into(), Tag::Byte(0)),
                    ("Series".into(), Tag::String("main".into())),
                ]),
            ),
            ("version".into(), Tag::Int(19_133)),
            (
                "version_history".into(),
                Tag::List(vec![Tag::Int(DATA_VERSION)]),
            ),
            ("LevelName".into(), Tag::String(info.level_name.clone())),
            ("GameType".into(), Tag::Int(info.game_type)),
            ("Time".into(), Tag::Long(info.time)),
            ("DayTime".into(), Tag::Long(info.time.rem_euclid(24_000))),
            ("LastPlayed".into(), Tag::Long(last_played_ms)),
            (
                "ServerBrands".into(),
                Tag::List(vec![Tag::String("crate".into())]),
            ),
            ("initialized".into(), Tag::Byte(1)),
            ("WasModded".into(), Tag::Byte(0)),
            ("allowCommands".into(), Tag::Byte(1)),
            (
                "difficulty_settings".into(),
                Tag::Compound(vec![
                    ("difficulty".into(), Tag::String(difficulty.into())),
                    ("hardcore".into(), Tag::Byte(0)),
                    ("locked".into(), Tag::Byte(0)),
                ]),
            ),
            (
                "spawn".into(),
                Tag::Compound(vec![
                    ("pos".into(), Tag::IntArray(vec![x, y, z])),
                    ("pitch".into(), Tag::Float(0.0)),
                    ("yaw".into(), Tag::Float(0.0)),
                    (
                        "dimension".into(),
                        Tag::String("minecraft:overworld".into()),
                    ),
                ]),
            ),
            (
                "DataPacks".into(),
                Tag::Compound(vec![
                    (
                        "Enabled".into(),
                        Tag::List(vec![Tag::String("vanilla".into())]),
                    ),
                    ("Disabled".into(), Tag::List(vec![])),
                ]),
            ),
        ]),
    )])
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("level.dat: {message}"))
}

fn from_tag(root: &Tag) -> io::Result<LevelInfo> {
    let data = root.get("Data").ok_or_else(|| invalid("falta Data"))?;
    let text = |key: &str| {
        data.get(key)
            .and_then(Tag::as_str)
            .map(str::to_owned)
            .ok_or_else(|| invalid(key))
    };
    let number = |key: &str| {
        data.get(key)
            .and_then(Tag::as_int)
            .ok_or_else(|| invalid(key))
    };
    let difficulty_name = data
        .get("difficulty_settings")
        .and_then(|settings| settings.get("difficulty"))
        .and_then(Tag::as_str)
        .ok_or_else(|| invalid("difficulty_settings.difficulty"))?;
    let difficulty = DIFFICULTIES
        .iter()
        .position(|name| *name == difficulty_name)
        .ok_or_else(|| invalid("dificultad desconocida"))? as i32;
    let spawn = match data.get("spawn").and_then(|spawn| spawn.get("pos")) {
        Some(Tag::IntArray(values)) => match values[..] {
            [x, y, z] => (x, y, z),
            _ => return Err(invalid("spawn.pos debe tener tres valores")),
        },
        Some(Tag::List(items)) => match &items[..] {
            [x, y, z] => (
                x.as_int().ok_or_else(|| invalid("spawn.x"))?,
                y.as_int().ok_or_else(|| invalid("spawn.y"))?,
                z.as_int().ok_or_else(|| invalid("spawn.z"))?,
            ),
            _ => return Err(invalid("spawn.pos debe tener tres valores")),
        },
        _ => return Err(invalid("spawn.pos")),
    };
    Ok(LevelInfo {
        level_name: text("LevelName")?,
        game_type: number("GameType")?,
        difficulty,
        time: data
            .get("Time")
            .and_then(Tag::as_long)
            .ok_or_else(|| invalid("Time"))?,
        spawn,
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// Guarda el `level.dat` del mundo, con la copia anterior en `level.dat_old`.
pub fn save(root: &Path, info: &LevelInfo) -> io::Result<()> {
    let current = root.join("level.dat");
    match nbt_file::read_gzip(&current) {
        Ok(tag) => {
            from_tag(&tag)?;
            std::fs::copy(&current, root.join("level.dat_old"))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("no sobrescribo un level.dat que no se puede leer: {error}"),
            ));
        }
    }
    nbt_file::write_gzip(&current, &to_tag(info, now_ms()))
}

/// Lee `level.dat`; si está dañado usa `level.dat_old`, como vanilla. Sin ninguno, `None`.
pub fn load(root: &Path) -> io::Result<Option<LevelInfo>> {
    let current = root.join("level.dat");
    let primary = nbt_file::read_gzip(&current).and_then(|tag| from_tag(&tag));
    match primary {
        Ok(info) => Ok(Some(info)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            let backup = root.join("level.dat_old");
            match nbt_file::read_gzip(&backup).and_then(|tag| from_tag(&tag)) {
                Ok(info) => {
                    eprintln!("aviso: level.dat dañado ({error}); se usa level.dat_old");
                    Ok(Some(info))
                }
                Err(_) => Err(error),
            }
        }
    }
}

fn generator(settings: &str, biome_source: Tag) -> Tag {
    Tag::Compound(vec![
        ("type".into(), Tag::String("minecraft:noise".into())),
        ("settings".into(), Tag::String(settings.into())),
        ("biome_source".into(), biome_source),
    ])
}

fn multi_noise(preset: &str) -> Tag {
    Tag::Compound(vec![
        ("type".into(), Tag::String("minecraft:multi_noise".into())),
        ("preset".into(), Tag::String(preset.into())),
    ])
}

fn dimension(kind: &str, generator: Tag) -> Tag {
    Tag::Compound(vec![
        ("type".into(), Tag::String(kind.into())),
        ("generator".into(), generator),
    ])
}

/// Semilla guardada del mundo (`world_gen_settings.dat`), si ya existe.
pub fn read_world_seed(root: &Path) -> Option<i64> {
    let tag = nbt_file::read_gzip(&root.join("data/minecraft/world_gen_settings.dat")).ok()?;
    tag.get("data")?.get("seed")?.as_long()
}

/// Semilla nueva para un mundo recién creado (`WorldOptions.randomSeed`).
pub fn random_seed() -> i64 {
    static NEXT_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64);
    let nonce = NEXT_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut z = nanos ^ (u64::from(std::process::id()) << 32) ^ nonce.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as i64
}

/// `data/minecraft/world_gen_settings.dat`: la semilla y las tres dimensiones con su
/// generador. Sin este archivo el servidor oficial no abre el mundo. Solo se crea si no
/// existe: la semilla pertenece al mundo y no debe cambiar al reiniciar.
pub fn ensure_world_gen_settings(root: &Path, seed: i64) -> io::Result<()> {
    let path = root.join("data/minecraft/world_gen_settings.dat");
    if path.try_exists()? {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let dimensions = Tag::Compound(vec![
        (
            "minecraft:overworld".into(),
            dimension(
                "minecraft:overworld",
                generator("minecraft:overworld", multi_noise("minecraft:overworld")),
            ),
        ),
        (
            "minecraft:the_nether".into(),
            dimension(
                "minecraft:the_nether",
                generator("minecraft:nether", multi_noise("minecraft:nether")),
            ),
        ),
        (
            "minecraft:the_end".into(),
            dimension(
                "minecraft:the_end",
                generator(
                    "minecraft:end",
                    Tag::Compound(vec![(
                        "type".into(),
                        Tag::String("minecraft:the_end".into()),
                    )]),
                ),
            ),
        ),
    ]);
    let root_tag = Tag::Compound(vec![
        (
            "data".into(),
            Tag::Compound(vec![
                ("bonus_chest".into(), Tag::Byte(0)),
                ("seed".into(), Tag::Long(seed)),
                ("generate_structures".into(), Tag::Byte(1)),
                ("dimensions".into(), dimensions),
            ]),
        ),
        ("DataVersion".into(), Tag::Int(DATA_VERSION)),
    ]);
    nbt_file::write_gzip(&path, &root_tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> LevelInfo {
        LevelInfo {
            level_name: "world".into(),
            game_type: 1,
            difficulty: 3,
            time: 30_123,
            spawn: (-32, 72, 0),
        }
    }

    #[test]
    fn save_then_load_keeps_the_metadata_and_a_backup() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-level-dat-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        save(&dir, &sample())?;
        assert_eq!(load(&dir)?, Some(sample()));
        let mut changed = sample();
        changed.time = 99;
        save(&dir, &changed)?;
        assert!(dir.join("level.dat_old").exists());
        assert_eq!(load(&dir)?, Some(changed));
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn a_damaged_level_dat_is_never_overwritten() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-level-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("level.dat"), b"no es nbt")?;
        assert!(save(&dir, &sample()).is_err());
        assert_eq!(std::fs::read(dir.join("level.dat"))?, b"no es nbt");
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn reads_the_spawn_written_as_an_int_array_by_vanilla() -> io::Result<()> {
        let mut root = to_tag(&sample(), 0);
        if let Tag::Compound(entries) = &mut root {
            if let Some((_, Tag::Compound(data))) =
                entries.iter_mut().find(|(name, _)| name == "Data")
            {
                if let Some((_, Tag::Compound(spawn))) =
                    data.iter_mut().find(|(name, _)| name == "spawn")
                {
                    spawn[0] = ("pos".into(), Tag::IntArray(vec![-32, 72, 0]));
                }
            }
        }
        assert_eq!(from_tag(&root)?, sample());
        Ok(())
    }

    #[test]
    fn falls_back_to_the_backup_when_the_main_file_is_damaged() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("crate-level-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        save(&dir, &sample())?;
        std::fs::copy(dir.join("level.dat"), dir.join("level.dat_old"))?;
        std::fs::write(dir.join("level.dat"), b"roto")?;
        assert_eq!(load(&dir)?, Some(sample()));
        std::fs::remove_dir_all(dir)
    }

    #[test]
    fn random_seed_and_world_gen_settings_produce_distinct_persisted_seeds() -> io::Result<()> {
        let base = std::env::temp_dir().join(format!("crate-world-seed-{}", std::process::id()));
        let dir_a = base.join("a");
        let dir_b = base.join("b");
        let _ = std::fs::remove_dir_all(&base);

        let seed_a = random_seed();
        let seed_b = random_seed();
        assert_ne!(seed_a, seed_b);

        ensure_world_gen_settings(&dir_a, seed_a)?;
        ensure_world_gen_settings(&dir_b, seed_b)?;
        assert_eq!(read_world_seed(&dir_a), Some(seed_a));
        assert_eq!(read_world_seed(&dir_b), Some(seed_b));

        // Un segundo arranque conserva la semilla existente del mundo.
        ensure_world_gen_settings(&dir_a, seed_b)?;
        assert_eq!(read_world_seed(&dir_a), Some(seed_a));

        std::fs::remove_dir_all(base)
    }
}
