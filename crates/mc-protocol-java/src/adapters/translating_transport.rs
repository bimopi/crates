//! `Transport` que traduce: envuelve el socket y deja a la sesión hablar solo 26.3.
//!
//! Mira el primer paquete (el handshake, siempre sin comprimir) y decide:
//! - el protocolo del servidor, o la compatibilidad apagada: pasa todo tal cual (la
//!   sesión rechaza con su mensaje los protocolos que no son el suyo);
//! - un protocolo con traducción (26.2, 26.1): traduce cada paquete en los dos sentidos;
//! - un protocolo Java conocido sin traducción, con la compatibilidad encendida: corta
//!   el login con un mensaje que dice qué versiones sí entran.
//!
//! La compresión se sigue igual que en la sesión: se activa con el
//! `LOGIN_COMPRESSION` que manda el servidor, para los dos sentidos.

use std::collections::VecDeque;
use std::io;

use mc_network::domain::java_client_protocol::by_protocol;
use mc_network::ports::{Received, Transport};

use crate::application::framing::{frame, next_packet};
use crate::application::wire::{write_string, Reader, WireError};
use crate::application::{Phase, Translator};
use crate::domain::version::{
    JavaTarget, SERVER_PROTOCOL, SERVER_VERSION_NAME, TRANSLATED_PROTOCOLS,
};

/// Interruptor `enable-java-compatibility` de `server.properties`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JavaCompatibility {
    pub enabled: bool,
}

const LOGIN_COMPRESSION: i32 = 0x03;
const LOGIN_INTENT: i32 = 2;

enum Mode {
    /// Esperando el handshake.
    Detecting,
    Passthrough,
    Translating(Box<Translator>),
    /// Se mandó el rechazo: la conexión se da por cerrada.
    Closing,
}

pub struct TranslatingTransport<T> {
    inner: T,
    compatibility: JavaCompatibility,
    mode: Mode,
    from_client: Vec<u8>,
    to_session: VecDeque<u8>,
    from_session: Vec<u8>,
    /// Umbral de compresión, cuando el servidor ya la activó.
    compression: Option<usize>,
}

impl<T: Transport> TranslatingTransport<T> {
    pub fn new(inner: T, compatibility: JavaCompatibility) -> Self {
        Self {
            inner,
            compatibility,
            mode: Mode::Detecting,
            from_client: Vec::new(),
            to_session: VecDeque::new(),
            from_session: Vec::new(),
            compression: None,
        }
    }

    /// Versión del cliente que se está traduciendo, si se traduce.
    pub fn translated_target(&self) -> Option<JavaTarget> {
        match &self.mode {
            Mode::Translating(translator) => Some(translator.target()),
            _ => None,
        }
    }

    fn take_for_session(&mut self, buf: &mut [u8]) -> usize {
        let count = buf.len().min(self.to_session.len());
        for (slot, byte) in buf.iter_mut().zip(self.to_session.drain(..count)) {
            *slot = byte;
        }
        count
    }

