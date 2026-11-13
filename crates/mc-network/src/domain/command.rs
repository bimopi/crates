#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help,
    Spawn,
    Teleport { x: f64, y: f64, z: f64 },
    GameMode { creative: bool },
    Unknown,
}

pub fn parse(line: &str) -> Command {
    let mut parts = line.split_whitespace();
    match parts.next() {
        Some("help") => Command::Help,
        Some("spawn") => Command::Spawn,
        Some("tp") | Some("teleport") => {
            let coordinates: Vec<f64> = parts.take(3).filter_map(|part| part.parse().ok()).collect();
            match coordinates[..] {
                [x, y, z] => Command::Teleport { x, y, z },
                _ => Command::Unknown,
            }
        }
        Some("gamemode") | Some("gm") => match parts.next() {
            Some("creative") | Some("c") | Some("1") => Command::GameMode { creative: true },
            Some("survival") | Some("s") | Some("0") => Command::GameMode { creative: false },
            _ => Command::Unknown,
        },
        _ => Command::Unknown,
    }
}

pub fn help_text() -> &'static str {
    "Comandos: /help, /spawn, /tp <x> <y> <z>, /gamemode <survival|creative>"
}
