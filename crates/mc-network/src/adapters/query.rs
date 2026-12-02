//! Query (`net.minecraft.server.rcon.thread.QueryThreadGs4`): el protocolo GameSpy 4
//! por UDP que usan las webs de estado. Primero un saludo que da una ficha
//! (`challenge`) a esa dirección y luego la petición de estado básica o completa.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const MAGIC: [u8; 2] = [0xfe, 0xfd];
const TYPE_HANDSHAKE: u8 = 9;
const TYPE_STAT: u8 = 0;
/// Una ficha vale 30 s (`QueryThreadGs4.pruneChallenges`).
const CHALLENGE_LIFETIME: Duration = Duration::from_secs(30);

/// Lo que Query cuenta del servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryInfo {
    pub motd: String,
    pub version: String,
    pub map: String,
    pub players: Vec<String>,
    pub max_players: i32,
    pub port: u16,
    pub ip: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryRequest {
    Handshake {
        session: i32,
    },
    Stat {
        session: i32,
        challenge: i32,
        full: bool,
    },
}

pub fn parse_request(packet: &[u8]) -> Option<QueryRequest> {
    if packet.len() < 7 || packet[..2] != MAGIC {
        return None;
    }
    let session = i32::from_be_bytes([packet[3], packet[4], packet[5], packet[6]]);
    match packet[2] {
        TYPE_HANDSHAKE => Some(QueryRequest::Handshake { session }),
        TYPE_STAT if packet.len() >= 11 => Some(QueryRequest::Stat {
            session,
            challenge: i32::from_be_bytes([packet[7], packet[8], packet[9], packet[10]]),
            // La petición completa trae 4 bytes de relleno detrás de la ficha.
            full: packet.len() >= 15,
        }),
        _ => None,
    }
}

fn header(kind: u8, session: i32) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(&session.to_be_bytes());
    out
}

fn push_text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
    out.push(0);
}

pub fn handshake_response(session: i32, challenge: i32) -> Vec<u8> {
    let mut out = header(TYPE_HANDSHAKE, session);
    push_text(&mut out, &challenge.to_string());
    out
}

pub fn basic_response(session: i32, info: &QueryInfo) -> Vec<u8> {
    let mut out = header(TYPE_STAT, session);
    push_text(&mut out, &info.motd);
    push_text(&mut out, "SMP");
    push_text(&mut out, &info.map);
    push_text(&mut out, &info.players.len().to_string());
    push_text(&mut out, &info.max_players.to_string());
    out.extend_from_slice(&info.port.to_le_bytes());
    push_text(&mut out, &info.ip);
    out
}

pub fn full_response(session: i32, info: &QueryInfo) -> Vec<u8> {
    let mut out = header(TYPE_STAT, session);
    out.extend_from_slice(b"splitnum\0\x80\0");
    let fields = [
        ("hostname", info.motd.clone()),
        ("gametype", "SMP".to_owned()),
        ("game_id", "MINECRAFT".to_owned()),
        ("version", info.version.clone()),
        ("plugins", String::new()),
        ("map", info.map.clone()),
        ("numplayers", info.players.len().to_string()),
        ("maxplayers", info.max_players.to_string()),
        ("hostport", info.port.to_string()),
        ("hostip", info.ip.clone()),
    ];
    for (key, value) in fields {
        push_text(&mut out, key);
        push_text(&mut out, &value);
    }
    out.push(0);
    out.extend_from_slice(b"\x01player_\0\0");
    for player in &info.players {
        push_text(&mut out, player);
    }
    out.push(0);
    out
}

/// Fichas por dirección, con su caducidad.
#[derive(Default)]
pub struct Challenges {
    issued: HashMap<SocketAddr, (i32, Instant)>,
    seed: u64,
}

