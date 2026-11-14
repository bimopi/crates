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

    /// Id del huevo de aparición de esta criatura en el registro de objetos de 26.3.
    pub fn spawn_egg(self) -> i32 {
        match self {
            MobKind::Chicken => 1280,
            MobKind::Cow => 1281,
            MobKind::Pig => 1282,
            MobKind::Sheep => 1283,
        }
    }

    pub fn from_spawn_egg(item_id: i32) -> Option<MobKind> {
        MobKind::ALL
            .into_iter()
            .find(|kind| kind.spawn_egg() == item_id)
    }

    pub fn name(self) -> &'static str {
        match self {
            MobKind::Cow => "cow",
            MobKind::Pig => "pig",
            MobKind::Sheep => "sheep",
            MobKind::Chicken => "chicken",
        }
    }

    pub fn from_name(name: &str) -> Option<MobKind> {
        MobKind::ALL.into_iter().find(|kind| kind.name() == name)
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
    /// Las criaturas de huevo no cuentan para el tope de spawn natural y no se
    /// quitan por distancia: se quedan hasta `/mobs clear` o hasta reiniciar.
    pub persistent: bool,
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
            persistent: false,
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

/// Resumen de las criaturas para `/mobs`: cuántas hay, cuál chunk tiene más y lo que
/// cuesta un tic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobStats {
    pub total: usize,
    pub persistent: usize,
    /// Chunk con más criaturas y cuántas tiene, si hay alguna.
    pub busiest_chunk: Option<((i32, i32), usize)>,
    pub tick_micros: u64,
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
    fn each_spawn_egg_maps_back_to_its_kind() {
        for kind in MobKind::ALL {
            assert_eq!(MobKind::from_spawn_egg(kind.spawn_egg()), Some(kind));
            assert_eq!(MobKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(MobKind::from_spawn_egg(1), None);
        assert_eq!(MobKind::from_name("zombie"), None);
    }

    #[test]
    fn the_four_kinds_have_their_registry_ids() {
        let ids: Vec<i32> = MobKind::ALL.iter().map(|kind| kind.entity_type()).collect();
        assert_eq!(ids, vec![30, 101, 114, 26]);
    }
}
