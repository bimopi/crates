impl<'a, T, P, E, R, B, D, S> Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    fn broadcast_except(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        self.broadcaster.broadcast_except(
            self.subscription.unwrap_or(u64::MAX),
            frame::encode(&payload),
        );
        Ok(())
    }

    fn message_local(&mut self, text: &str) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::SystemChat {
            text: text.to_owned(),
        })
    }

    fn broadcast_system(&mut self, text: String) -> Result<(), SessionError> {
        let payload =
            packet::encode_clientbound(&ClientboundPacket::SystemChat { text }, self.encoder)?;
        // El chat llega a todas las dimensiones.
        self.broadcast_everywhere(frame::encode(&payload));
        Ok(())
    }

    fn broadcast_packet(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        self.broadcaster.broadcast(frame::encode(&payload));
        Ok(())
    }

    fn difficulty(&self) -> i32 {
        self.world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .difficulty()
    }

    fn registry_index(&self, registry: &str, entry: &str) -> Result<i32, SessionError> {
        self.catalog
            .registries
            .iter()
            .find(|candidate| candidate.key == registry)
            .and_then(|candidate| candidate.entry_ids.iter().position(|id| id == entry))
            .map(|index| index as i32)
            .ok_or_else(|| SessionError::MissingRegistryEntry {
                registry: registry.to_owned(),
                entry: entry.to_owned(),
            })
    }

    fn keep_alive_if_due(&mut self) -> Result<(), SessionError> {
        if self.state != ProtocolState::Play {
            return Ok(());
        }
        if let Some(sent) = self.keep_alive_pending {
            if sent.elapsed() >= KEEP_ALIVE_TIMEOUT {
                return Err(SessionError::Io(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "el cliente no responde al keepalive",
                )));
            }
            // No cambiar el id mientras se espera: la respuesta anterior sigue siendo válida.
            return Ok(());
        }
        if self.last_keep_alive.elapsed() < KEEP_ALIVE_INTERVAL {
            return Ok(());
        }
        self.keep_alive_id += 1;
        self.last_keep_alive = Instant::now();
        self.keep_alive_pending = Some(self.last_keep_alive);
        self.send(&ClientboundPacket::KeepAlive {
            id: self.keep_alive_id,
        })
    }

    fn send(&mut self, packet: &ClientboundPacket) -> Result<(), SessionError> {
        let payload = packet::encode_clientbound(packet, self.encoder)?;
        let frame = self.frame_for(&payload);
        self.transport.write_all(&frame)?;
        Ok(())
    }

    /// Enmarca un paquete según la conexión: comprimido desde `set_compression`.
    fn frame_for(&self, payload: &[u8]) -> Vec<u8> {
        if self.compression {
            frame::encode_compressed(payload)
        } else {
            frame::encode(payload)
        }
    }

    /// Lee el siguiente marco de entrada, comprimido o no según la conexión.
    fn next_frame(&self, buffer: &[u8]) -> Result<Option<(Vec<u8>, usize)>, CodecError> {
        if self.compression {
            frame::decode_compressed(buffer)
        } else {
            frame::decode(buffer)
        }
    }
}

#[cfg(test)]
mod keep_alive_tests {
    use super::*;
    use crate::adapters::{
        json::StdJsonEncoder, local_chat::LocalChat, offline_profiles::OfflineProfiles,
        players::InMemoryPlayers, static_status::StaticStatus,
    };

    #[derive(Default)]
    struct TransportLog(Vec<Vec<u8>>);

    impl Transport for TransportLog {
        fn read(&mut self, _: &mut [u8]) -> io::Result<Received> {
            Ok(Received::Idle)
        }

        fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.0.push(bytes.to_vec());
            Ok(())
        }
    }

    struct NoSave;

    impl PlayerStore for NoSave {
        fn load(&self, _: &str) -> Option<StoredPlayer> {
            None
        }

        fn save(&self, _: &str, _: StoredPlayer) {}
    }

    #[test]
    fn accepts_the_original_keepalive_reply_after_a_send_interval() {
        let status = StaticStatus::new(crate::domain::ServerStatus {
            description: String::new(), favicon: None, players: None, version: None,
            enforces_secure_chat: false,
        });
        let catalog = RegistryCatalog { registries: Vec::new(), tags: Vec::new() };
        let world = Mutex::new(WorldState::flat());
        let chat = LocalChat::default();
        let players = InMemoryPlayers::default();
        let mut session = Session::new(
            TransportLog::default(), &status, &StdJsonEncoder, &OfflineProfiles, &catalog,
            GameVersion::VANILLA_26_3, &world, &chat, &players, &NoSave, PathBuf::new(), 0,
        );
        session.state = ProtocolState::Play;
        session.last_keep_alive -= KEEP_ALIVE_INTERVAL;
        session.keep_alive_if_due().unwrap();
        let id = session.keep_alive_id;
        assert_eq!(session.transport.0.len(), 1);

        session.last_keep_alive -= KEEP_ALIVE_INTERVAL;
        session.keep_alive_pending = Some(session.last_keep_alive);
        session.keep_alive_if_due().unwrap();
        assert_eq!(session.transport.0.len(), 1);
        assert_eq!(session.keep_alive_id, id);
        session.handle(ServerboundPacket::KeepAlive { id: id + 1 }).unwrap();
        assert!(session.keep_alive_pending.is_some());
        session.handle(ServerboundPacket::KeepAlive { id }).unwrap();
        assert!(session.keep_alive_pending.is_none());
    }
}
