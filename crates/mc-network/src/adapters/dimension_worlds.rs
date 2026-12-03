//! Dónde se guarda cada dimensión y cómo se cargan las tres.
//!
//! Como en Java 26.3, las regiones están bajo `dimensions/minecraft/<dimensión>`.
//! El overworld sigue usando el `world-overrides.txt` de siempre;
//! las otras dos tienen el suyo dentro de su carpeta. Es el único punto donde se
//! construyen los mundos, para que el guardado por regiones pueda colgar de aquí
//! (`region_dir`).

use std::io;
use std::path::{Path, PathBuf};

use crate::adapters::region_file::RegionStore;
use crate::adapters::world_file;
use crate::domain::dimensions::Dimension;
use crate::domain::WorldState;

/// Archivo de cambios de una dimensión, a partir del del overworld.
pub fn world_path(overworld_file: &Path, dimension: Dimension) -> PathBuf {
    if dimension == Dimension::Overworld {
        return overworld_file.to_path_buf();
    }
    let root = overworld_file.parent().unwrap_or_else(|| Path::new(""));
    let name = overworld_file
        .file_name()
        .map_or_else(|| "world-overrides.txt".into(), |name| name.to_owned());
    root.join("dimensions")
        .join("minecraft")
        .join(dimension.key().trim_start_matches("minecraft:"))
        .join(name)
}

/// Carpeta de regiones de una dimensión dentro de la carpeta del mundo
/// (`dimensions/minecraft/<dimensión>/region/`).
pub fn region_dir(world_root: &Path, dimension: Dimension) -> PathBuf {
    world_root
        .join("dimensions")
        .join("minecraft")
        .join(dimension.key().trim_start_matches("minecraft:"))
        .join("region")
}

/// Carga los tres mundos, cada uno con su dimensión (sin regiones: solo el texto).
pub fn load_all(overworld_file: &Path) -> io::Result<[WorldState; 3]> {
    let load = |dimension: Dimension| -> io::Result<WorldState> {
        let mut world = world_file::load(&world_path(overworld_file, dimension))?;
        world.set_dimension(dimension);
        Ok(world)
    };
    Ok([
        load(Dimension::Overworld)?,
        load(Dimension::Nether)?,
        load(Dimension::End)?,
    ])
}

/// Lo que había guardado en una dimensión al abrirla. La consola lo resume junta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadedWorld {
    pub dimension: Dimension,
    /// Ediciones ya escritas en las regiones.
    pub edits: usize,
    /// Ediciones que aún estaban en el texto y se pasaron a chunks.
    pub from_text: usize,
    /// Chunks completos traídos de un `.mca` de vanilla.
    pub imported: usize,
}

/// Carga los tres mundos y les cuelga su almacén de regiones. Las ediciones que aún traiga el texto
/// de una dimensión se migran a sus regiones y el texto queda con la cabecera.
pub fn load_all_with_regions(overworld_file: &Path) -> io::Result<([WorldState; 3], [LoadedWorld; 3])> {
    let root = overworld_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(PathBuf::new, Path::to_path_buf);
    let mut worlds = load_all(overworld_file)?;
    let mut reports = [LoadedWorld {
        dimension: Dimension::Overworld,
        edits: 0,
        from_text: 0,
        imported: 0,
    }; 3];
    for (index, (world, dimension)) in worlds.iter_mut().zip(Dimension::ALL).enumerate() {
        let dir = region_dir(&root, dimension);
        let legacy = world.override_count();
        let store = RegionStore::open(&dir)?;
        let imported = super::anvil::import_missing(&store, dimension, &dir)?;
        world.set_chunk_store(std::sync::Arc::new(store));
        let stored = world.load_stored_edits()?;
        if legacy > 0 {
            world.save_unsaved_chunks()?;
            write_rendered(overworld_file, dimension, &world_file::render(world))?;
        }
        reports[index] = LoadedWorld {
            dimension,
            edits: stored,
            from_text: legacy,
            imported,
        };
    }
    Ok((worlds, reports))
}

/// Escribe el texto de una dimensión, creando su carpeta si hace falta.
pub fn write_rendered(overworld_file: &Path, dimension: Dimension, text: &str) -> io::Result<()> {
    let path = world_path(overworld_file, dimension);
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    world_file::write_rendered(&path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_dimensión_tiene_su_carpeta() {
        let base = Path::new("mundo/world-overrides.txt");
        assert_eq!(world_path(base, Dimension::Overworld), base);
        assert_eq!(
            world_path(base, Dimension::Nether),
            Path::new("mundo/dimensions/minecraft/the_nether/world-overrides.txt")
        );
        assert_eq!(
            world_path(base, Dimension::End),
            Path::new("mundo/dimensions/minecraft/the_end/world-overrides.txt")
        );
        assert_eq!(
            region_dir(Path::new("mundo"), Dimension::End),
            Path::new("mundo/dimensions/minecraft/the_end/region")
        );
        assert_eq!(
            world_path(Path::new("w.txt"), Dimension::Nether),
            Path::new("dimensions/minecraft/the_nether/w.txt")
        );
    }

    #[test]
    fn carga_y_guarda_cada_dimensión_aparte() {
        let root = std::env::temp_dir().join(format!("mc-dim-worlds-{}", std::process::id()));
        let base = root.join("world-overrides.txt");
        let mut nether = WorldState::for_dimension(Dimension::Nether);
        nether.restore_block_state(crate::domain::BlockCoord::new(1, 40, 1), 4_925);
        write_rendered(&base, Dimension::Nether, &world_file::render(&nether)).expect("guardar");
        let [overworld, nether, end] = load_all(&base).expect("cargar");
        assert_eq!(overworld.dimension(), Dimension::Overworld);
        assert_eq!(end.dimension(), Dimension::End);
        assert_eq!(
            nether.block_state(crate::domain::BlockCoord::new(1, 40, 1)),
            4_925
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
