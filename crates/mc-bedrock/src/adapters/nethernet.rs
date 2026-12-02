//! Señalización NetherNet en TCP y juego por WebRTC.
//!
//! Desde Bedrock 26.60 el cliente, al añadir un servidor por dirección, pide
//! `GET /v1/join` y manda la oferta SDP con `POST /v1/join/<id>`. El juego va
//! por un canal de datos, sin el `0xFE` de RakNet. La capa de juego es la misma:
//! ajustes de red, login sin verificar firmas y, a partir de ahí, el puente que
//! arranca una sesión Java 26.3 con `BedrockBridge` delante.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::runtime::Runtime;
use tokio_nethernet::endpoint::{Handler, Status};
use tokio_nethernet::{
    Message, NetherNetListener, NetherNetListenerConfig, NetherNetStream, TransportConfig,
};

use crate::adapters::bridge::BedrockBridge;
use crate::application::bytes::Bytes;
use crate::application::connection::{reply, GatewayConfig};
use crate::application::game::{decode_packets, encode_packets, play_status};
use crate::application::login::parse_login;
use crate::application::translate::PlayConfig;
use crate::domain::raknet::{COMPRESSION_NONE, DISCONNECT, LOGIN, REQUEST_NETWORK_SETTINGS};

/// Arranca la sesión Java de un jugador Bedrock. La implementa `mc-server`, que tiene el
/// mundo, el difusor y los registros; `mc-bedrock` no conoce la simulación.
pub type BedrockSessionFactory = Arc<dyn Fn(BedrockBridge, Option<String>) + Send + Sync>;

pub struct NetherNetGateway {
    address: SocketAddr,
    config: GatewayConfig,
    factory: BedrockSessionFactory,
}

impl NetherNetGateway {
    pub fn new(address: SocketAddr, config: GatewayConfig, factory: BedrockSessionFactory) -> Self {
        Self {
            address,
            config,
            factory,
        }
    }

    /// Atiende la señalización y las sesiones hasta que `stop` lo pida.
    /// `log` es `server_log::info`: una función, para poder llamarla desde los hilos de Tokio.
    pub fn run(self, stop: impl Fn() -> bool, log: fn(&str)) {
        let runtime = match Runtime::new() {
            Ok(runtime) => runtime,
            Err(error) => {
                log(&format!(
                    "no se pudo crear el runtime de NetherNet: {error}"
                ));
                return;
            }
        };
        runtime.block_on(async move {
            let handler = match Handler::serve(self.address).await {
                Ok(handler) => handler,
                Err(error) => {
                    log(&format!(
                        "no se pudo abrir NetherNet en TCP {}: {error}",
                        self.address
                    ));
                    return;
                }
            };
            let bound = handler.local_addr().unwrap_or(self.address);
            if let Err(error) = handler.set_status(status(&self.config)) {
                log(&format!(
                    "no se pudo publicar el estado de NetherNet: {error}"
                ));
            }
            log(&format!(
                "puerta NetherNet en TCP {bound}: los clientes 26.60 o más nuevos entran por aquí"
            ));
            let mut listener = NetherNetListener::bind_with_signaling(
                Arc::clone(&handler),
                NetherNetListenerConfig {
                    // El cliente no manda candidatos `.local`; no hace falta el socket de mDNS.
                    transport: TransportConfig {
                        resolve_mdns: false,
                        ..TransportConfig::default()
                    },
                    ..NetherNetListenerConfig::default()
                },
            );
            let config = self.config;
            let factory = self.factory;
            loop {
                if stop() {
                    handler.close();
                    break;
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {}
                    accepted = listener.accept() => {
                        match accepted {
                            Ok(stream) => {
                                let config = config.clone();
                                let factory = Arc::clone(&factory);
                                tokio::spawn(async move {
                                    session(stream, &config, factory, log).await;
                                });
                            }
                            Err(error) => {
                                log(&format!("la puerta NetherNet se cerró: {error}"));
                                handler.close();
                                break;
                            }
                        }
                    }
                }
            }
        });
    }
}

fn status(config: &GatewayConfig) -> Status {
    Status {
        server_name: config.motd.clone(),
        protocol: i64::from(config.advertised_protocol),
        version: config.advertised_version.clone(),
        level_name: "Crate".to_owned(),
        player_count: 0,
        max_player_count: i64::from(config.max_players),
        game_type: 0,
    }
}