impl Challenges {
    pub fn issue(&mut self, peer: SocketAddr, now: Instant) -> i32 {
        self.issued
            .retain(|_, (_, at)| now.duration_since(*at) < CHALLENGE_LIFETIME);
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407)
            ^ u64::from(now.elapsed().subsec_nanos());
        let challenge = ((self.seed >> 33) as i32) & 0x00ff_ffff;
        self.issued.insert(peer, (challenge, now));
        challenge
    }

    pub fn valid(&self, peer: SocketAddr, challenge: i32, now: Instant) -> bool {
        self.issued.get(&peer).is_some_and(|(issued, at)| {
            *issued == challenge && now.duration_since(*at) < CHALLENGE_LIFETIME
        })
    }
}

/// Bucle de Query: responde hasta que `stop` sea verdadero.
pub fn serve(
    socket: UdpSocket,
    info: &(dyn Fn() -> QueryInfo + Sync),
    stop: &(dyn Fn() -> bool + Sync),
) -> io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
    let mut challenges = Challenges::default();
    let mut buffer = [0u8; 1460];
    while !stop() {
        let (read, peer) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                continue
            }
            // Windows avisa con un error de "conexión restablecida" si el otro cerró.
            Err(_) => continue,
        };
        let now = Instant::now();
        let response = match parse_request(&buffer[..read]) {
            Some(QueryRequest::Handshake { session }) => {
                handshake_response(session, challenges.issue(peer, now))
            }
            Some(QueryRequest::Stat {
                session,
                challenge,
                full,
            }) if challenges.valid(peer, challenge, now) => {
                if full {
                    full_response(session, &info())
                } else {
                    basic_response(session, &info())
                }
            }
            _ => continue,
        };
        let _ = socket.send_to(&response, peer);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn info() -> QueryInfo {
        QueryInfo {
            motd: "Hola".to_owned(),
            version: "26.3".to_owned(),
            map: "world".to_owned(),
            players: vec!["Steve".to_owned()],
            max_players: 20,
            port: 25565,
            ip: "127.0.0.1".to_owned(),
        }
    }

    #[test]
    fn requests_parse_and_responses_follow_gamespy4() {
        assert_eq!(
            parse_request(&[0xfe, 0xfd, 9, 0, 0, 0, 1]),
            Some(QueryRequest::Handshake { session: 1 })
        );
        assert_eq!(
            parse_request(&[0xfe, 0xfd, 0, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 0]),
            Some(QueryRequest::Stat {
                session: 1,
                challenge: 5,
                full: true
            })
        );
        assert_eq!(parse_request(&[0, 0, 9, 0, 0, 0, 1]), None);
        assert_eq!(
            handshake_response(1, 42),
            vec![9, 0, 0, 0, 1, b'4', b'2', 0]
        );
        let basic = basic_response(1, &info());
        assert!(
            basic.ends_with(&[0xdd, 0x63, b'1', b'2', b'7', b'.', b'0', b'.', b'0', b'.', b'1', 0])
        );
        let full = full_response(1, &info());
        assert!(full.windows(9).any(|window| window == b"MINECRAFT"));
        assert!(full.ends_with(b"\x01player_\0\0Steve\0\0"));
    }

    #[test]
    fn a_stat_needs_a_fresh_challenge() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        let done = AtomicBool::new(false);
        let stop = || done.load(Ordering::SeqCst);
        std::thread::scope(|scope| {
            scope.spawn(|| serve(socket, &info, &stop).unwrap());
            let client = UdpSocket::bind("127.0.0.1:0").unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            client
                .send_to(&[0xfe, 0xfd, 9, 0, 0, 0, 7], address)
                .unwrap();
            let mut buffer = [0u8; 1460];
            let (read, _) = client.recv_from(&mut buffer).unwrap();
            let token: i32 = std::str::from_utf8(&buffer[5..read - 1])
                .unwrap()
                .parse()
                .unwrap();
            let mut stat = vec![0xfe, 0xfd, 0, 0, 0, 0, 7];
            stat.extend_from_slice(&token.to_be_bytes());
            client.send_to(&stat, address).unwrap();
            let (read, _) = client.recv_from(&mut buffer).unwrap();
            assert_eq!(&buffer[..read], basic_response(7, &info()).as_slice());
            done.store(true, Ordering::SeqCst);
        });
    }
}
