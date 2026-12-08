use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::player_nbt;
use crate::domain::dimensions::respawn::RespawnPoint;
use crate::domain::dimensions::Dimension;
use crate::domain::BlockCoord;
use crate::ports::player_store::{StoredPlayer, StoredPosition};
use crate::ports::PlayerStore;

/// Cabecera de players.txt: los ids de objeto son los del registro de 26.3. Sin ella\r
/// el archivo es del formato anterior, que sumaba 1 a cada id, y se migra al leer.
pub const FORMAT_HEADER: &str = "#v2";

pub struct PlayerPositions {
    dir: PathBuf,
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
    let mut dimension = Dimension::Overworld;
    let mut respawn = None;
    let mut item_components = Vec::new();
    let mut seen_credits = false;
    let mut expecting_numbers = true;
    for token in parts {
        // Campos con nombre, después de los objetos. Una versión anterior los ve como
        // objetos mal formados y los ignora.
        if let Some(key) = token.strip_prefix("dim=") {
            dimension = Dimension::from_key(key).unwrap_or_default();
            expecting_numbers = false;
            continue;
        }
        if let Some(value) = token.strip_prefix("respawn=") {
            respawn = parse_respawn(value);
            expecting_numbers = false;
            continue;
        }
        if let Some(value) = token.strip_prefix("credits=") {
            seen_credits = value == "1" || value == "true";
            expecting_numbers = false;
            continue;
        }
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
        if let Some((item, components)) = parse_item(token) {
            if let Some(components) = components {
                item_components.push((item.0, components));
            }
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
        dimension,
        respawn,
        item_components,
        seen_credits,
    };
    Some((name, player))
}

/// Lee un punto de reaparición `dimensión,x,y,z`.
fn parse_respawn(value: &str) -> Option<RespawnPoint> {
    let mut fields = value.split(',');
    let dimension = Dimension::from_key(fields.next()?)?;
    let x = fields.next()?.parse().ok()?;
    let y = fields.next()?.parse().ok()?;
    let z = fields.next()?.parse().ok()?;
    Some(RespawnPoint {
        dimension,
        position: BlockCoord::new(x, y, z),
    })
}

/// Lee un objeto `casilla,objeto,cantidad[,componentes]`. Los componentes (desde
/// la fase 6) van en el formato de texto de `text_format`, sin comas ni espacios;
/// un archivo de antes, sin ese campo, se lee igual. `None` si está mal formado.
#[allow(clippy::type_complexity)]
fn parse_item(token: &str) -> Option<((usize, i32, i32), Option<String>)> {
    let mut fields = token.split(',');
    let slot = fields.next()?.parse::<usize>().ok()?;
    let item = fields.next()?.parse::<i32>().ok()?;
    let count = fields.next()?.parse::<i32>().ok()?;
    let components = fields.next().map(str::to_owned);
    if fields.next().is_some() {
        return None;
    }
    Some((
        (slot, item, count),
        components.filter(|text| !text.is_empty()),
    ))
}

/// Formato de `players.txt` que escribían las versiones anteriores. Solo lo usan las
/// pruebas que comprueban que ese archivo sigue leyéndose.
#[cfg(test)]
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
        if player.seen_credits {
        line.push_str(" credits=1");
    }
    line.push_str(&format!(" {slot},{item},{count}"));
        if let Some((_, components)) = player.item_components.iter().find(|(at, _)| at == slot) {
            if player.seen_credits {
        line.push_str(" credits=1");
    }
    line.push_str(&format!(",{components}"));
        }
    }
    if player.dimension != Dimension::Overworld {
        if player.seen_credits {
        line.push_str(" credits=1");
    }
    line.push_str(&format!(" dim={}", player.dimension.key()));
    }
    if let Some(point) = player.respawn {
        let position = point.position;
        if player.seen_credits {
        line.push_str(" credits=1");
    }
    line.push_str(&format!(
            " respawn={},{},{},{}",
            point.dimension.key(),
            position.x,
            position.y,
            position.z
        ));
    }
    if player.seen_credits {
        line.push_str(" credits=1");
    }
    line
}

