use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};

/// Un paquete difundido: el marco sin comprimir, compartido entre todas las colas
/// (`Arc`, no una copia por jugador), y su versión comprimida, que calcula una sola vez
/// la primera sesión que la necesita. Antes cada sesión descomprimía y volvía a
/// comprimir cada paquete difundido: O(jugadores²) de CPU.
#[derive(Debug)]
pub struct Outbound {
    frame: Arc<[u8]>,
    compressed: OnceLock<Arc<[u8]>>,
    /// Chunk al que se refiere el paquete si solo importa a quien lo tiene cargado
    /// (cambios de bloque y de luz). `None`: le llega a todos.
    pub chunk: Option<(i32, i32)>,
}

impl Outbound {
    pub fn new(frame: Vec<u8>, chunk: Option<(i32, i32)>) -> Self {
        Self {
            frame: frame.into(),
            compressed: OnceLock::new(),
            chunk,
        }
    }

    /// El marco sin comprimir (`longitud | paquete`).
    pub fn frame(&self) -> &[u8] {
        &self.frame
    }

    /// El marco comprimido; `compress` solo se llama la primera vez.
    pub fn compressed_with(&self, compress: impl FnOnce(&[u8]) -> Vec<u8>) -> Arc<[u8]> {
        self.compressed
            .get_or_init(|| compress(&self.frame).into())
            .clone()
    }
}

/// Lo que viaja por la cola de cada conexión.
pub type Outgoing = Arc<Outbound>;

pub trait Broadcaster {
    fn register(&self) -> (u64, Receiver<Outgoing>);
    fn unregister(&self, id: u64);
    fn broadcast(&self, framed: Vec<u8>);
    fn broadcast_except(&self, exclude: u64, framed: Vec<u8>);
    /// Manda un marco solo a una conexión. Por defecto no hace nada: los difusores de
    /// prueba no la necesitan.
    fn send_to(&self, _id: u64, _framed: Vec<u8>) {}
}