async fn session(
    mut stream: NetherNetStream,
    config: &GatewayConfig,
    factory: BedrockSessionFactory,
    log: fn(&str),
) {
    let mut compression = false;
    let mut bridge: Option<BedrockBridge> = None;
    let mut sent = 0u64;
    let mut last_sent = None;
    let trace_packets = std::env::var_os("MC_BEDROCK_TRACE").is_some();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    'session: loop {
        tokio::select! {
            outgoing = out_rx.recv() => {
                let Some(bytes) = outgoing else { break };
                let len = bytes.len();
                let id = uncompressed_packet_id(&bytes);
                let trace = trace_packets && sent < 64;
                let ids = trace.then(|| decode_packets(&bytes, true, false).ok().map(|packets| {
                    packets.into_iter().map(|p| (p.id, p.body.len())).collect::<Vec<_>>()
                }));
                if let Err(error) = stream
                    .send(Message::reliable(bytes::Bytes::from(bytes)))
                    .await
                {
                    log(&format!("NetherNet: fallo al enviar lote de {len} bytes: {error}"));
                    break;
                }
                sent += 1;
                last_sent = Some((len, id));
                if let Some(ids) = ids {
                    log(&format!("NetherNet TX #{sent}: {len} bytes, (id, cuerpo) {ids:?}"));
                }
            }
            incoming = stream.next() => {
                let Some(incoming) = incoming else {
                    log(&format!("NetherNet: fin del stream; {sent} lotes enviados, último (bytes, id) {last_sent:?}"));
                    break;
                };
                let message = match incoming {
                    Ok(message) => message,
                    Err(error) => {
                        log(&format!("NetherNet cerró la conexión: {error}; {sent} lotes enviados, último (bytes, id) {last_sent:?}"));
                        break;
                    }
                };
                let packets = match decode_packets(&message.buffer, compression, false) {
                    Ok(packets) => packets,
                    Err(_) => {
                        log("NetherNet: lote ilegible");
                        break;
                    }
                };
                for packet in packets {
                    if trace_packets && sent < 64 && packet.id != crate::application::play::ids::PLAYER_AUTH_INPUT {
                        log(&format!("NetherNet RX: id {}, cuerpo {} bytes", packet.id, packet.body.len()));
                    }
                    match packet.id {
                        DISCONNECT if bridge.is_some() => {
                            let reason = Bytes::new(&packet.body).var_u32().ok()
                                .map(|n| ((n >> 1) as i32) ^ -((n & 1) as i32));
                            log(&format!("Bedrock: el cliente pidió desconectar, razón {reason:?}; último (bytes, id) {last_sent:?}"));
                            break 'session;
                        }
                        REQUEST_NETWORK_SETTINGS => {
                            let Some(reply) = reply(&packet, config, compression) else { continue };
                            compression = reply.compression;
                            if let Some(note) = &reply.note {
                                log(note);
                            }
                            let bytes = encode_packets(&reply.packets, reply.compress, false);
                            if stream
                                .send(Message::reliable(bytes::Bytes::from(bytes)))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                        LOGIN => {
                            let login = parse_login(&packet.body).ok();
                            let name = login
                                .as_ref()
                                .and_then(|login| login.name.clone())
                                .unwrap_or_else(|| "Bedrock".to_owned());
                            let protocol = login.as_ref().map(|login| login.protocol).unwrap_or(0);
                            log(&format!("Bedrock: {name} (protocolo {protocol}) conectó; arrancando la sesión"));
                            let play_config = PlayConfig {
                                seed: config.seed,
                                level_name: config.level_name.clone(),
                                difficulty: config.difficulty,
                                view_distance: 4,
                            };
                            let distance = play_config.view_distance;
                            let new_bridge = BedrockBridge::new(None, out_tx.clone(), play_config);
                            new_bridge.begin_login(&name, distance);
                            // PlayStatus de éxito: el cliente sale de la pantalla de conexión.
                            let _ = out_tx.send(encode_packets(&[play_status(0)], true, false));
                            let factory = Arc::clone(&factory);
                            let to_session = new_bridge.clone();
                            std::thread::spawn(move || factory(to_session, None));
                            bridge = Some(new_bridge);
                        }
                        _ => {
                            if let Some(bridge) = &bridge {
                                bridge.push_packets(std::slice::from_ref(&packet));
                                for note in bridge.take_notes() {
                                    log(&note);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(bridge) = &bridge {
        for note in bridge.take_notes() {
            log(&note);
        }
        for (id, count) in bridge.ignored() {
            log(&format!(
                "traducción: {count} paquetes Bedrock ignorados (id {id})"
            ));
        }
        bridge.close();
    }
    let _ = stream.close().await;
}

/// Identifica paquetes de control pequeños sin volver a descomprimir cada chunk.
fn uncompressed_packet_id(batch: &[u8]) -> Option<u32> {
    let mut bytes = Bytes::new(batch);
    if bytes.u8().ok()? != COMPRESSION_NONE {
        return None;
    }
    let length = bytes.var_u32().ok()? as usize;
    let header = Bytes::new(bytes.take(length).ok()?).var_u32().ok()?;
    Some(header & 0x3ff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    fn no_runner() -> BedrockSessionFactory {
        Arc::new(|_bridge, _peer| {})
    }

    #[test]
    fn el_ultimo_id_de_control_no_requiere_descomprimir_el_lote() {
        use crate::application::game::GamePacket;

        let small = GamePacket {
            id: 313,
            body: vec![0],
        };
        let large = GamePacket {
            id: 162,
            body: vec![0; 1024],
        };
        assert_eq!(
            uncompressed_packet_id(&encode_packets(&[small], true, false)),
            Some(313)
        );
        assert_eq!(
            uncompressed_packet_id(&encode_packets(&[large], true, false)),
            None
        );
        assert_eq!(uncompressed_packet_id(&[COMPRESSION_NONE, 2, 12]), None);
    }

    #[tokio::test]
    async fn the_join_page_announces_protocol_2225() {
        let gateway = NetherNetGateway::new(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            GatewayConfig::new("Crate", 20, 19132, "26.3"),
            no_runner(),
        );
        let handler = Handler::serve(gateway.address).await.unwrap();
        handler.set_status(status(&gateway.config)).unwrap();
        let address = handler.local_addr().unwrap();
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream
            .write_all(b"GET /v1/join HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut body = Vec::new();
        stream.read_to_end(&mut body).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("\"protocol\":2225"), "{text}");
        assert!(text.contains("\"version\":\"1.26.62\""), "{text}");
        handler.close();
    }
}