    fn handle_client_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.mode {
            Mode::Passthrough => {
                self.to_session.extend(bytes);
                Ok(())
            }
            Mode::Closing => Ok(()),
            Mode::Detecting => {
                self.from_client.extend_from_slice(bytes);
                self.detect()
            }
            Mode::Translating(_) => {
                self.from_client.extend_from_slice(bytes);
                self.translate_from_client()
            }
        }
    }

    fn detect(&mut self) -> io::Result<()> {
        let Some((packet, _)) = next_packet(&self.from_client, false).map_err(invalid)? else {
            return Ok(());
        };
        let mut reader = Reader::new(&packet);
        let (protocol, intent) = match handshake_fields(&mut reader) {
            Some(fields) => fields,
            None => (SERVER_PROTOCOL, 0),
        };
        let target = JavaTarget::from_protocol(protocol).filter(|_| self.compatibility.enabled);
        if let Some(target) = target {
            self.mode = Mode::Translating(Box::new(Translator::new(target)));
            return self.translate_from_client();
        }
        if self.compatibility.enabled && protocol != SERVER_PROTOCOL && intent == LOGIN_INTENT {
            let reason = rejection_reason(protocol);
            let mut packet = vec![0x00];
            write_string(&mut packet, &text_component(&reason));
            self.inner.write_all(&frame(&packet, None))?;
            self.mode = Mode::Closing;
            self.from_client.clear();
            return Ok(());
        }
        self.mode = Mode::Passthrough;
        self.to_session.extend(self.from_client.drain(..));
        Ok(())
    }

    fn translate_from_client(&mut self) -> io::Result<()> {
        let Mode::Translating(translator) = &mut self.mode else {
            return Ok(());
        };
        loop {
            let compressed = self.compression.is_some();
            let Some((packet, used)) =
                next_packet(&self.from_client, compressed).map_err(invalid)?
            else {
                return Ok(());
            };
            self.from_client.drain(..used);
            // Un paquete del cliente que no se entiende se pierde, sin cortar.
            for translated in translator.serverbound(&packet).unwrap_or_default() {
                self.to_session.extend(frame(&translated, self.compression));
            }
        }
    }

    fn translate_from_session(&mut self) -> io::Result<()> {
        let Mode::Translating(translator) = &mut self.mode else {
            return Ok(());
        };
        let mut out = Vec::new();
        loop {
            let compressed = self.compression.is_some();
            let Some((packet, used)) =
                next_packet(&self.from_session, compressed).map_err(invalid)?
            else {
                break;
            };
            self.from_session.drain(..used);
            if translator.phase() == Phase::Login && is_login_compression(&packet) {
                out.extend(frame(&packet, None));
                let mut reader = Reader::new(&packet);
                let _ = reader.varint();
                let threshold = reader.varint().unwrap_or(0);
                self.compression = usize::try_from(threshold).ok();
                continue;
            }
            for translated in translator.clientbound(&packet).unwrap_or_default() {
                out.extend(frame(&translated, self.compression));
            }
        }
        if out.is_empty() {
            return Ok(());
        }
        self.inner.write_all(&out)
    }
}

impl<T: Transport> Transport for TranslatingTransport<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<Received> {
        if !self.to_session.is_empty() {
            return Ok(Received::Bytes(self.take_for_session(buf)));
        }
        if matches!(self.mode, Mode::Closing) {
            return Ok(Received::Closed);
        }
        let mut chunk = vec![0u8; buf.len().max(1024)];
        match self.inner.read(&mut chunk)? {
            Received::Bytes(count) => {
                self.handle_client_bytes(&chunk[..count])?;
                if self.to_session.is_empty() {
                    if matches!(self.mode, Mode::Closing) {
                        return Ok(Received::Closed);
                    }
                    return Ok(Received::Idle);
                }
                Ok(Received::Bytes(self.take_for_session(buf)))
            }
            other => Ok(other),
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self.mode {
            Mode::Detecting | Mode::Passthrough => self.inner.write_all(bytes),
            Mode::Closing => Ok(()),
            Mode::Translating(_) => {
                self.from_session.extend_from_slice(bytes);
                self.translate_from_session()
            }
        }
    }
}

impl<T> Drop for TranslatingTransport<T> {
    fn drop(&mut self) {
        if let Mode::Translating(translator) = &self.mode {
            if !translator.dropped.is_empty() {
                let list: Vec<String> = translator
                    .dropped
                    .iter()
                    .map(|(name, count)| format!("{name}×{count}"))
                    .collect();
                eprintln!(
                    "[traductor {}] paquetes del servidor sin traducción, no enviados: {}",
                    translator.target().name(),
                    list.join(", ")
                );
            }
        }
    }
}

fn handshake_fields(reader: &mut Reader<'_>) -> Option<(i32, i32)> {
    if reader.varint().ok()? != 0x00 {
        return None;
    }
    let protocol = reader.varint().ok()?;
    reader.string().ok()?;
    reader.take(2).ok()?;
    let intent = reader.varint().ok()?;
    Some((protocol, intent))
}

fn is_login_compression(packet: &[u8]) -> bool {
    Reader::new(packet).varint().ok() == Some(LOGIN_COMPRESSION)
}

