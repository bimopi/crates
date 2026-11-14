use std::fs;
use std::io;
use std::path::Path;

use crate::domain::{BlockCoord, WorldState};

pub fn load(path: &Path) -> io::Result<WorldState> {
    let mut world = WorldState::default();
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(world),
        Err(error) => return Err(error),
    };
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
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
    Ok(world)
}

pub fn save(path: &Path, overrides: impl Iterator<Item = (BlockCoord, i32)>) -> io::Result<()> {
    let mut text = String::new();
    for (position, state) in overrides {
        text.push_str(&format!(
            "{} {} {} {}\n",
            position.x, position.y, position.z, state
        ));
    }
    fs::write(path, text)
}
