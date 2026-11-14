use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use crate::ports::player_store::{StoredPlayer, StoredPosition};
use crate::ports::PlayerStore;

pub struct PlayerPositions {
    path: PathBuf,
    players: Mutex<HashMap<String, StoredPlayer>>,
}

/// Lee una línea de `players.txt` a nombre y jugador. Formato:
/// `<nombre> <x> <y> <z> <yaw> <pitch> <modo> <vida> <hambre> <saturación> <agotamiento> [<casilla>,<objeto>,<cantidad> ...]`
/// Una línea antigua de solo seis campos (`nombre x y z yaw pitch`) se acepta y
/// usa los valores por defecto: creativo, vida y hambre llenas y sin objetos.
fn parse_line(line: &str) -> Option<(String, StoredPlayer)> {
    let mut parts = line.split_whitespace();
    let name = parts.next()?.to_owned();

    let mut numbers = Vec::new();
    let mut items = Vec::new();
    let mut expecting_numbers = true;
    for token in parts {
        if expecting_numbers {
            if numbers.len() >= 10 {
                expecting_numbers = false;
            } else if let Ok(value) = token.parse::<f64>() {
                numbers.push(value);
                continue;
            } else {
                // Un token no numérico antes de los diez números: la línea ya no
                // trae más números, así que lo tratamos como objeto.
                expecting_numbers = false;
            }
        }
        if let Some(item) = parse_item(token) {
            items.push(item);
        }
    }

    // Hacen falta al menos la posición (x y z yaw pitch).
    if numbers.len() < 5 {
        return None;
    }
    let player = StoredPlayer {
        position: StoredPosition {
            x: numbers[0],
            y: numbers[1],
            z: numbers[2],
            yaw: numbers[3] as f32,
            pitch: numbers[4] as f32,
        },
        mode: numbers.get(5).map(|value| *value as i32).unwrap_or(1),
        health: numbers.get(6).map(|value| *value as f32).unwrap_or(20.0),
        food: numbers.get(7).map(|value| *value as i32).unwrap_or(20),
        saturation: numbers.get(8).map(|value| *value as f32).unwrap_or(5.0),
        exhaustion: numbers.get(9).map(|value| *value as f32).unwrap_or(0.0),
        items,
    };
    Some((name, player))
}

/// Lee un objeto `casilla,objeto,cantidad`. Devuelve `None` si está mal formado.
fn parse_item(token: &str) -> Option<(usize, i32, i32)> {
    let mut fields = token.split(',');
    let slot = fields.next()?.parse::<usize>().ok()?;
    let item = fields.next()?.parse::<i32>().ok()?;
    let count = fields.next()?.parse::<i32>().ok()?;
    if fields.next().is_some() {
        return None;
    }
    Some((slot, item, count))
}

/// Escribe un jugador como una línea de `players.txt`.
fn format_line(name: &str, player: &StoredPlayer) -> String {
    let position = &player.position;
    let mut line = format!(
        "{} {} {} {} {} {} {} {} {} {} {}",
        name,
        position.x,
        position.y,
        position.z,
        position.yaw,
        position.pitch,
        player.mode,
        player.health,
        player.food,
        player.saturation,
        player.exhaustion,
    );
    for (slot, item, count) in &player.items {
        line.push_str(&format!(" {slot},{item},{count}"));
    }
    line
}

impl PlayerPositions {
    pub fn new(path: PathBuf) -> io::Result<Self> {
        let mut players = HashMap::new();
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines().filter(|line| !line.trim().is_empty()) {
                if let Some((name, player)) = parse_line(line) {
                    players.insert(name, player);
                }
            }
        }
        Ok(Self {
            path,
            players: Mutex::new(players),
        })
    }
}

impl PlayerStore for PlayerPositions {
    fn load(&self, name: &str) -> Option<StoredPlayer> {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .cloned()
    }

    fn save(&self, name: &str, player: StoredPlayer) {
        let mut players = self.players.lock().unwrap_or_else(PoisonError::into_inner);
        players.insert(name.to_owned(), player);
        let mut text = String::new();
        for (name, player) in players.iter() {
            text.push_str(&format_line(name, player));
            text.push('\n');
        }
        if let Err(error) = crate::adapters::atomic_file::write(&self.path, &text) {
            eprintln!("no se pudieron guardar los jugadores: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_una_linea_antigua_de_seis_campos() {
        let (name, player) = parse_line("Ana 1.5 64 2.25 90 45").expect("debe parsear");
        assert_eq!(name, "Ana");
        assert_eq!(
            player.position,
            StoredPosition {
                x: 1.5,
                y: 64.0,
                z: 2.25,
                yaw: 90.0,
                pitch: 45.0,
            }
        );
        assert_eq!(player.mode, 1);
        assert_eq!(player.health, 20.0);
        assert_eq!(player.food, 20);
        assert_eq!(player.saturation, 5.0);
        assert_eq!(player.exhaustion, 0.0);
        assert!(player.items.is_empty());
    }

    #[test]
    fn parsea_una_linea_completa_con_objetos() {
        let line = "Beto -3 70 8 180 -10 0 12.5 7 2.5 1.25 5,10,64 45,20,1";
        let (name, player) = parse_line(line).expect("debe parsear");
        assert_eq!(name, "Beto");
        assert_eq!(
            player.position,
            StoredPosition {
                x: -3.0,
                y: 70.0,
                z: 8.0,
                yaw: 180.0,
                pitch: -10.0,
            }
        );
        assert_eq!(player.mode, 0);
        assert_eq!(player.health, 12.5);
        assert_eq!(player.food, 7);
        assert_eq!(player.saturation, 2.5);
        assert_eq!(player.exhaustion, 1.25);
        assert_eq!(player.items, vec![(5, 10, 64), (45, 20, 1)]);
    }

    #[test]
    fn ignora_los_objetos_mal_formados() {
        let line = "Carla 0 1 2 3 4 0 20 20 5 0 5,10,64 basura 9,x,3 1,2 1,2,3,4 7,30,2";
        let (_, player) = parse_line(line).expect("debe parsear");
        assert_eq!(player.items, vec![(5, 10, 64), (7, 30, 2)]);
    }

    #[test]
    fn formatea_una_linea_con_todos_los_campos() {
        let player = StoredPlayer {
            position: StoredPosition {
                x: 1.5,
                y: 64.0,
                z: 2.25,
                yaw: 90.0,
                pitch: 45.0,
            },
            mode: 0,
            health: 12.5,
            food: 7,
            saturation: 2.5,
            exhaustion: 1.25,
            items: vec![(5, 10, 64), (45, 20, 1)],
        };
        assert_eq!(
            format_line("Ana", &player),
            "Ana 1.5 64 2.25 90 45 0 12.5 7 2.5 1.25 5,10,64 45,20,1"
        );
        // Ida y vuelta.
        let (name, parsed) = parse_line(&format_line("Ana", &player)).expect("debe parsear");
        assert_eq!(name, "Ana");
        assert_eq!(parsed, player);
    }

    #[test]
    fn rechaza_una_linea_sin_posicion_completa() {
        assert!(parse_line("Solo 1 2 3").is_none());
    }
}
