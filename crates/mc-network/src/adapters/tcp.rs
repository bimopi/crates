use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::thread;
use std::time::{Duration, Instant};

use crate::ports::transport::Received;
use crate::ports::Transport;

/// La sesión despierta a 20 Hz para el hambre y la recogida. El mundo simula en su propio reloj.
const READ_TIMEOUT: Duration = Duration::from_millis(50);
/// Cuánto se insiste en escribir un paquete que el socket no acepta todavía.
const WRITE_PATIENCE: Duration = Duration::from_secs(10);
const WRITE_RETRY_INTERVAL: Duration = Duration::from_millis(1);

/// Códigos de Windows de "aún no" en un socket: E/S superpuesta pendiente (997),
/// WSAEWOULDBLOCK (10035) y WSAETIMEDOUT (10060). No cortan la conexión.
const WINDOWS_PENDING_IO: i32 = 997;
const WINDOWS_WOULD_BLOCK: i32 = 10035;
const WINDOWS_TIMED_OUT: i32 = 10060;

/// ¿El error solo significa que el socket no puede seguir ahora mismo?
fn is_transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    ) || matches!(
        error.raw_os_error(),
        Some(WINDOWS_PENDING_IO | WINDOWS_WOULD_BLOCK | WINDOWS_TIMED_OUT)
    )
}

pub struct TcpTransport {
    stream: TcpStream,
}

impl TcpTransport {
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_read_timeout(Some(READ_TIMEOUT))?;
        // Sin esto `write` bloquea para siempre con un cliente que dejó de leer y
        // `WRITE_PATIENCE` nunca actúa.
        stream.set_write_timeout(Some(WRITE_PATIENCE))?;
        // Paquetes pequeños (movimiento, keepalive) sin esperar a Nagle: menos latencia.
        stream.set_nodelay(true)?;
        Ok(Self { stream })
    }
}

impl Transport for TcpTransport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<Received> {
        match self.stream.read(buf) {
            Ok(0) => Ok(Received::Closed),
            Ok(count) => Ok(Received::Bytes(count)),
            Err(error) if is_transient(&error) => Ok(Received::Idle),
            Err(error) => Err(error),
        }
    }

    /// Escribe todo el paquete. Si el socket no acepta bytes en ese momento (por ejemplo,
    /// un cliente lento con un lote de chunks grande) espera y reintenta, en vez de
    /// tratarlo como una desconexión.
    fn write_all(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        let started = Instant::now();
        while !bytes.is_empty() {
            match self.stream.write(bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(count) => bytes = &bytes[count..],
                Err(error) if is_transient(&error) && started.elapsed() < WRITE_PATIENCE => {
                    thread::sleep(WRITE_RETRY_INTERVAL);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_socket_states_are_transient_and_real_errors_are_not() {
        assert!(is_transient(&io::Error::from_raw_os_error(997)));
        assert!(is_transient(&io::Error::from_raw_os_error(10035)));
        assert!(is_transient(&io::ErrorKind::WouldBlock.into()));
        assert!(!is_transient(&io::Error::from_raw_os_error(10053)));
        assert!(!is_transient(&io::ErrorKind::ConnectionReset.into()));
    }
}
