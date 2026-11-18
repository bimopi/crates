//! Puerta Bedrock (fase 10 del ROADMAP).
//!
//! Lo que hay: el listener UDP con RakNet (ping de la lista de servidores, apertura de
//! conexión, marcos fiables con trozos y acuses) y, en el mismo puerto, NetherNet para
//! los clientes 26.60 o más nuevos (`GET`/`POST /v1/join` por TCP y el juego por WebRTC).
//! La capa de juego (lotes, compresión, ajustes de red y `Login` sin verificar firmas)
//! es la misma en los dos transportes.
//!
//! Lo que falta para jugar, y que el cliente ve explicado al entrar: `StartGame`,
//! paquetes de recursos, el mundo en subchunks con los estados de bloque de Bedrock,
//! entidades, inventario y la traducción del movimiento y del chat al modelo de 26.3.
//! Ver `docs/rondas/fases-8-10.md`.
//!
//! Fuentes del formato: la documentación de RakNet de wiki.vg ("Raknet Protocol"),
//! la de Bedrock ("Bedrock Protocol") y el código abierto de Cloudburst Protocol y
//! gophertunnel para los paquetes de juego.

pub mod adapters;
pub mod application;
pub mod domain;

pub use adapters::nethernet::NetherNetGateway;
pub use adapters::udp::BedrockGateway;
pub use application::connection::GatewayConfig;
