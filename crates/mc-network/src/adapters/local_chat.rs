use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, PoisonError};

use crate::ports::Broadcaster;

#[derive(Default)]
pub struct LocalChat {
    peers: Mutex<HashMap<u64, Sender<Vec<u8>>>>,
    next_id: AtomicU64,
}

impl Broadcaster for LocalChat {
    fn register(&self) -> (u64, Receiver<Vec<u8>>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = channel();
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
        let peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        for sender in peers.values() {
            let _ = sender.send(framed.clone());
        }
    }

    fn broadcast_except(&self, exclude: u64, framed: Vec<u8>) {
        let peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        for (id, sender) in peers.iter() {
            if *id != exclude {
                let _ = sender.send(framed.clone());
            }
        }
    }
}
