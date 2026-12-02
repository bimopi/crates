//! Réplicas de los jugadores que la sesión Java rastrea en la dimensión actual.

use std::collections::{BTreeMap, HashMap, HashSet};

use mc_network::application::codec::entity::apply_linear_delta;
use mc_network::application::codec::reader::Reader;
use mc_network::domain::flat_world::chunk_coord;
use mc_network::domain::mobs::MobKind;
use mc_network::domain::server_packets::info_actions;
use mc_network::domain::survival::ITEM_ENTITY_TYPE;
use mc_network::domain::tnt::TNT_ENTITY_TYPE;
use mc_network::domain::{ClientboundPacket, ItemStack, Uuid, FALLING_ENTITY_TYPE};

use super::{game::GamePacket, play, translate::TranslateError};

#[derive(Default)]
pub(super) struct RemotePlayers {
    profiles: HashMap<Uuid, (String, i32)>,
    actors: BTreeMap<i32, Actor>,
    /// Pila de un objeto que llegó antes que su `AddEntity`.
    pending_items: HashMap<i32, ItemStack>,
    chunks: HashSet<(i32, i32)>,
    ready: bool,
}

enum Kind {
    Player,
    /// Nombre sin espacio (`zombie`, `falling_block`, `tnt`).
    Mob(&'static str),
    /// El objeto llega en `SetItemEntity`; hasta entonces no se muestra.
    Item(Option<ItemStack>),
}

struct Actor {
    uuid: Uuid,
    kind: Kind,
    position: (f64, f64, f64),
    rotation: (f32, f32, f32),
    on_ground: bool,
    visible: bool,
}

impl Actor {
    fn move_packet(&self, id: i32, mode: i32) -> GamePacket {
        match self.kind {
            Kind::Player => play::move_player(
                i64::from(id),
                self.position,
                self.rotation,
                mode,
                self.on_ground,
            ),
            Kind::Mob(_) | Kind::Item(_) => play::move_actor_absolute(
                i64::from(id),
                self.position,
                self.rotation,
                self.on_ground,
            ),
        }
    }

    fn chunk(&self) -> (i32, i32) {
        (chunk_coord(self.position.0), chunk_coord(self.position.2))
    }

    /// Un jugador ya visible sigue aunque se le quite el perfil. Uno nuevo necesita perfil.
    /// Una criatura se ve en cuanto su chunk está cargado; un objeto, cuando ya tiene pila.
    fn show(&self, profile: Option<&(String, i32)>, loaded: bool) -> bool {
        if !loaded {
            return false;
        }
        match self.kind {
            Kind::Player => self.visible || profile.is_some(),
            Kind::Mob(_) => true,
            Kind::Item(stack) => stack.is_some(),
        }
    }

    fn spawn(&self, id: i32, profile: Option<&(String, i32)>) -> Vec<GamePacket> {
        match self.kind {
            Kind::Player => {
                let Some((name, mode)) = profile else {
                    return Vec::new();
                };
                vec![
                    play::player_list_add(i64::from(id), self.uuid, name),
                    play::add_player(
                        i64::from(id),
                        self.uuid,
                        name,
                        self.position,
                        self.rotation,
                        *mode,
                    ),
                ]
            }
            Kind::Mob(name) => vec![play::add_actor(
                i64::from(id),
                name,
                self.position,
                self.rotation,
            )],
            Kind::Item(Some(stack)) => vec![play::add_item_actor(
                i64::from(id),
                stack,
                self.position,
                crate::domain::blocks::BlockMap::shared(),
            )],
            Kind::Item(None) => Vec::new(),
        }
    }

    fn despawn(&self, id: i32) -> Vec<GamePacket> {
        match self.kind {
            Kind::Player => play::remove_player(i64::from(id), self.uuid).to_vec(),
            Kind::Mob(_) | Kind::Item(_) => vec![play::remove_actor(i64::from(id))],
        }
    }

