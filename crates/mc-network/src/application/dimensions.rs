//! Las tres dimensiones del servidor a la vez: un mundo y un difusor por dimensión.
//!
//! Cada dimensión tiene su `WorldState` y su difusor: lo que pasa en el Nether (bloques,
//! criaturas, objetos, movimiento) solo llega a quien está en el Nether. El chat y la
//! lista de jugadores van a todos (`broadcast_all`).

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use crate::domain::dimensions::Dimension;
use crate::domain::WorldState;
use crate::ports::Broadcaster;

pub struct Dimensions<B> {
    worlds: [Mutex<WorldState>; 3],
    broadcasters: [B; 3],
    /// Dimensión de cada jugador conectado, por id de entidad.
    players: Mutex<HashMap<i32, Dimension>>,
}

impl<B: Broadcaster> Dimensions<B> {
    /// Junta los mundos (en el orden de `Dimension::ALL`) y sus difusores. Cada mundo
    /// queda marcado con su dimensión.
    pub fn new(worlds: [WorldState; 3], broadcasters: [B; 3]) -> Self {
        let mut index = 0;
        let worlds = worlds.map(|mut world| {
            world.set_dimension(Dimension::ALL[index]);
            index += 1;
            Mutex::new(world)
        });
        Self {
            worlds,
            broadcasters,
            players: Mutex::new(HashMap::new()),
        }
    }

    pub fn world(&self, dimension: Dimension) -> &Mutex<WorldState> {
        &self.worlds[dimension.index()]
    }

    pub fn broadcaster(&self, dimension: Dimension) -> &B {
        &self.broadcasters[dimension.index()]
    }

    /// Los tres mundos con su dimensión, para el tic y el guardado.
    pub fn each(&self) -> impl Iterator<Item = (Dimension, &Mutex<WorldState>, &B)> {
        Dimension::ALL.into_iter().map(move |dimension| {
            (
                dimension,
                self.world(dimension),
                self.broadcaster(dimension),
            )
        })
    }

    /// Un marco para todos los jugadores, estén donde estén.
    pub fn broadcast_all(&self, framed: Vec<u8>) {
        for broadcaster in &self.broadcasters {
            broadcaster.broadcast(framed.clone());
        }
    }

    /// Un marco para todos menos `exclude` en la dimensión `current` (los demás
    /// difusores no lo tienen registrado).
    pub fn broadcast_all_except(&self, current: Dimension, exclude: u64, framed: Vec<u8>) {
        for dimension in Dimension::ALL {
            if dimension == current {
                self.broadcaster(dimension)
                    .broadcast_except(exclude, framed.clone());
            } else {
                self.broadcaster(dimension).broadcast(framed.clone());
            }
        }
    }

    pub fn set_player(&self, entity_id: i32, dimension: Dimension) {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(entity_id, dimension);
    }

    pub fn forget_player(&self, entity_id: i32) {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&entity_id);
    }

    /// Dimensión de un jugador; quien no está apuntado se da por del overworld.
    pub fn player_dimension(&self, entity_id: i32) -> Dimension {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&entity_id)
            .copied()
            .unwrap_or_default()
    }

    /// Ids de entidad de los jugadores de una dimensión.
    pub fn players_in(&self, dimension: Dimension) -> Vec<i32> {
        self.players
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(_, d)| **d == dimension)
            .map(|(id, _)| *id)
            .collect()
    }
}

/// Las tres dimensiones vistas como un solo difusor: lo que se manda llega a todos los
/// jugadores, estén donde estén (consola, RCON, chat y lista de jugadores). `send_to`
/// se reparte entre los tres difusores: los ids de conexión son únicos en el proceso,
/// así que solo lo entrega el que tiene esa conexión.
pub struct AllDimensions<'a, B>(pub &'a Dimensions<B>);

impl<B: Broadcaster> Broadcaster for AllDimensions<'_, B> {
    fn register(&self) -> (u64, std::sync::mpsc::Receiver<crate::ports::Outgoing>) {
        self.0.broadcaster(Dimension::Overworld).register()
    }

    fn unregister(&self, id: u64) {
        for broadcaster in &self.0.broadcasters {
            broadcaster.unregister(id);
        }
    }

    fn broadcast(&self, framed: Vec<u8>) {
        self.0.broadcast_all(framed);
    }

    fn broadcast_except(&self, exclude: u64, framed: Vec<u8>) {
        for broadcaster in &self.0.broadcasters {
            broadcaster.broadcast_except(exclude, framed.clone());
        }
    }

    fn send_to(&self, id: u64, framed: Vec<u8>) {
        for broadcaster in &self.0.broadcasters {
            broadcaster.send_to(id, framed.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::local_chat::LocalChat;

    #[test]
    fn cada_dimensión_tiene_su_mundo_y_su_difusor() {
        let dimensions = Dimensions::new(
            [
                WorldState::default(),
                WorldState::default(),
                WorldState::default(),
            ],
            [
                LocalChat::default(),
                LocalChat::default(),
                LocalChat::default(),
            ],
        );
        assert_eq!(
            dimensions
                .world(Dimension::Nether)
                .lock()
                .unwrap()
                .dimension(),
            Dimension::Nether
        );
        let (_, nether) = dimensions.broadcaster(Dimension::Nether).register();
        let (_, overworld) = dimensions.broadcaster(Dimension::Overworld).register();
        dimensions.broadcaster(Dimension::Nether).broadcast(vec![1]);
        assert!(nether.try_recv().is_ok());
        assert!(
            overworld.try_recv().is_err(),
            "lo del Nether no sale del Nether"
        );
        dimensions.broadcast_all(vec![2]);
        assert!(nether.try_recv().is_ok() && overworld.try_recv().is_ok());
        dimensions.set_player(7, Dimension::End);
        assert_eq!(dimensions.player_dimension(7), Dimension::End);
        assert_eq!(dimensions.players_in(Dimension::End), vec![7]);
        assert_eq!(dimensions.player_dimension(8), Dimension::Overworld);
    }
}
