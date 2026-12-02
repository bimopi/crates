use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// Escribe `text` en `path` de forma atómica: primero en un temporal del mismo
/// directorio, se fuerza a disco y luego se renombra encima. Si el proceso muere
/// a medias, el archivo bueno queda intacto; `fs::write` lo truncaría antes de
/// escribir y un cierre a medias puede vaciarlo.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    write_bytes(path, text.as_bytes())
}

pub fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("ruta sin nombre de archivo: {}", path.display()),
        )
    })?;
    let mut temp = directory.to_path_buf();
    temp.push(format!(".{}.tmp", name.to_string_lossy()));

    if let Err(error) = write_temp(&temp, bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

/// Crea el temporal, escribe todo y lo baja a disco antes del renombrado.
fn write_temp(temp: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(temp)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("mc-atomic-{}-{}.txt", name, std::process::id()));
        path
    }

    #[test]
    fn writes_and_replaces_the_file_and_leaves_no_temp() {
        let path = temp_path("replace");
        write(&path, "uno").expect("escribir");
        assert_eq!(fs::read_to_string(&path).unwrap(), "uno");

        write(&path, "dos\n").expect("reemplazar");
        assert_eq!(fs::read_to_string(&path).unwrap(), "dos\n");

        let mut temp = path.parent().unwrap().to_path_buf();
        temp.push(format!(
            ".{}.tmp",
            path.file_name().unwrap().to_string_lossy()
        ));
        assert!(!temp.exists(), "el temporal no debe quedar");

        fs::remove_file(&path).ok();
    }

    #[test]
    fn rejects_a_path_without_a_file_name() {
        assert!(write(Path::new("."), "x").is_err());
        assert!(write(Path::new(""), "x").is_err());
    }
}
