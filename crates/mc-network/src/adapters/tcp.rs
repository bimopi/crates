use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::ports::transport::Received;
use crate::ports::Transport;

/// La sesión despierta a 20 Hz para el hambre y la recogida. El mundo simula en su propio reloj.
const READ_TIMEOUT: Duration = Duration::from_millis(50);

pub struct TcpTransport {
    stream: TcpStream,
}

impl TcpTransport {
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_read_timeout(Some(READ_TIMEOUT))?;
        Ok(Self { stream })
    }
}

impl Transport for TcpTransport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<Received> {
        match self.stream.read(buf) {
            Ok(0) => Ok(Received::Closed),
            Ok(count) => Ok(Received::Bytes(count)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Ok(Received::Idle)
            }
            Err(error) => Err(error),
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes)
    }
}
