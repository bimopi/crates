const PLAYER_TRACK_INTERVAL: Duration = Duration::from_millis(50);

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
    fn track_players_if_due(&mut self) -> Result<(), SessionError> {
        let now = Instant::now();
        if !self.next_player_tracking.is_some_and(|next| now >= next)
            || self.awaiting_teleport.is_some()
        {
            return Ok(());
        }
        self.next_player_tracking = Some(now + PLAYER_TRACK_INTERVAL);
        self.refresh_visible_players()
    }

    /// Da de alta al jugador cuando el observador recibe su chunk, no solo al login.
    /// La misma instantánea da el punto de partida y los deltas: un cliente no tiene
    /// que recibir movimientos de un actor que nunca vio aparecer.
    fn refresh_visible_players(&mut self) -> Result<(), SessionError> {
        let current: HashMap<_, _> = self
            .entities
            .snapshot()
            .into_iter()
            .filter(|player| {
                player.entity_id != self.entity_id
                    && player.tracking_epoch.is_some()
                    && self.same_dimension(player.entity_id)
                    && self
                        .loaded_chunks
                        .contains(&(chunk_coord(player.x), chunk_coord(player.z)))
            })
            .map(|player| (player.entity_id, player))
            .collect();

        let removed: Vec<_> = self
            .visible_players
            .iter()
            .filter_map(|(&id, old)| {
                current
                    .get(&id)
                    .is_none_or(|new| new.tracking_epoch != old.tracking_epoch)
                    .then_some(id)
            })
            .collect();
        for id in &removed {
            self.visible_players.remove(id);
        }
        if !removed.is_empty() {
            self.send(&ClientboundPacket::RemoveEntities { ids: removed })?;
        }

        for (id, player) in current {
            if let Some(old) = self.visible_players.remove(&id) {
                self.send_player_movement(&old, &player)?;
                if old.held != player.held
                    || old.offhand != player.offhand
                    || old.armor != player.armor
                {
                    self.send_player_equipment(&player)?;
                }
            } else {
                // Java necesita el perfil antes de AddEntity. Un alta directa no
                // depende de que ya se haya vaciado la cola de la lista global.
                self.send_server(ServerPacket::PlayerInfoUpdate {
                    actions: info_actions::ADD_PLAYER
                        | info_actions::UPDATE_GAME_MODE
                        | info_actions::UPDATE_LISTED
                        | info_actions::UPDATE_LATENCY,
                    entries: vec![self.remote_player_info(&player)],
                })?;
                self.send(&ClientboundPacket::AddPlayerEntity {
                    entity_id: id,
                    uuid: player.uuid,
                    x: player.x,
                    y: player.y,
                    z: player.z,
                    yaw: player.yaw,
                    pitch: player.pitch,
                })?;
                if !player.held.is_empty()
                    || !player.offhand.is_empty()
                    || player.armor.iter().any(|stack| !stack.is_empty())
                {
                    self.send_player_equipment(&player)?;
                }
            }
            self.visible_players.insert(id, player);
        }
        Ok(())
    }

    fn clear_visible_players(&mut self) -> Result<(), SessionError> {
        if self.visible_players.is_empty() {
            return Ok(());
        }
        let ids = self.visible_players.drain().map(|(id, _)| id).collect();
        self.send(&ClientboundPacket::RemoveEntities { ids })
    }

    fn send_player_equipment(&mut self, player: &PlayerSnapshot) -> Result<(), SessionError> {
        self.send(&ClientboundPacket::SetEquipment {
            entity_id: player.entity_id,
            slots: vec![
                (0, player.held),
                (1, player.offhand),
                (2, player.armor[0]),
                (3, player.armor[1]),
                (4, player.armor[2]),
                (5, player.armor[3]),
            ],
        })
    }

    fn send_player_movement(
        &mut self,
        old: &PlayerSnapshot,
        new: &PlayerSnapshot,
    ) -> Result<(), SessionError> {
        let entity_id = new.entity_id;
        let (yaw, pitch, on_ground) = (new.yaw, new.pitch, new.on_ground);
        let yaw_changed = entity::pack_degrees(old.yaw) != entity::pack_degrees(yaw);
        let rotation_changed =
            yaw_changed || entity::pack_degrees(old.pitch) != entity::pack_degrees(pitch);
        let motion = match entity::try_linear_delta(old.position(), new.position()) {
            Some((0, 0, 0)) if !rotation_changed && old.on_ground == on_ground => return Ok(()),
            Some((0, 0, 0)) => ClientboundPacket::MoveEntityRot {
                entity_id,
                yaw,
                pitch,
                on_ground,
            },
            Some(delta) if rotation_changed => ClientboundPacket::MoveEntityPosRot {
                entity_id,
                delta,
                yaw,
                pitch,
                on_ground,
            },
            Some(delta) => ClientboundPacket::MoveEntityPos {
                entity_id,
                delta,
                on_ground,
            },
            None => ClientboundPacket::SyncEntityPosition {
                entity_id,
                x: new.x,
                y: new.y,
                z: new.z,
                yaw,
                pitch,
                on_ground,
            },
        };
        self.send(&motion)?;
        if yaw_changed {
            self.send(&ClientboundPacket::RotateHead { entity_id, yaw })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod player_tracking_tests {
    use super::*;
    use crate::adapters::{
        json::StdJsonEncoder, local_chat::LocalChat, offline_profiles::OfflineProfiles,
        players::InMemoryPlayers, static_status::StaticStatus,
    };
    use crate::application::codec::reader::Reader;

    #[derive(Default)]
    struct Wire(Vec<Vec<u8>>);

    impl Transport for Wire {
        fn read(&mut self, _: &mut [u8]) -> io::Result<Received> {
            Ok(Received::Idle)
        }

        fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.0.push(frame::decode(bytes).unwrap().unwrap().0);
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

    fn player(id: i32, name: &str, x: f64) -> PlayerSnapshot {
        PlayerSnapshot {
            entity_id: id,
            uuid: OfflineProfiles.offline_profile(name).id,
            name: name.to_owned(),
            x,
            y: 64.0,
            z: 4.0,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
            tracking_epoch: Some(0),
            held: ItemStack::empty(),
            offhand: ItemStack::empty(),
            armor: [ItemStack::empty(); 4],
        }
    }

    #[test]
    fn both_observers_receive_the_profile_and_player_when_the_chunk_arrives() {
        let status = StaticStatus::new(crate::domain::ServerStatus {
            description: String::new(),
            favicon: None,
            players: None,
            version: None,
            enforces_secure_chat: false,
        });
        let catalog = RegistryCatalog {
            registries: Vec::new(),
            tags: Vec::new(),
        };
        let world = Mutex::new(WorldState::default());
        let chat = LocalChat::default();
        let players = InMemoryPlayers::default();
        let make_session = || {
            Session::new(
                Wire::default(),
                &status,
                &StdJsonEncoder,
                &OfflineProfiles,
                &catalog,
                GameVersion::VANILLA_26_3,
                &world,
                &chat,
                &players,
                &NoSave,
                PathBuf::new(),
                0,
            )
        };
        let mut java = make_session();
        java.entity_id = 2;
        let mut bedrock = make_session();
        bedrock.entity_id = 3;
        let native = player(2, "Java", -10.0);
        let bridged = player(3, "Bedrock", 18.0);
        players.register(native.clone());
        players.register(bridged.clone());
        java.loaded_chunks.insert((-1, 0));
        bedrock.loaded_chunks.insert((1, 0));
        java.refresh_visible_players().unwrap();
        bedrock.refresh_visible_players().unwrap();
        assert!(java.transport.0.is_empty() && bedrock.transport.0.is_empty());

        java.loaded_chunks.insert((1, 0));
        bedrock.loaded_chunks.insert((-1, 0));
        for (observer, other) in [(&mut java, &bridged), (&mut bedrock, &native)] {
            observer.refresh_visible_players().unwrap();
            let frames = std::mem::take(&mut observer.transport.0);
            assert_eq!(frames.len(), 2);
            let mut info = Reader::new(&frames[0]);
            assert_eq!(info.read_varint().unwrap(), 0x47);
            assert_ne!(info.read_u8().unwrap() & info_actions::ADD_PLAYER, 0);
            assert_eq!(info.read_varint().unwrap(), 1);
            assert_eq!(info.read_uuid().unwrap(), other.uuid);
            assert!(
                matches!(packet::decode_clientbound(&frames[1]).unwrap().unwrap(),
                ClientboundPacket::AddPlayerEntity { uuid, entity_id, x, .. }
                    if uuid == other.uuid && entity_id == other.entity_id && x == other.x)
            );
            observer.refresh_visible_players().unwrap();
            assert!(observer.transport.0.is_empty(), "no duplicar el alta");
        }

        players.update_motion(3, Some((19.0, 64.0, 4.0)), None, false);
        java.refresh_visible_players().unwrap();
        assert!(matches!(
            packet::decode_clientbound(&java.transport.0.pop().unwrap())
                .unwrap()
                .unwrap(),
            ClientboundPacket::MoveEntityPos {
                entity_id: 3,
                delta: (4096, 0, 0),
                on_ground: false
            }
        ));

        java.loaded_chunks.remove(&(1, 0));
        java.refresh_visible_players().unwrap();
        assert!(
            matches!(packet::decode_clientbound(&java.transport.0.pop().unwrap()).unwrap().unwrap(),
            ClientboundPacket::RemoveEntities { ids } if ids == [3])
        );
        assert!(java.visible_players.is_empty());

        java.loaded_chunks.insert((1, 0));
        players.set_tracking_epoch(3, None);
        java.refresh_visible_players().unwrap();
        assert!(java.transport.0.is_empty());
        players.set_tracking_epoch(3, Some(1));
        java.refresh_visible_players().unwrap();
        assert!(
            matches!(packet::decode_clientbound(&java.transport.0[1]).unwrap().unwrap(),
            ClientboundPacket::AddPlayerEntity { entity_id: 3, x, .. } if x == 19.0)
        );
    }
}
