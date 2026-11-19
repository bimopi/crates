//! Réplicas de los jugadores que la sesión Java rastrea en la dimensión actual.

use std::collections::{BTreeMap, HashMap};

use mc_network::application::codec::entity::apply_linear_delta;
use mc_network::application::codec::reader::Reader;
use mc_network::domain::server_packets::info_actions;
use mc_network::domain::{ClientboundPacket, Uuid};

use super::{game::GamePacket, play, translate::TranslateError};

#[derive(Default)]
pub(super) struct RemotePlayers {
    profiles: HashMap<Uuid, (String, i32)>,
    actors: BTreeMap<i32, Actor>,
    ready: bool,
}

struct Actor {
    uuid: Uuid,
    position: (f64, f64, f64),
    rotation: (f32, f32, f32),
    on_ground: bool,
    visible: bool,
}

impl Actor {
    fn move_packet(&self, id: i32, mode: i32) -> Option<GamePacket> {
        self.visible.then(|| {
            play::move_player(
                i64::from(id),
                self.position,
                self.rotation,
                mode,
                self.on_ground,
            )
        })
    }

    fn delta(&mut self, (dx, dy, dz): (i16, i16, i16)) {
        self.position = (
            apply_linear_delta(self.position.0, dx),
            apply_linear_delta(self.position.1, dy),
            apply_linear_delta(self.position.2, dz),
        );
    }
}

impl RemotePlayers {
    /// Consume los `PlayerInfoUpdate` con perfil que fabrica la sesión local.
    pub(super) fn info(&mut self, body: &[u8]) -> Result<Vec<GamePacket>, TranslateError> {
        let mut reader = Reader::new(body);
        let malformed = |_| TranslateError::Malformed;
        let actions = reader.read_u8().map_err(malformed)?;
        if actions & info_actions::ADD_PLAYER == 0 {
            return Ok(Vec::new());
        }
        let count = reader.read_varint().map_err(malformed)?;
        let mut profiles = Vec::new();
        for _ in 0..count {
            let uuid = reader.read_uuid().map_err(malformed)?;
            let name = reader.read_string(16).map_err(malformed)?;
            let properties = reader.read_varint().map_err(malformed)?;
            for _ in 0..properties {
                reader.read_string(64).map_err(malformed)?;
                reader.read_string(32_767).map_err(malformed)?;
                if reader.read_bool().map_err(malformed)? {
                    reader.read_string(32_767).map_err(malformed)?;
                }
            }
            // La sesión local no envía un chat firmado ni estos campos en el alta.
            if (actions & info_actions::INITIALIZE_CHAT != 0
                && reader.read_bool().map_err(malformed)?)
                || actions & (info_actions::UPDATE_DISPLAY_NAME | 0xc0) != 0
            {
                return Err(TranslateError::Malformed);
            }
            let game_mode = if actions & info_actions::UPDATE_GAME_MODE != 0 {
                reader.read_varint().map_err(malformed)?
            } else {
                0
            };
            if actions & info_actions::UPDATE_LISTED != 0 {
                reader.read_bool().map_err(malformed)?;
            }
            if actions & info_actions::UPDATE_LATENCY != 0 {
                reader.read_varint().map_err(malformed)?;
            }
            profiles.push((uuid, (name, game_mode)));
        }
        self.profiles.extend(profiles);
        let mut out = Vec::new();
        self.spawn_pending(&mut out);
        Ok(out)
    }

    pub(super) fn start(&mut self, out: &mut Vec<GamePacket>) {
        self.ready = true;
        self.spawn_pending(out);
    }

    fn spawn_pending(&mut self, out: &mut Vec<GamePacket>) {
        if !self.ready {
            return;
        }
        for (&id, actor) in &mut self.actors {
            if !actor.visible {
                if let Some((name, mode)) = self.profiles.get(&actor.uuid) {
                    out.push(play::player_list_add(i64::from(id), actor.uuid, name));
                    out.push(play::add_player(
                        i64::from(id),
                        actor.uuid,
                        name,
                        actor.position,
                        actor.rotation,
                        *mode,
                    ));
                    actor.visible = true;
                }
            }
        }
    }

    pub(super) fn update(&mut self, packet: ClientboundPacket, own_id: i64) -> Vec<GamePacket> {
        let mut out = Vec::new();
        let motion = match packet {
            ClientboundPacket::AddPlayerEntity {
                entity_id,
                uuid,
                x,
                y,
                z,
                yaw,
                pitch,
            } => {
                if i64::from(entity_id) != own_id {
                    self.actors.entry(entity_id).or_insert(Actor {
                        uuid,
                        position: (x, y, z),
                        rotation: (yaw, pitch, yaw),
                        on_ground: true,
                        visible: false,
                    });
                    self.spawn_pending(&mut out);
                }
                None
            }
            ClientboundPacket::PlayerInfoRemove { uuids } => {
                for uuid in uuids {
                    self.profiles.remove(&uuid);
                }
                None
            }
            ClientboundPacket::RemoveEntities { ids } => {
                for id in ids {
                    if let Some(actor) = self.actors.remove(&id).filter(|actor| actor.visible) {
                        out.extend(play::remove_player(i64::from(id), actor.uuid));
                    }
                }
                None
            }
            ClientboundPacket::MoveEntityPos {
                entity_id,
                delta,
                on_ground,
            } => self.actors.get_mut(&entity_id).and_then(|actor| {
                actor.delta(delta);
                actor.on_ground = on_ground;
                actor.move_packet(entity_id, 0)
            }),
            ClientboundPacket::MoveEntityPosRot {
                entity_id,
                delta,
                yaw,
                pitch,
                on_ground,
            } => self.actors.get_mut(&entity_id).and_then(|actor| {
                actor.delta(delta);
                actor.rotation = (yaw, pitch, yaw);
                actor.on_ground = on_ground;
                actor.move_packet(entity_id, 0)
            }),
            ClientboundPacket::MoveEntityRot {
                entity_id,
                yaw,
                pitch,
                on_ground,
            } => self.actors.get_mut(&entity_id).and_then(|actor| {
                actor.rotation = (yaw, pitch, yaw);
                actor.on_ground = on_ground;
                actor.move_packet(entity_id, 0)
            }),
            ClientboundPacket::RotateHead { entity_id, yaw } => {
                self.actors.get_mut(&entity_id).and_then(|actor| {
                    if actor.rotation.2 == yaw {
                        return None;
                    }
                    actor.rotation.2 = yaw;
                    actor.move_packet(entity_id, 0)
                })
            }
            ClientboundPacket::SyncEntityPosition {
                entity_id,
                x,
                y,
                z,
                yaw,
                pitch,
                on_ground,
            } => self.actors.get_mut(&entity_id).and_then(|actor| {
                actor.position = (x, y, z);
                actor.rotation = (yaw, pitch, yaw);
                actor.on_ground = on_ground;
                actor.move_packet(entity_id, 2)
            }),
            _ => None,
        };
        out.extend(motion);
        out
    }
}
