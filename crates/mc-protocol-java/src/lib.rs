//! Traducción nativa de protocolos Java (fase 10 del ROADMAP).
//!
//! La sesión de `mc-network` solo habla el protocolo de la versión base (26.3, 777).
//! Este crate se pone entre el socket y la sesión: un `Transport` que, para un cliente
//! de una versión anterior con traducción, reescribe cada paquete en los dos sentidos
//! (ids de paquete, campos cambiados, registros sincronizados y los ids de bloques,
//! objetos y entidades). La sesión no sabe que el cliente es de otra versión.
//!
//! - `domain`: versiones traducidas, nombres de paquete por versión y tablas de ids.
//! - `application`: lectura/escritura de bytes, marcos y la traducción por paquete.
//! - `adapters`: el `Transport` traductor que envuelve al de verdad.
//!
//! Fuentes de los cambios de protocolo: el código de ViaVersion (paquetes y cambios
//! de campos entre 26.1, 26.2 y 26.3, `protocols/v26_1to26_2` y `v26_2to26_3`) y
//! ViaVersion/Mappings y misode/mcmeta para las tablas de ids
//! (`tools/gen_java_protocol_tables.py`). Ver `docs/rondas/fases-8-10.md`.

pub mod adapters;
pub mod application;
pub mod domain;

pub use adapters::translating_transport::{JavaCompatibility, TranslatingTransport};
pub use domain::version::{JavaTarget, TRANSLATED_PROTOCOLS};
