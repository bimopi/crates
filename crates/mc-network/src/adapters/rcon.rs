//! RCON (`net.minecraft.server.rcon.thread.RconClient`): consola remota por TCP con el
//! protocolo de Source. Cada paquete es `longitud | id | tipo | cuerpo\0 | \0` en
//! little-endian. Primero hay que autenticarse con `rcon.password`; después cada
//! comando se ejecuta como la consola (nivel 4) y su respuesta vuelve en trozos de 4 KiB.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

pub const SERVERDATA_AUTH: i32 = 3;
pub const SERVERDATA_EXECCOMMAND: i32 = 2;
pub const SERVERDATA_AUTH_RESPONSE: i32 = 2;
pub const SERVERDATA_RESPONSE_VALUE: i32 = 0;
/// Vanilla rechaza paquetes de más de 1460 bytes.
const MAX_PACKET: usize = 1460;
/// Trozo máximo de una respuesta (`RconClient.sendCmdResponse`).
const RESPONSE_CHUNK: usize = 4096;
const POLL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RconPacket {
    pub id: i32,
    pub kind: i32,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RconError {
    TooLarge(usize),
    Malformed,
}

/// Lee un paquete de `buffer`. `None` si aún no llegó entero; devuelve los bytes usados.
pub fn decode(buffer: &[u8]) -> Result<Option<(RconPacket, usize)>, RconError> {
    if buffer.len() < 4 {
        return Ok(None);
    }
    let length = i32::from_le_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]);
    let length = usize::try_from(length).map_err(|_| RconError::Malformed)?;
    if length > MAX_PACKET {
        return Err(RconError::TooLarge(length));
    }
    if length < 10 {
        return Err(RconError::Malformed);
    }
    if buffer.len() < 4 + length {
        return Ok(None);
    }
    let body = &buffer[4..4 + length];
    let id = i32::from_le_bytes([body[0], body[1], body[2], body[3]]);
    let kind = i32::from_le_bytes([body[4], body[5], body[6], body[7]]);
    let text = &body[8..body.len() - 2];
    let text = text.split(|byte| *byte == 0).next().unwrap_or_default();
    Ok(Some((
        RconPacket {
            id,
            kind,
            body: String::from_utf8_lossy(text).into_owned(),
        },
        4 + length,
    )))
}

pub fn encode(packet: &RconPacket) -> Vec<u8> {
    let body = packet.body.as_bytes();
    let length = (4 + 4 + body.len() + 2) as i32;
    let mut out = Vec::with_capacity(4 + length as usize);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&packet.id.to_le_bytes());
    out.extend_from_slice(&packet.kind.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&[0, 0]);
    out
}

/// Respuesta a un comando, partida en trozos de 4 KiB.
pub fn responses(id: i32, text: &str) -> Vec<RconPacket> {
    if text.is_empty() {
        return vec![RconPacket {
            id,
            kind: SERVERDATA_RESPONSE_VALUE,
            body: String::new(),
        }];
    }
    let mut packets = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut cut = rest.len().min(RESPONSE_CHUNK);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        packets.push(RconPacket {
            id,
            kind: SERVERDATA_RESPONSE_VALUE,
            body: rest[..cut].to_owned(),
        });
        rest = &rest[cut..];
    }
    packets
}

/// Atiende una conexión hasta que se cierra, falla o `stop` dice que se acabó.
pub fn handle_connection(
    mut stream: TcpStream,
    password: &str,
    execute: &(dyn Fn(&str) -> String + Sync),
    stop: &(dyn Fn() -> bool + Sync),
) -> io::Result<()> {
    stream.set_read_timeout(Some(POLL))?;
    let mut authenticated = false;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1460];
    while !stop() {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            Err(error) => return Err(error),
        }
        loop {
            let (packet, used) = match decode(&buffer) {
                Ok(Some(found)) => found,
                Ok(None) => break,
                Err(_) => return Ok(()),
            };
            buffer.drain(..used);
            match packet.kind {
                SERVERDATA_AUTH => {
                    // Vanilla responde con el id si la clave vale y con -1 si no.
                    authenticated = !password.is_empty() && packet.body == password;
                    let id = if authenticated { packet.id } else { -1 };
                    stream.write_all(&encode(&RconPacket {
                        id,
                        kind: SERVERDATA_AUTH_RESPONSE,
                        body: String::new(),
                    }))?;
                }
                SERVERDATA_EXECCOMMAND if authenticated => {
                    let output = execute(&packet.body);
                    for response in responses(packet.id, &output) {
                        stream.write_all(&encode(&response))?;
                    }
                }
                _ => {
                    // Sin autenticar o tipo desconocido: vanilla contesta "Unknown request".
                    stream.write_all(&encode(&RconPacket {
                        id: packet.id,
                        kind: SERVERDATA_RESPONSE_VALUE,
                        body: format!("Unknown request {:x}", packet.kind),
                    }))?;
                }
            }
        }
    }
    Ok(())
}

