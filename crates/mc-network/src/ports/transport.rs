use std::io;

pub enum Received {
    Bytes(usize),
    Idle,
    Closed,
}

pub trait Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<Received>;
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Manda lo que el transporte tenga guardado. Por defecto no guarda nada.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
    /// IP del otro extremo (para los bloqueos de IP y `/ban-ip`), si se conoce.
    fn peer_address(&self) -> Option<String> {
        None
    }
}