fn invalid(error: WireError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Mensaje para un cliente Java que no tiene traducción.
pub fn rejection_reason(protocol: i32) -> String {
    let translated: Vec<&str> = TRANSLATED_PROTOCOLS
        .iter()
        .filter_map(|protocol| JavaTarget::from_protocol(*protocol))
        .map(|target| target.name())
        .collect();
    let client = match by_protocol(protocol) {
        Some(client) => format!("El cliente Java {} (protocolo {protocol})", client.version),
        None => format!("El protocolo Java {protocol}"),
    };
    format!(
        "{client} todavía no tiene traducción. Este servidor es {SERVER_VERSION_NAME} y además deja entrar a Java {}.",
        translated.join(" y ")
    )
}

/// Texto plano como componente JSON del login.
fn text_component(text: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("{{\"text\":\"{escaped}\"}}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::wire::write_varint;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Transporte de memoria: lo que el cliente manda y lo que recibe.
    #[derive(Clone, Default)]
    struct Memory {
        incoming: Rc<RefCell<VecDeque<Vec<u8>>>>,
        written: Rc<RefCell<Vec<u8>>>,
    }

    impl Transport for Memory {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<Received> {
            match self.incoming.borrow_mut().pop_front() {
                Some(bytes) => {
                    buf[..bytes.len()].copy_from_slice(&bytes);
                    Ok(Received::Bytes(bytes.len()))
                }
                None => Ok(Received::Idle),
            }
        }

        fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.written.borrow_mut().extend_from_slice(bytes);
            Ok(())
        }
    }

    fn handshake(protocol: i32, intent: i32) -> Vec<u8> {
        let mut packet = vec![0x00];
        write_varint(&mut packet, protocol);
        write_string(&mut packet, "localhost");
        packet.extend_from_slice(&25565u16.to_be_bytes());
        write_varint(&mut packet, intent);
        frame(&packet, None)
    }

    fn read_all(transport: &mut TranslatingTransport<Memory>) -> Vec<u8> {
        let mut buf = [0u8; 1024];
        let mut out = Vec::new();
        loop {
            match transport.read(&mut buf).unwrap() {
                Received::Bytes(count) => out.extend_from_slice(&buf[..count]),
                _ => return out,
            }
        }
    }

    #[test]
    fn a_native_client_passes_through_untouched() {
        let memory = Memory::default();
        memory.incoming.borrow_mut().push_back(handshake(777, 2));
        let mut transport =
            TranslatingTransport::new(memory.clone(), JavaCompatibility { enabled: true });
        assert_eq!(read_all(&mut transport), handshake(777, 2));
        transport.write_all(&[1, 2, 3]).unwrap();
        assert_eq!(*memory.written.borrow(), vec![1, 2, 3]);
        assert_eq!(transport.translated_target(), None);
    }

    #[test]
    fn a_26_2_client_reaches_the_session_as_26_3() {
        let memory = Memory::default();
        memory.incoming.borrow_mut().push_back(handshake(776, 2));
        let mut transport = TranslatingTransport::new(memory, JavaCompatibility { enabled: true });
        assert_eq!(read_all(&mut transport), handshake(777, 2));
        assert_eq!(transport.translated_target(), Some(JavaTarget::V26_2));
    }

    #[test]
    fn without_compatibility_the_session_sees_the_real_protocol() {
        let memory = Memory::default();
        memory.incoming.borrow_mut().push_back(handshake(776, 2));
        let mut transport = TranslatingTransport::new(memory, JavaCompatibility { enabled: false });
        assert_eq!(read_all(&mut transport), handshake(776, 2));
    }

    #[test]
    fn an_untranslated_client_is_rejected_with_a_clear_message() {
        let memory = Memory::default();
        memory.incoming.borrow_mut().push_back(handshake(769, 2));
        let mut transport =
            TranslatingTransport::new(memory.clone(), JavaCompatibility { enabled: true });
        let mut buf = [0u8; 64];
        assert!(matches!(
            transport.read(&mut buf).unwrap(),
            Received::Closed
        ));
        let written = memory.written.borrow().clone();
        let (packet, _) = next_packet(&written, false).unwrap().unwrap();
        let mut reader = Reader::new(&packet);
        assert_eq!(reader.varint(), Ok(0x00));
        let text = reader.string().unwrap();
        assert!(text.contains("1.21.4"), "{text}");
        assert!(text.contains("26.2 y 26.1"), "{text}");
    }

    #[test]
    fn compression_starts_with_the_server_packet_for_both_sides() {
        let memory = Memory::default();
        memory.incoming.borrow_mut().push_back(handshake(775, 2));
        let mut transport =
            TranslatingTransport::new(memory.clone(), JavaCompatibility { enabled: true });
        read_all(&mut transport);
        // La sesión activa la compresión (umbral 256) y manda un paquete pequeño.
        transport
            .write_all(&frame(&[0x03, 0x80, 0x02], None))
            .unwrap();
        assert_eq!(*memory.written.borrow(), frame(&[0x03, 0x80, 0x02], None));
        assert_eq!(transport.compression, Some(256));
        // Desde ahí el cliente manda marcos comprimidos y la sesión los recibe igual.
        let acknowledged = frame(&[0x03], Some(256));
        memory.incoming.borrow_mut().push_back(acknowledged.clone());
        assert_eq!(read_all(&mut transport), acknowledged);
    }
}
