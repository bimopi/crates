use super::{ClientboundPacket, Uuid};

/// Máximo de criaturas vivas a la vez en todo el mundo.
pub const MAX_MOBS: usize = 20;
/// Probabilidad por tic de intentar un spawn (unos 0,4 intentos por segundo).
pub const SPAWN_CHANCE: f64 = 0.02;
/// Distancia horizontal del spawn respecto al jugador más cercano, en bloques.
pub const SPAWN_MIN_DISTANCE: f64 = 24.0;
pub const SPAWN_MAX_DISTANCE: f64 = 48.0;
/// Una criatura que queda más lejos que esto de todos los jugadores desaparece.
pub const DESPAWN_DISTANCE: f64 = 96.0;
/// Probabilidad por tic de que una criatura quieta elija a dónde andar.
pub const WANDER_CHANCE: f64 = 0.01;
/// Radio del paseo elegido, en bloques.
pub const WANDER_RADIUS: f64 = 6.0;
/// Bloques por tic al andar: un paso de cada 20 tics, como una vaca.
pub const WALK_SPEED: f64 = 0.05;
/// Tics quieta entre paseos, y tics de pausa si el siguiente paso sería un precipicio o un muro.
pub const IDLE_MIN_TICKS: u32 = 40;
pub const IDLE_MAX_TICKS: u32 = 160;
pub const BLOCKED_PAUSE_TICKS: u32 = 20;

/// Criaturas pasivas. Los ids son los del registro de tipos de entidad de 26.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobKind {
    Cow,
    Pig,
    Sheep,
    Chicken,
}

impl MobKind {
    pub const ALL: [MobKind; 4] = [MobKind::Cow, MobKind::Pig, MobKind::Sheep, MobKind::Chicken];

    pub fn entity_type(self) -> i32 {
        match self {
            MobKind::Cow => 30,
            MobKind::Pig => 101,
            MobKind::Sheep => 114,
            MobKind::Chicken => 26,
        }
    }
}

/// Una criatura viva. Su paseo (destino y pausa) es interno; el cliente solo ve la posición.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mob {
    pub entity_id: i32,
    pub kind: MobKind,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub(super) target: Option<(f64, f64)>,
    pub(super) idle_ticks: u32,
}

impl Mob {
    pub fn new(entity_id: i32, kind: MobKind, x: f64, y: f64, z: f64) -> Self {
        Self {
            entity_id,
            kind,
            x,
            y,
            z,
            yaw: 0.0,
            target: None,
            idle_ticks: 0,
        }
    }

    pub fn uuid(&self) -> Uuid {
        mob_uuid(self.entity_id)
    }
}

/// UUID de una criatura, con el prefijo `0xC000` para distinguirla de otras entidades.
pub fn mob_uuid(entity_id: i32) -> Uuid {
    Uuid::from_u128(0xC000_0000_0000_0000 | u128::from(entity_id as u32))
}

/// Paquete que hace aparecer una criatura en el cliente.
pub fn add_packet(mob: &Mob) -> ClientboundPacket {
    ClientboundPacket::AddEntity {
        entity_id: mob.entity_id,
        uuid: mob.uuid(),
        entity_type: mob.kind.entity_type(),
        x: mob.x,
        y: mob.y,
        z: mob.z,
        data: 0,
    }
}

/// Posición y giro de una criatura, para que el cliente la mueva.
pub fn sync_packet(mob: &Mob) -> ClientboundPacket {
    ClientboundPacket::SyncEntityPosition {
        entity_id: mob.entity_id,
        x: mob.x,
        y: mob.y,
        z: mob.z,
        yaw: mob.yaw,
        pitch: 0.0,
        on_ground: true,
    }
}

/// Lo que hizo un tic de criaturas, para anunciarlo a los clientes.
#[derive(Debug, Default, Clone)]
pub struct MobEvents {
    pub added: Vec<Mob>,
    pub removed: Vec<i32>,
    pub moved: Vec<Mob>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mob_uuids_are_distinct_per_entity() {
        assert_ne!(mob_uuid(1), mob_uuid(2));
    }

    #[test]
    fn the_four_kinds_have_their_registry_ids() {
        let ids: Vec<i32> = MobKind::ALL.iter().map(|kind| kind.entity_type()).collect();
        assert_eq!(ids, vec![30, 101, 114, 26]);
    }
}
