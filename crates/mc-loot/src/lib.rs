//! Tablas de botín de vanilla (`net.minecraft.world.level.storage.loot`).
//!
//! - `domain`: tablas, grupos, entradas, condiciones, modificadores y números.
//! - `ports`: lo que el motor necesita de fuera (aleatoriedad y bloques vecinos).
//! - `application`: tirar una tabla con un contexto.
//! - `adapters`: carga desde el data pack (JSON) y un `java.util.Random` compatible.
pub mod adapters;
pub mod application;
pub mod domain;
pub mod ports;
