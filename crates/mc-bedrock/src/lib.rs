//! Puerta Bedrock (fase 10 del ROADMAP).
//!
//! Lo que hay: el listener UDP con RakNet (ping de la lista de servidores, apertura de
//! conexión, marcos fiables con trozos y acuses), la capa de juego (lotes `0xFE`,
//! compresión), los ajustes de red y el `Login` sin cuenta (se lee el nombre del
//! jugador de los JWT, sin verificar firmas: modo offline como el Java).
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

pub use adapters::udp::BedrockGateway;
pub use application::connection::GatewayConfig;
