#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help,
    Spawn,
    List,
    Say { message: String },
    Me { action: String },
    Teleport { x: f64, y: f64, z: f64 },
    GameMode { creative: bool },
    Weather { rain: bool, thunder: bool },
    Difficulty { level: i32 },
    Unknown,
}

pub fn parse(line: &str) -> Command {
    let mut parts = line.trim().splitn(2, char::is_whitespace);
    let head = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();

    match head {
        "help" => Command::Help,
        "spawn" => Command::Spawn,
        "list" => Command::List,
        "say" => Command::Say {
            message: rest.to_owned(),
        },
        "me" => Command::Me {
            action: rest.to_owned(),
        },
        "tp" | "teleport" => {
            let coordinates: Vec<f64> = rest.split_whitespace().take(3).filter_map(|part| part.parse().ok()).collect();
            match coordinates[..] {
                [x, y, z] => Command::Teleport { x, y, z },
                _ => Command::Unknown,
            }
        }
        "gamemode" | "gm" => match rest.split_whitespace().next() {
            Some("creative") | Some("c") | Some("1") => Command::GameMode { creative: true },
            Some("survival") | Some("s") | Some("0") => Command::GameMode { creative: false },
            _ => Command::Unknown,
        },
        "weather" => match rest.split_whitespace().next() {
            Some("clear") => Command::Weather {
                rain: false,
                thunder: false,
            },
            Some("rain") => Command::Weather {
                rain: true,
                thunder: false,
            },
            Some("thunder") => Command::Weather {
                rain: true,
                thunder: true,
            },
            _ => Command::Unknown,
        },
        "difficulty" => match rest.split_whitespace().next() {
            Some("peaceful") | Some("0") => Command::Difficulty { level: 0 },
            Some("easy") | Some("1") => Command::Difficulty { level: 1 },
            Some("normal") | Some("2") => Command::Difficulty { level: 2 },
            Some("hard") | Some("3") => Command::Difficulty { level: 3 },
            _ => Command::Unknown,
        },
        _ => Command::Unknown,
    }
}

pub fn help_text() -> &'static str {
    "Comandos: /help, /spawn, /list, /say <texto>, /me <acción>, /tp <x> <y> <z>, /gamemode <survival|creative>, /weather <clear|rain|thunder>, /difficulty <peaceful|easy|normal|hard>"
}
