use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use crate::ports::player_store::StoredPosition;
use crate::ports::PlayerStore;

pub struct PlayerPositions {
    path: PathBuf,
    positions: Mutex<HashMap<String, StoredPosition>>,
}

impl PlayerPositions {
    pub fn new(path: PathBuf) -> io::Result<Self> {
        let mut positions = HashMap::new();
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines().filter(|line| !line.trim().is_empty()) {
                let mut parts = line.split_whitespace();
                let Some(name) = parts.next() else { continue };
                let values: Vec<f64> = parts.filter_map(|part| part.parse().ok()).collect();
                if let [x, y, z, yaw, pitch] = values[..] {
                    positions.insert(
                        name.to_owned(),
                        StoredPosition {
                            x,
                            y,
                            z,
                            yaw: yaw as f32,
                            pitch: pitch as f32,
                        },
                    );
                }
            }
        }
        Ok(Self {
            path,
            positions: Mutex::new(positions),
        })
    }
}

impl PlayerStore for PlayerPositions {
    fn load(&self, name: &str) -> Option<StoredPosition> {
        self.positions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .copied()
    }

    fn save(&self, name: &str, position: StoredPosition) {
        let mut positions = self
            .positions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        positions.insert(name.to_owned(), position);
        let mut text = String::new();
        for (name, position) in positions.iter() {
            text.push_str(&format!(
                "{} {} {} {} {} {}\n",
                name, position.x, position.y, position.z, position.yaw, position.pitch
            ));
        }
        if let Err(error) = fs::write(&self.path, text) {
            eprintln!("no se pudieron guardar las posiciones: {error}");
        }
    }
}
