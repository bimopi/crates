//! Señalización NetherNet en TCP y juego por WebRTC.
//!
//! Desde Bedrock 26.60 el cliente, al añadir un servidor por dirección, pide
//! `GET /v1/join` y manda la oferta SDP con `POST /v1/join/<id>`. El juego va
//! por un canal de datos, sin el `0xFE` de RakNet. La capa de juego es la misma:
//! ajustes de red y, en el login, el aviso de que el mundo aún no se traduce.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::runtime::Runtime;
use tokio_nethernet::endpoint::{Handler, Status};
use tokio_nethernet::{
    Message, NetherNetListener, NetherNetListenerConfig, NetherNetStream, TransportConfig,
};

use crate::application::connection::{reply, GatewayConfig};
use crate::application::game::{decode_packets, encode_packets};

pub struct NetherNetGateway {
    address: SocketAddr,
    config: GatewayConfig,
}

impl NetherNetGateway {
    pub fn new(address: SocketAddr, config: GatewayConfig) -> Self {
        Self { address, config }
    }

    /// Atiende la señalización y las sesiones hasta que `stop` lo pida.
    /// `log` es `server_log::info`: una función, para poder llamarla desde los hilos de Tokio.
    pub fn run(self, stop: impl Fn() -> bool, log: fn(&str)) {
        let runtime = match Runtime::new() {
            Ok(runtime) => runtime,
            Err(error) => {
                log(&format!("no se pudo crear el runtime de NetherNet: {error}"));
                return;
            }
        };
        runtime.block_on(async move {
            let handler = match Handler::serve(self.address).await {
                Ok(handler) => handler,
                Err(error) => {
                    log(&format!("no se pudo abrir NetherNet en TCP {}: {error}", self.address));
                    return;
                }
            };
            let bound = handler.local_addr().unwrap_or(self.address);
            if let Err(error) = handler.set_status(status(&self.config)) {
                log(&format!("no se pudo publicar el estado de NetherNet: {error}"));
            }
            log(&format!(
                "puerta NetherNet en TCP {bound}: los clientes 26.60 o más nuevos entran por aquí; el mundo aún no se traduce"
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
                                tokio::spawn(async move {
                                    session(stream, &config, log).await;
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

async fn session(mut stream: NetherNetStream, config: &GatewayConfig, log: fn(&str)) {
    let mut compression = false;
    loop {
        let Some(incoming) = stream.next().await else {
            break;
        };
        let message = match incoming {
            Ok(message) => message,
            Err(error) => {
                log(&format!("NetherNet cerró la conexión: {error}"));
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
        let mut closing = false;
        for packet in packets {
            let Some(reply) = reply(&packet, config, compression) else {
                continue;
            };
            compression = reply.compression;
            if let Some(note) = reply.note {
                log(&note);
            }
            if !reply.packets.is_empty() {
                let bytes = encode_packets(&reply.packets, reply.compress, false);
                if let Err(error) = stream.send(Message::reliable(bytes::Bytes::from(bytes))).await {
                    log(&format!("NetherNet no pudo responder: {error}"));
                    closing = true;
                    break;
                }
            }
            if reply.close {
                closing = true;
                break;
            }
        }
        if closing {
            break;
        }
    }
    let _ = stream.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn the_join_page_announces_protocol_2225() {
        let gateway = NetherNetGateway::new(
            SocketAddr::from(([127, 0, 0, 1], 0)),
            GatewayConfig::new("Crate", 20, 19132, "26.3"),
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
