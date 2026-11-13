use std::io;

pub enum Received {
    Bytes(usize),
    Idle,
    Closed,
}

pub trait Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<Received>;
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
}