/// Lee el contenido de players.txt. Un archivo sin cabecera #v2 viene del
/// formato anterior, con ids de objeto desplazados +1: se restan para recuperar
/// los ids reales del registro. Así no se guarda un inventario cambiado.
fn read_players(text: &str) -> HashMap<String, StoredPlayer> {
    let legacy = text.lines().next().map(str::trim) != Some(FORMAT_HEADER);
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(parse_line)
        .map(|(name, mut player)| {
            if legacy {
                player.items = player
                    .items
                    .into_iter()
                    .filter_map(|(slot, item, count)| (item > 0).then_some((slot, item - 1, count)))
                    .collect();
            }
            (name, player)
        })
        .collect()
}

impl PlayerPositions {
    /// Jugadores de `dir` (`<uuid>.dat`). El `players.txt` de una versión anterior, si se
    /// indica, solo aporta a quien aún no tenga su `.dat`; no se modifica.
    pub fn new(dir: PathBuf, legacy: Option<PathBuf>) -> io::Result<Self> {
        let mut players = legacy
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .map(|text| read_players(&text))
            .unwrap_or_default();
        players.extend(player_nbt::load_dir(&dir)?);
        Ok(Self {
            dir,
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
        players.insert(name.to_owned(), player.clone());
        if let Err(error) = player_nbt::write_player(&self.dir, name, &player) {
            eprintln!("no se pudo guardar el jugador {name}: {error}");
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
        let line = "Carla 0 1 2 3 4 0 20 20 5 0 5,10,64 basura 9,x,3 1,2 1,2,3,4,5 7,30,2";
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
            dimension: Dimension::Overworld,
            respawn: None,
            item_components: Vec::new(),
            seen_credits: false,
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
    fn guarda_la_dimensión_y_la_reaparición_sin_romper_el_formato() {
        let line = "Dani 1 40 2 0 0 0 20 20 5 0 36,1,64 dim=minecraft:the_nether respawn=minecraft:the_nether,5,33,-7";
        let (_, player) = parse_line(line).expect("debe parsear");
        assert_eq!(player.dimension, Dimension::Nether);
        assert_eq!(player.items, vec![(36, 1, 64)]);
        assert_eq!(
            player.respawn,
            Some(RespawnPoint {
                dimension: Dimension::Nether,
                position: BlockCoord::new(5, 33, -7),
            })
        );
        assert_eq!(format_line("Dani", &player), line);
        // Una línea de antes sigue en el overworld y sin cama.
        let (_, old) = parse_line("Eva 1 64 2 0 0").expect("debe parsear");
        assert_eq!(old.dimension, Dimension::Overworld);
        assert_eq!(old.respawn, None);
    }

    #[test]
    fn los_componentes_van_en_un_cuarto_campo() {
        let line = "Ana 1 64 2 0 0 0 20 20 5 0 36,1052,1,damage=12;repair_cost=1 37,1,64";
        let (_, player) = parse_line(line).expect("debe parsear");
        assert_eq!(player.items, vec![(36, 1052, 1), (37, 1, 64)]);
        assert_eq!(
            player.item_components,
            vec![(36, "damage=12;repair_cost=1".to_owned())]
        );
        let (_, again) = parse_line(&format_line("Ana", &player)).expect("debe parsear");
        assert_eq!(again, player);
    }

    #[test]
    fn rechaza_una_linea_sin_posicion_completa() {
        assert!(parse_line("Solo 1 2 3").is_none());
    }

    #[test]
    fn un_archivo_antiguo_pasa_los_objetos_a_ids_reales() {
        // Antes se guardaba el id +1: la piedra (1) figuraba como 2.
        let players = read_players("Ana 1 64 2 0 0 1 20 20 5 0 36,2,64 37,88,64\n");
        let ana = &players["Ana"];
        assert_eq!(ana.items, vec![(36, 1, 64), (37, 87, 64)]);
    }

    #[test]
    fn un_archivo_con_cabecera_no_cambia_los_ids() {
        let players = read_players("#v2\nAna 1 64 2 0 0 1 20 20 5 0 36,88,64\n");
        assert_eq!(players["Ana"].items, vec![(36, 88, 64)]);
    }

    #[test]
    fn guardar_escribe_la_cabecera() {
        let mut text = format!("{FORMAT_HEADER}\n");
        text.push_str(&format_line(
            "Ana",
            &read_players("#v2\nAna 1 64 2 0 0 1 20 20 5 0 36,1,64\n")["Ana"],
        ));
        assert!(text.starts_with("#v2\n"));
        assert_eq!(read_players(&text)["Ana"].items, vec![(36, 1, 64)]);
    }
}
