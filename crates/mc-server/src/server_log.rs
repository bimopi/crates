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
    print_console("INFO", message);
    write("INFO", message);
}

pub fn warn(message: &str) {
    print_console("WARN", message);
    write("WARN", message);
}

pub fn error(message: &str) {
    print_console("ERROR", message);
    write("ERROR", message);
}

/// Una línea de consola: hora tenue, nivel en color y el texto. El archivo no lleva color.
fn print_console(level: &str, message: &str) {
    let (_, time) = date_and_time(now_seconds());
    let (tag, color) = match level {
        "WARN" => ("aviso", "33"),
        "ERROR" => ("error", "31"),
        _ => ("info ", "32"),
    };
    let time = paint(&time, "90");
    let tag = paint(tag, color);
    for line in message.lines() {
        println!("{time}  {tag}  {line}");
    }
}

fn paint(text: &str, code: &str) -> String {
    if color_enabled() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

fn color_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("NO_COLOR").is_none() && console_is_colored())
}

fn console_is_colored() -> bool {
    #[cfg(windows)]
    {
        enable_windows_color()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Activa el color ANSI en la consola de Windows. Falso si la salida no es una consola.
#[cfg(windows)]
fn enable_windows_color() -> bool {
    use std::os::windows::io::AsRawHandle;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    extern "system" {
        fn GetConsoleMode(handle: *mut std::ffi::c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut std::ffi::c_void, mode: u32) -> i32;
    }
    unsafe {
        let handle = std::io::stdout().as_raw_handle();
        let mut mode = 0;
        if GetConsoleMode(handle, &mut mode) == 0 {
            return false;
        }
        SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

include!("server_log/banner.rs");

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

    #[test]
    fn el_panel_lleva_la_cara_y_no_color() {
        let lines = plain_lines(&Card {
            log_file: "logs\\latest.log".to_owned(),
            data_root: "data\\minecraft".to_owned(),
            world_file: "world\\world-overrides.txt".to_owned(),
            seed: 12345,
            loot: "1450 tablas · 35723 estados de bloque".to_owned(),
            content: "2042 recetas · 43 encantamientos · 1866 logros · 0 entidades de bloque".to_owned(),
            address: "0.0.0.0:25565".to_owned(),
            version: "26.3".to_owned(),
            protocol: "32 registros · 15 grupos de tags".to_owned(),
            brand: "vanilla · marca \"vanilla\"".to_owned(),
            worlds: vec![
                WorldLine { name: "overworld", edits: 1231, from_text: 0, imported: 0 },
                WorldLine { name: "nether", edits: 0, from_text: 0, imported: 0 },
                WorldLine { name: "end", edits: 336, from_text: 0, imported: 0 },
            ],
        });
        let text = lines.join("\n");
        assert!(text.contains("▀██▀"));
        assert!(text.contains("escuchando en 0.0.0.0:25565"));
        let column = |needle: &str| {
            lines.iter().find_map(|line| {
                let byte = line.find(needle)?;
                Some(line[..byte].chars().count())
            })
            .unwrap_or(usize::MAX)
        };
        assert_eq!(column("Crate"), column("Minecraft"));
        assert!(column("Crate") > column("escuchando"));
        assert_eq!(column("escuchando"), column("mundo"));
        assert_eq!(column("mundo"), column("semilla"));
        assert_eq!(column("semilla"), column("datos"));
        assert_eq!(column("datos"), column("overworld"));
        assert!(text.contains("overworld") && text.contains("1231 ediciones"));
        assert!(text.contains("end") && text.contains("336 ediciones"));
        assert!(!text.contains('\u{1b}'));
    }
}
