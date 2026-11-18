//! Registro del servidor: `logs/latest.log`, como vanilla. Al arrancar, el registro
//! anterior pasa a `logs/<fecha>-<n>.log`. Cada línea lleva la hora y el nivel, y un
//! pánico de cualquier hilo queda escrito antes de que el proceso siga o caiga.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

static LOG: OnceLock<Mutex<File>> = OnceLock::new();

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// `yyyy-MM-dd HH:mm:ss +0000` → (`yyyy-MM-dd`, `HH:mm:ss`).
fn date_and_time(unix: i64) -> (String, String) {
    let stamp = mc_commands::domain::access::format_date(unix);
    let mut parts = stamp.split(' ');
    let date = parts.next().unwrap_or_default().to_owned();
    let time = parts.next().unwrap_or_default().to_owned();
    (date, time)
}

/// Mueve `latest.log` a `<fecha>-<n>.log` y abre uno nuevo. Si no se puede, el
/// servidor sigue y solo escribe en la consola.
pub fn init(dir: &Path) -> Option<PathBuf> {
    fs::create_dir_all(dir).ok()?;
    let latest = dir.join("latest.log");
    if latest.exists() {
        let (date, _) = date_and_time(now_seconds());
        let mut index = 1;
        loop {
            let candidate = dir.join(format!("{date}-{index}.log"));
            if !candidate.exists() {
                let _ = fs::rename(&latest, candidate);
                break;
            }
            index += 1;
        }
    }
    let file = OpenOptions::new().create(true).append(true).open(&latest).ok()?;
    let _ = LOG.set(Mutex::new(file));
    install_panic_hook();
    Some(latest)
}

/// Escribe una línea en el archivo (la consola la imprime quien llama).
pub fn write(level: &str, message: &str) {
    let Some(file) = LOG.get() else {
        return;
    };
    let (_, time) = date_and_time(now_seconds());
    let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
    for line in message.lines() {
        let _ = writeln!(file, "[{time}] [Server/{level}]: {line}");
    }
    let _ = file.flush();
}

pub fn info(message: &str) {
    println!("{message}");
    write("INFO", message);
}

pub fn warn(message: &str) {
    eprintln!("{message}");
    write("WARN", message);
}

pub fn error(message: &str) {
    eprintln!("{message}");
    write("ERROR", message);
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("sin nombre");
        write("ERROR", &format!("pánico en el hilo {name}: {info}"));
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_split_into_day_and_time() {
        assert_eq!(
            date_and_time(1_794_830_400),
            ("2026-11-16".to_owned(), "12:00:00".to_owned())
        );
    }
}
