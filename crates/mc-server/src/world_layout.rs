//! Distribución del guardado como en Java 26.3; los formatos internos no cambian aquí.
use std::fs;
use std::io;
use std::path::Path;

use mc_network::adapters::dimension_worlds;
use mc_network::domain::dimensions::Dimension;

/// Mantiene el guardado bloqueado mientras el servidor está abierto.
pub fn lock(root: &Path) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("session.lock"))?;
    file.try_lock().map_err(|error| {
        io::Error::other(format!("No se pudo bloquear el mundo {}: {error}", root.display()))
    })?;
    Ok(file)
}

fn copy_existing(source: &Path, destination: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(source) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if metadata.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_existing(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else if metadata.is_file() {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut input = fs::File::open(source)?;
        let mut output = fs::File::create_new(destination)?;
        io::copy(&mut input, &mut output)?;
    } else {
        return Err(io::Error::other(format!("origen de guardado no regular: {}", source.display())));
    }
    Ok(())
}

pub fn prepare(root: &Path, legacy: Option<&Path>) -> io::Result<()> {
    if !root.try_exists()? {
        let mut staging_name = root.as_os_str().to_os_string();
        staging_name.push(".migration");
        let staging = std::path::PathBuf::from(staging_name);
        if let Some(parent) = staging.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(&staging)?;
        if let Some(legacy) = legacy {
            let overrides = staging.join("world-overrides.txt");
            for dimension in Dimension::ALL {
                let old = legacy.join(dimension.folder());
                copy_existing(&old.join("region"), &dimension_worlds::region_dir(&staging, dimension))?;
                copy_existing(&old.join("world-overrides.txt"), &dimension_worlds::world_path(&overrides, dimension))?;
            }
            for file in ["world-gamerules.txt", "block-entities.txt"] {
                copy_existing(&legacy.join(file), &staging.join("data/crate").join(file))?;
            }
            copy_existing(&legacy.join("player-progress"), &staging.join("players/data"))?;
            copy_existing(&legacy.join("players.txt"), &staging.join("players/data/players.txt"))?;
        }
        fs::rename(staging, root)?;
    }
    for path in ["datapacks", "data/minecraft", "data/crate", "players/data"] {
        fs::create_dir_all(root.join(path))?;
    }
    Ok(())
}

/// Completa la migración de mundos ya creados antes de incluir las posiciones.
pub fn migrate_player_positions(root: &Path, legacy_file: &Path) -> io::Result<()> {
    let destination = root.join("players/data/players.txt");
    if !destination.try_exists()? {
        copy_existing(legacy_file, &destination)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_preserves_sources_and_does_not_overwrite_world() -> io::Result<()> {
        let base = std::env::temp_dir().join(format!("crate-world-layout-{}", std::process::id()));
        fs::create_dir(&base)?;
        let legacy = base.join("legacy");
        let root = base.join("world");
        fs::create_dir_all(legacy.join("DIM-1/region"))?;
        let source = legacy.join("DIM-1/region/example");
        fs::write(&source, b"original")?;
        fs::write(legacy.join("players.txt"), b"player data")?;
        prepare(&root, Some(&legacy))?;
        let guard = lock(&root)?;
        assert!(lock(&root).is_err());
        drop(guard);
        drop(lock(&root)?);
        let saved = dimension_worlds::region_dir(&root, Dimension::Nether).join("example");
        assert_eq!(fs::read(&saved)?, b"original");
        assert_eq!(fs::read(root.join("players/data/players.txt"))?, b"player data");
        fs::write(&saved, b"updated")?;
        prepare(&root, Some(&legacy))?;
        assert_eq!(fs::read(&saved)?, b"updated");
        assert_eq!(fs::read(&source)?, b"original");
        fs::remove_dir_all(base)
    }
}