/// Bucle de RCON: acepta conexiones hasta que `stop` sea verdadero.
pub fn serve(
    listener: TcpListener,
    password: &str,
    execute: &(dyn Fn(&str) -> String + Sync),
    stop: &(dyn Fn() -> bool + Sync),
) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    thread::scope(|scope| {
        while !stop() {
            match listener.accept() {
                Ok((stream, peer)) => {
                    let _ = stream.set_nonblocking(false);
                    println!("[rcon] conexión de {peer}");
                    scope.spawn(move || {
                        if let Err(error) = handle_connection(stream, password, execute, stop) {
                            eprintln!("[rcon] {peer}: {error}");
                        }
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                Err(error) => {
                    eprintln!("[rcon] no se pudo aceptar: {error}");
                    thread::sleep(POLL);
                }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn packets_round_trip_in_little_endian() {
        let packet = RconPacket {
            id: 7,
            kind: SERVERDATA_EXECCOMMAND,
            body: "list".to_owned(),
        };
        let bytes = encode(&packet);
        assert_eq!(&bytes[..4], &14i32.to_le_bytes());
        assert_eq!(decode(&bytes), Ok(Some((packet, bytes.len()))));
        assert_eq!(decode(&bytes[..5]), Ok(None));
        let mut huge = 5000i32.to_le_bytes().to_vec();
        huge.extend_from_slice(&[0; 10]);
        assert_eq!(decode(&huge), Err(RconError::TooLarge(5000)));
    }

    #[test]
    fn long_responses_are_split() {
        let text = "x".repeat(RESPONSE_CHUNK * 2 + 10);
        let parts = responses(3, &text);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|part| part.id == 3));
    }

    #[test]
    fn a_client_must_authenticate_before_running_commands() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let done = AtomicBool::new(false);
        let stop = || done.load(Ordering::SeqCst);
        let execute = |line: &str| format!("ejecutado: {line}");
        thread::scope(|scope| {
            scope.spawn(|| serve(listener, "secreto", &execute, &stop).unwrap());
            let mut client = TcpStream::connect(address).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let read_packet = |client: &mut TcpStream| {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 512];
                loop {
                    if let Ok(Some((packet, _))) = decode(&buffer) {
                        return packet;
                    }
                    let read = client.read(&mut chunk).unwrap();
                    buffer.extend_from_slice(&chunk[..read]);
                }
            };
            let command = RconPacket {
                id: 1,
                kind: SERVERDATA_EXECCOMMAND,
                body: "list".into(),
            };
            client.write_all(&encode(&command)).unwrap();
            assert!(read_packet(&mut client).body.starts_with("Unknown request"));
            client
                .write_all(&encode(&RconPacket {
                    id: 2,
                    kind: SERVERDATA_AUTH,
                    body: "mala".into(),
                }))
                .unwrap();
            assert_eq!(read_packet(&mut client).id, -1);
            client
                .write_all(&encode(&RconPacket {
                    id: 3,
                    kind: SERVERDATA_AUTH,
                    body: "secreto".into(),
                }))
                .unwrap();
            assert_eq!(read_packet(&mut client).id, 3);
            client.write_all(&encode(&command)).unwrap();
            let response = read_packet(&mut client);
            assert_eq!(response.body, "ejecutado: list");
            assert_eq!(response.id, 1);
            done.store(true, Ordering::SeqCst);
        });
    }
}
