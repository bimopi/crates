use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};

use crate::application::codec::routing;
use crate::ports::broadcaster::{Outbound, Outgoing};
use crate::ports::Broadcaster;

/// Marcos pendientes que se le guardan a cada conexión. Un cliente sano vacía su cola
/// cada 50 ms; uno que se queda atrás más de esto está colgado o es demasiado lento, y
/// se le desconecta en vez de dejar que su cola crezca sin límite.
pub const PEER_QUEUE_CAPACITY: usize = 4096;

/// Ids de conexión únicos en todo el proceso (no por difusor): con un difusor por
/// dimensión, el id que guarda el `ServerHub` sirve en cualquiera de ellos y un
/// `send_to` repartido entre los tres solo lo entrega el que tiene esa conexión.
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct LocalChat {
    peers: Mutex<HashMap<u64, SyncSender<Outgoing>>>,
}

impl LocalChat {
    /// Envía a todos los que cumplan `wanted`; quien tiene la cola llena o ya cerró se
    /// retira (su receptor queda desconectado y la sesión termina).
    fn send_where(&self, framed: Vec<u8>, wanted: impl Fn(u64) -> bool) {
        // Un solo marco compartido por todas las colas; el chunk se mira una vez aquí.
        let chunk = routing::chunk_of(&framed);
        let outgoing: Outgoing = Arc::new(Outbound::new(framed, chunk));
        let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        peers.retain(|id, sender| {
            if !wanted(*id) {
                return true;
            }
            match sender.try_send(Arc::clone(&outgoing)) {
                Ok(()) => true,
                Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
            }
        });
    }
}

impl Broadcaster for LocalChat {
    fn register(&self) -> (u64, Receiver<Outgoing>) {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = sync_channel(PEER_QUEUE_CAPACITY);
        self.peers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, sender);
        (id, receiver)
    }

    fn unregister(&self, id: u64) {
        self.peers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }

    fn broadcast(&self, framed: Vec<u8>) {
        self.send_where(framed, |_| true);
    }

    fn broadcast_except(&self, exclude: u64, framed: Vec<u8>) {
        self.send_where(framed, |id| id != exclude);
    }

    fn send_to(&self, target: u64, framed: Vec<u8>) {
        self.send_where(framed, |id| id == target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_that_never_reads_is_dropped_instead_of_growing() {
        let chat = LocalChat::default();
        let (_, stalled) = chat.register();
        let (_, healthy) = chat.register();
        for _ in 0..PEER_QUEUE_CAPACITY + 10 {
            chat.broadcast(vec![1, 2, 3]);
            while healthy.try_recv().is_ok() {}
        }
        assert_eq!(chat.peers.lock().unwrap().len(), 1, "el atascado se retira");
        // Lo que ya tenía en cola se puede leer y luego aparece la desconexión.
        let mut queued = 0;
        while stalled.try_recv().is_ok() {
            queued += 1;
        }
        assert_eq!(queued, PEER_QUEUE_CAPACITY);
        assert!(matches!(
            stalled.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }
}