    /// Devuelve si el cliente ya conocía el actor y lo seguirá viendo tras el cambio.
    fn track(
        &mut self,
        id: i32,
        profile: Option<&(String, i32)>,
        loaded: bool,
        out: &mut Vec<GamePacket>,
    ) -> bool {
        if self.visible && self.show(profile, loaded) {
            return true;
        }
        if self.visible {
            out.extend(self.despawn(id));
            self.visible = false;
            return false;
        }
        if self.show(profile, loaded) {
            let packets = self.spawn(id, profile);
            if !packets.is_empty() {
                out.extend(packets);
                self.visible = true;
            }
        }
        false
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

    pub(super) fn chunk_sent(&mut self, chunk: (i32, i32), out: &mut Vec<GamePacket>) {
        if self.chunks.insert(chunk) {
            self.spawn_pending(out);
        }
    }

    pub(super) fn forget_chunk(&mut self, chunk: (i32, i32)) -> Vec<GamePacket> {
        let mut out = Vec::new();
        if self.chunks.remove(&chunk) {
            for (&id, actor) in &mut self.actors {
                if actor.chunk() == chunk {
                    actor.track(id, None, false, &mut out);
                }
            }
        }
        out
    }

    fn spawn_pending(&mut self, out: &mut Vec<GamePacket>) {
        if !self.ready {
            return;
        }
        for (&id, actor) in &mut self.actors {
            actor.track(
                id,
                self.profiles.get(&actor.uuid),
                self.chunks.contains(&actor.chunk()),
                out,
            );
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
                        kind: Kind::Player,
                        position: (x, y, z),
                        rotation: (yaw, pitch, yaw),
                        on_ground: true,
                        visible: false,
                    });
                    self.spawn_pending(&mut out);
                }
                None
            }
            ClientboundPacket::AddEntity {
                entity_id,
                uuid,
                entity_type,
                x,
                y,
                z,
                ..
            } => {
                if i64::from(entity_id) != own_id {
                    let kind = if entity_type == ITEM_ENTITY_TYPE {
                        Kind::Item(self.pending_items.remove(&entity_id))
                    } else if let Some(name) = actor_name(entity_type) {
                        Kind::Mob(name)
                    } else {
                        return out;
                    };
                    self.actors.entry(entity_id).or_insert(Actor {
                        uuid,
                        kind,
                        position: (x, y, z),
                        rotation: (0.0, 0.0, 0.0),
                        on_ground: entity_type != ITEM_ENTITY_TYPE,
                        visible: false,
                    });
                    self.spawn_pending(&mut out);
                }
                None
            }
            ClientboundPacket::SetItemEntity { entity_id, item } => {
                if let Some(actor) = self.actors.get_mut(&entity_id) {
                    if let Kind::Item(slot) = &mut actor.kind {
                        *slot = Some(item);
                        if actor.visible {
                            out.extend(actor.despawn(entity_id));
                            actor.visible = false;
                        }
                    }
                } else {
                    self.pending_items.insert(entity_id, item);
                }
                self.spawn_pending(&mut out);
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
                    if let Some(actor) = self.actors.remove(&id) {
                        if actor.visible {
                            out.extend(actor.despawn(id));
                        }
                    }
                    self.pending_items.remove(&id);
                }
                None
            }
            ClientboundPacket::MoveEntityPos {
                entity_id,
                delta,
                on_ground,
            } => self.actors.get_mut(&entity_id).map(|actor| {
                actor.delta(delta);
                actor.on_ground = on_ground;
                (entity_id, actor, 0)
            }),
            ClientboundPacket::MoveEntityPosRot {
                entity_id,
                delta,
                yaw,
                pitch,
                on_ground,
            } => self.actors.get_mut(&entity_id).map(|actor| {
                actor.delta(delta);
                actor.rotation = (yaw, pitch, yaw);
                actor.on_ground = on_ground;
                (entity_id, actor, 0)
            }),
            ClientboundPacket::MoveEntityRot {
                entity_id,
                yaw,
                pitch,
                on_ground,
            } => self.actors.get_mut(&entity_id).map(|actor| {
                actor.rotation = (yaw, pitch, yaw);
                actor.on_ground = on_ground;
                (entity_id, actor, 0)
            }),
            ClientboundPacket::RotateHead { entity_id, yaw } => {
                self.actors.get_mut(&entity_id).and_then(|actor| {
                    if actor.rotation.2 == yaw {
                        return None;
                    }
                    actor.rotation.2 = yaw;
                    Some((entity_id, actor, 0))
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
            } => self.actors.get_mut(&entity_id).map(|actor| {
                actor.position = (x, y, z);
                actor.rotation = (yaw, pitch, yaw);
                actor.on_ground = on_ground;
                (entity_id, actor, 2)
            }),
            _ => None,
        };
        if let Some((id, actor, mode)) = motion {
            let loaded = self.ready && self.chunks.contains(&actor.chunk());
            if actor.track(id, self.profiles.get(&actor.uuid), loaded, &mut out) {
                out.push(actor.move_packet(id, mode));
            }
        }
        out
    }
}

/// Nombre de Bedrock de los nueve mobs de tierra, de un bloque que cae y de la dinamita.
/// Un tipo desconocido no se inserta: se queda invisible.
fn actor_name(entity_type: i32) -> Option<&'static str> {
    if let Some(kind) = MobKind::ALL
        .into_iter()
        .find(|kind| kind.entity_type() == entity_type)
    {
        return Some(kind.name());
    }
    match entity_type {
        FALLING_ENTITY_TYPE => Some("falling_block"),
        TNT_ENTITY_TYPE => Some("tnt"),
        _ => None,
    }
}
