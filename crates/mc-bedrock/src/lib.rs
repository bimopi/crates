//! Puerta Bedrock (fase 10 del ROADMAP).
//!
//! Lo que hay: el listener UDP con RakNet (ping de la lista de servidores, apertura de
//! conexión, marcos fiables con trozos y acuses) y, en el mismo puerto, NetherNet para
//! los clientes 26.60 o más nuevos (`GET`/`POST /v1/join` por TCP y el juego por WebRTC).
//! La capa de juego (lotes, compresión, ajustes de red y `Login` sin verificar firmas)
//! es la misma en los dos transportes.
//!
//! Lo que hay para jugar: tras el `Login`, `NetherNet` arranca una sesión Java 26.3 con un
//! `BedrockBridge` delante (`adapters/bridge.rs`). El puente inventa el login Java, traduce
//! `StartGame` (con el modo real, no el creativo del login), los chunks con los runtime ids
//! de Bedrock, aparición y movimiento de jugadores, romper/colocar, chat, el inventario del
//! jugador, la vida, las nueve criaturas de tierra, los objetos tirados y el golpe. Los
//! jugadores remotos usan una skin de reserva. El teléfono abre un cofre y mueve objetos
//! entre el cofre y su inventario; la sesión Java guarda esas pilas. Quedan pendientes las
//! animaciones de daño y la barra de hambre. `MC_BEDROCK_TRACE=1` habilita el registro inicial de paquetes
//! NetherNet.
//! Ver `docs/rondas/traduccion-bedrock.md`.
//!
//! Fuentes del formato: la documentación de RakNet de wiki.vg ("Raknet Protocol"),
//! la de Bedrock ("Bedrock Protocol") y el código abierto de Cloudburst Protocol y
//! gophertunnel para los paquetes de juego.

pub mod adapters;
pub mod application;
pub mod domain;

pub use adapters::bridge::BedrockBridge;
pub use adapters::nethernet::{BedrockSessionFactory, NetherNetGateway};
pub use adapters::udp::BedrockGateway;
pub use application::connection::GatewayConfig;
pub use application::translate::PlayConfig;
