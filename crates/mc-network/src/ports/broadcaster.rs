use std::sync::mpsc::Receiver;

pub trait Broadcaster {
    fn register(&self) -> (u64, Receiver<Vec<u8>>);
    fn unregister(&self, id: u64);
    fn broadcast(&self, framed: Vec<u8>);
}
