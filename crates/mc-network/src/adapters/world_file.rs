use std::fs;
use std::io;
use std::path::Path;

use crate::domain::{BlockCoord, WorldState};

/// Ajustes del mundo por defecto, usados cuando el archivo no los trae.
const DEFAULT_TIME: i64 = 0;
const DEFAULT_DIFFICULTY: i32 = 2;
const DEFAULT_WEATHER: i32 = 0;

pub fn load(path: &Path) -> io::Result<WorldState> {
    let mut world = WorldState::default();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(world),
        Err(error) => return Err(error),
    };
    let mut time = None;
    let mut difficulty = None;
    let mut weather = None;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix('@') {
            parse_setting(rest, path, &mut time, &mut difficulty, &mut weather)?;
            continue;
        }
        let values: Vec<i32> = line
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?;
        let [x, y, z, state] = values[..] else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("línea inválida en {}: {line}", path.display()),
            ));
        };
        world.restore_block_state(BlockCoord::new(x, y, z), state);
    }
    world.restore_settings(
        time.unwrap_or(DEFAULT_TIME),
        difficulty.unwrap_or(DEFAULT_DIFFICULTY),
        weather.unwrap_or(DEFAULT_WEATHER),
    );
    Ok(world)
}

/// Parsea una línea de ajuste `clave valor`. Las claves desconocidas se ignoran.
fn parse_setting(
    rest: &str,
    path: &Path,
    time: &mut Option<i64>,
    difficulty: &mut Option<i32>,
    weather: &mut Option<i32>,
) -> io::Result<()> {
    let mut parts = rest.split_whitespace();
    let Some(key) = parts.next() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("ajuste vacío en {}", path.display()),
        ));
    };
    let value = parts.next().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("ajuste sin valor en {}: @{rest}", path.display()),
        )
    })?;
    match key {
        "time" => {
            *time = Some(value.parse().map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?)
        }
        "difficulty" => {
            *difficulty = Some(value.parse().map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?)
        }
        "weather" => {
            *weather = Some(value.parse().map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {error}", path.display()),
                )
            })?)
        }
        _ => {}
    }
    Ok(())
}

pub fn save(path: &Path, world: &WorldState) -> io::Result<()> {
    write_rendered(path, &render(world))
}

/// El texto del archivo del mundo. Es lo único que necesita el mundo bloqueado: el
/// llamante puede soltar el candado antes de `write_rendered`, que hace la E/S y el
/// `fsync`, para que el tick y las sesiones no esperen al disco.
pub fn render(world: &WorldState) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(64 + world.override_count() * 20);
    // Escribir en un `String` no falla.
    let _ = writeln!(text, "@time {}", world.time());
    let _ = writeln!(text, "@difficulty {}", world.difficulty());
    let _ = writeln!(text, "@weather {}", world.weather());
    for (position, state) in world.overrides() {
        let _ = writeln!(text, "{} {} {} {}", position.x, position.y, position.z, state);
    }
    text
}

pub fn write_rendered(path: &Path, text: &str) -> io::Result<()> {
    crate::adapters::atomic_file::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ruta única bajo el directorio temporal para no chocar entre pruebas.
    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "mc-world-file-{}-{}.txt",
            name,
            std::process::id()
        ));
        path
    }

    #[test]
    fn guarda_y_carga_bloques_hora_dificultad_y_clima() {
        let path = temp_path("round-trip");
        let mut world = WorldState::default();
        world.restore_block_state(BlockCoord::new(1, 2, 3), 4);
        world.restore_block_state(BlockCoord::new(-5, 64, 7), 9);
        world.set_time(6000);
        world.set_difficulty(3);
        world.set_weather(1);

        save(&path, &world).expect("guardar");

        let mut loaded = load(&path).expect("cargar");
        assert_eq!(loaded.time(), 6000);
        assert_eq!(loaded.difficulty(), 3);
        assert_eq!(loaded.weather(), 1);
        assert_eq!(loaded.block_state(BlockCoord::new(1, 2, 3)), 4);
        assert_eq!(loaded.block_state(BlockCoord::new(-5, 64, 7)), 9);
        assert!(!loaded.take_dirty());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn un_archivo_de_solo_bloques_sigue_cargando() {
        let path = temp_path("solo-bloques");
        std::fs::write(&path, "1 2 3 4\n5 64 7 9\n").expect("escribir");

        let mut loaded = load(&path).expect("cargar");
        assert_eq!(loaded.time(), DEFAULT_TIME);
        assert_eq!(loaded.difficulty(), DEFAULT_DIFFICULTY);
        assert_eq!(loaded.weather(), DEFAULT_WEATHER);
        assert_eq!(loaded.block_state(BlockCoord::new(1, 2, 3)), 4);
        assert_eq!(loaded.block_state(BlockCoord::new(5, 64, 7)), 9);
        assert!(!loaded.take_dirty());

        std::fs::remove_file(&path).ok();
    }
}
