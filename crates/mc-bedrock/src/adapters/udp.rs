//! Socket UDP de la puerta Bedrock.

use std::io;
use std::net::{SocketAddr, UdpSocket};

use std::time::{Duration, Instant};

use crate::application::connection::{Gateway, GatewayConfig};

const READ_TIMEOUT: Duration = Duration::from_millis(200);
/// El datagrama más grande que acepta RakNet.
const MAX_DATAGRAM: usize = 1500;

pub struct BedrockGateway {
    socket: UdpSocket,
    gateway: Gateway,
}

impl BedrockGateway {
    pub fn bind(address: impl Into<SocketAddr>, config: GatewayConfig) -> io::Result<Self> {
        let socket = UdpSocket::bind(address.into())?;
        socket.set_read_timeout(Some(READ_TIMEOUT))?;
        let guid = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |elapsed| elapsed.as_nanos() as i64);
        Ok(Self {
            socket,
            gateway: Gateway::new(config, guid),
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Atiende datagramas hasta que `stop` diga que hay que parar.
    pub fn run(&mut self, stop: impl Fn() -> bool) -> io::Result<()> {
        let mut buffer = [0u8; MAX_DATAGRAM];
        while !stop() {
            match self.socket.recv_from(&mut buffer) {
                Ok((length, from)) => {
                    for reply in self.gateway.handle(from, &buffer[..length], Instant::now()) {
                        // Un cliente que se fue no corta la puerta.
                        let _ = self.socket.send_to(&reply, from);
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                // En Windows un ICMP de puerto cerrado llega como error de lectura.
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::raknet::{MAGIC, UNCONNECTED_PONG};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn answers_a_ping_over_a_real_local_socket() {
        let mut gateway = BedrockGateway::bind(
            ([127, 0, 0, 1], 0),
            GatewayConfig::new("Crate", 20, 19132, "26.3"),
        )
        .unwrap();
        let address = gateway.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::clone(&stop);
        let server = std::thread::spawn(move || gateway.run(|| running.load(Ordering::Relaxed)));
        let client = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut ping = vec![0x01];
        ping.extend_from_slice(&5i64.to_be_bytes());
        ping.extend_from_slice(&MAGIC);
        ping.extend_from_slice(&1i64.to_be_bytes());
        client.send_to(&ping, address).unwrap();
        let mut buffer = [0u8; 1500];
        let (length, _) = client.recv_from(&mut buffer).unwrap();
        assert_eq!(buffer[0], UNCONNECTED_PONG);
        assert!(String::from_utf8_lossy(&buffer[35..length]).starts_with("MCPE;Crate;"));
        stop.store(true, Ordering::Relaxed);
        server.join().unwrap().unwrap();
    }
}
