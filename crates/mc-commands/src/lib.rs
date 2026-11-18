//! Comandos del servidor: el motor de Brigadier (árbol, lectura, ejecución,
//! autocompletado y descripción al cliente) y los tipos que usan los comandos de vanilla.
//! No depende de la red ni del mundo: quien ejecuta implementa `CommandSource`.

pub mod adapters;
pub mod application;
pub mod domain;
pub mod ports;
