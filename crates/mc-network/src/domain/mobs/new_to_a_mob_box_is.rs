
/// Una criatura viva. El cliente solo ve la posición, el giro y unos datos sueltos.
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
    pub health: f32,
    pub velocity: (f64, f64, f64),
    pub on_ground: bool,
    pub hurt: HurtCooldown,
    /// Jugador al que persigue (id de entidad).
    pub target: Option<i32>,
    /// Jugador que la provocó: la araña de día y el enderman lo persiguen.
    pub provoked_by: Option<i32>,
    pub blame: Option<Blame>,
    pub attack_cooldown: u32,
    pub panic_ticks: u32,
    /// Hinchazón del creeper: 0..=30; al llegar al máximo explota.
    pub swell: i32,
    pub fire_ticks: i32,
    /// Edad: negativa en una cría, positiva mientras espera para volver a criar.
    pub age: i32,
    pub love_ticks: u32,
    /// Tics para el siguiente huevo de gallina.
    pub egg_ticks: u32,
    /// Tics desde que murió (`Some`) hasta que se quita.
    pub dying: Option<u32>,
    pub(super) wander: Option<(f64, f64)>,
    pub(super) wander_jump_origin: Option<(f64, f64)>,
    pub(super) idle_ticks: u32,
    /// Chocó al andar: salta en el siguiente tic.
    pub(super) jump: bool,
    /// Cara de anclaje del Shulker (0=Down, 1=Up, 2=North, 3=South, 4=West, 5=East).
    pub shulker_face: u8,
    /// Apertura de la concha del Shulker (0..=100; 0 da +20 de armadura).
    pub shulker_peek: u8,
    pub(super) shulker_attack_ticks: i32,
    pub(super) shulker_peek_ticks: i32,
    /// Distancia de caída acumulada, en bloques (`fallDistance`).
    pub(super) fall_distance: f32,
    /// Aire que le queda, en tics. 300 es la reserva llena.
    pub(super) air: i32,
    /// Siguiente casilla del rodeo, y tics que se sigue sin recalcular.
    pub(super) route: Option<(i32, i32)>,
    pub(super) route_ttl: u8,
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
            health: kind.stats().max_health,
            velocity: (0.0, 0.0, 0.0),
            on_ground: true,
            hurt: HurtCooldown::default(),
            target: None,
            provoked_by: None,
            blame: None,
            attack_cooldown: 0,
            panic_ticks: 0,
            swell: 0,
            fire_ticks: 0,
            age: 0,
            love_ticks: 0,
            egg_ticks: if kind == MobKind::Endermite { 2_400 } else { 6_000 },
            dying: None,
            wander: None,
            wander_jump_origin: None,
            idle_ticks: 0,
            jump: false,
            fall_distance: 0.0,
            air: super::survival::MAX_AIR,
            route: None,
            route_ttl: 0,
            shulker_face: 0,
            shulker_peek: 0,
            shulker_attack_ticks: 20,
            shulker_peek_ticks: 0,
        }
    }

    pub fn uuid(&self) -> Uuid {
        mob_uuid(self.entity_id)
    }

    pub fn is_baby(&self) -> bool {
        self.age < 0
    }

    pub fn is_alive(&self) -> bool {
        self.dying.is_none()
    }

    /// Tamaño de su caja: las crías miden la mitad.
    pub fn size(&self) -> (f64, f64) {
        let stats = self.kind.stats();
        let scale = if self.is_baby() { 0.5 } else { 1.0 };
        (stats.width * scale, stats.height * scale)
    }

    /// ¿La caja de la criatura está a menos de `reach` del punto `at`?
    pub fn within(&self, at: (f64, f64, f64), reach: f64) -> bool {
        let (width, height) = self.size();
        let half = width / 2.0;
        let dx = (at.0 - self.x).abs() - half;
        let dz = (at.2 - self.z).abs() - half;
        let dy = if at.1 < self.y {
            self.y - at.1
        } else if at.1 > self.y + height {
            at.1 - self.y - height
        } else {
            0.0
        };
        let (dx, dz) = (dx.max(0.0), dz.max(0.0));
        dx * dx + dy * dy + dz * dz <= reach * reach
    }

    /// Centro de la caja, para el sonido y las partículas.
    pub fn center(&self) -> (f64, f64, f64) {
        (self.x, self.y + self.size().1 / 2.0, self.z)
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
        on_ground: mob.on_ground,
    }
}

/// Índices de los datos sincronizados que se mandan (`SynchedEntityData` de 26.3).
pub const DATA_HEALTH: u8 = 9;
pub const DATA_BABY: u8 = 16;
pub const DATA_CREEPER_SWELL_DIR: u8 = 16;
pub const DATA_CREEPER_IGNITED: u8 = 18;
pub const DATA_SHULKER_ATTACH_FACE: u8 = 16;
pub const DATA_SHULKER_PEEK: u8 = 17;
pub const DATA_SHULKER_COLOR: u8 = 18;
pub const DATA_SHARED_FLAGS: u8 = 0;
/// Bandera de `DATA_SHARED_FLAGS_ID`: ardiendo.
pub const FLAG_ON_FIRE: u8 = 0x01;

/// Datos que el cliente necesita al ver la criatura por primera vez (cría, fuego, shulker).
pub fn data_packet(mob: &Mob) -> Option<ClientboundPacket> {
    let mut values = Vec::new();
    if mob.kind.can_breed() && mob.is_baby() {
        values.push((DATA_BABY, DataValue::Bool(true)));
    }
    if mob.kind == MobKind::Shulker {
        values.push((
            DATA_SHULKER_ATTACH_FACE,
            DataValue::Direction(i32::from(mob.shulker_face)),
        ));
        values.push((DATA_SHULKER_PEEK, DataValue::Byte(mob.shulker_peek)));
        values.push((DATA_SHULKER_COLOR, DataValue::Byte(16)));
    }
    if mob.fire_ticks > 0 {
        values.push((DATA_SHARED_FLAGS, DataValue::Byte(FLAG_ON_FIRE)));
    }
    if values.is_empty() {
        return None;
    }
    Some(ClientboundPacket::Combat(CombatPacket::EntityData {
        entity_id: mob.entity_id,
        values,
    }))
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

/// Un jugador tal como lo ve la IA de las criaturas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobTarget {
    pub entity_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    /// En supervivencia y vivo: se le puede atacar.
    pub vulnerable: bool,
}

impl MobTarget {
    /// Solo la posición en el plano: para los tests y las llamadas antiguas.
    pub fn bystander(x: f64, z: f64) -> Self {
        Self {
            entity_id: -1,
            x,
            y: f64::NAN,
            z,
            yaw: 0.0,
            pitch: 0.0,
            vulnerable: false,
        }
    }

    pub fn position(&self) -> (f64, f64, f64) {
        (self.x, self.y, self.z)
    }
}

/// Golpe de una criatura a un jugador: lo aplica la sesión del jugador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobAttack {
    pub mob_id: i32,
    pub kind: MobKind,
    pub target: i32,
    pub damage: f32,
    pub from: (f64, f64, f64),
}

/// Explosión de un creeper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobExplosion {
    pub mob_id: i32,
    pub center: (f64, f64, f64),
    pub radius: f32,
}

/// Una criatura que acaba de morir, con lo necesario para su botín.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MobDeath {
    pub mob: Mob,
    /// Jugador que la mató (o la golpeó en los últimos 5 s).
    pub killer: Option<i32>,
}

/// Lo que hizo un tic de criaturas, para anunciarlo a los clientes.
#[derive(Debug, Default, Clone)]
pub struct MobEvents {
    pub added: Vec<Mob>,
    pub removed: Vec<i32>,
    pub moved: Vec<Mob>,
    pub attacks: Vec<MobAttack>,
    pub explosions: Vec<MobExplosion>,
    /// Criaturas heridas este tic por el entorno (sol, explosión): `(id, tipo de daño)`.
    pub hurt: Vec<(i32, super::combat::damage::DamageKind)>,
    pub deaths: Vec<MobDeath>,
    /// Datos sincronizados que cambiaron (hinchazón del creeper, cría que crece, fuego).
    pub data: Vec<ClientboundPacket>,
    /// Sonidos sueltos: `(id de entidad, nombre, fuente)`.
    pub sounds: Vec<(i32, &'static str, SoundSource)>,
    /// Eventos de entidad: corazones al enamorarse, humo al desaparecer.
    pub entity_events: Vec<(i32, i8)>,
    /// Objetos que suelta una criatura viva (el huevo de la gallina): `(x, y, z, objeto)`.
    pub laid: Vec<(f64, f64, f64, i32)>,
    /// Experiencia que sueltan las crías al nacer: `(x, y, z, puntos)`.
    pub experience: Vec<(f64, f64, f64, i32)>,
    /// Proyectiles recién disparados por criaturas (esqueletos, shulkers).
    pub spawned_projectiles: Vec<crate::domain::projectiles::Projectile>,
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
            assert!(kind.spawn_egg() > 0, "{kind:?}");
            assert_eq!(MobKind::from_spawn_egg(kind.spawn_egg()), Some(kind));
            assert_eq!(MobKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(MobKind::from_spawn_egg(1), None);
        assert_eq!(
            MobKind::from_name("minecraft:zombie"),
            Some(MobKind::Zombie)
        );
        assert_eq!(MobKind::from_name("ghast"), None);
        // Los huevos de 26.3 que ya se usaban.
        assert_eq!(MobKind::Chicken.spawn_egg(), 1280);
        assert_eq!(MobKind::Sheep.spawn_egg(), 1283);
    }

    #[test]
    fn the_kinds_have_their_registry_ids_and_vanilla_health() {
        let ids: Vec<i32> = MobKind::ALL.iter().map(|kind| kind.entity_type()).collect();
        assert_eq!(ids, vec![30, 101, 114, 26, 154, 118, 127, 32, 42, 115, 43]);
        assert_eq!(MobKind::Zombie.stats().max_health, 20.0);
        assert_eq!(MobKind::Enderman.stats().attack_damage, 7.0);
        assert_eq!(MobKind::Chicken.stats().max_health, 4.0);
        assert!(MobKind::Zombie.is_monster());
        assert!(!MobKind::Cow.is_monster());
        assert_eq!(MobKind::Creeper.loot_table(), "minecraft:entities/creeper");
    }

    #[test]
    fn animals_eat_their_breeding_food() {
        let wheat = mc_registry::domain::item_registry::item_id("wheat").unwrap();
        let carrot = mc_registry::domain::item_registry::item_id("carrot").unwrap();
        assert!(MobKind::Cow.eats(wheat));
        assert!(!MobKind::Cow.eats(carrot));
        assert!(MobKind::Pig.eats(carrot));
        assert!(!MobKind::Zombie.eats(wheat));
    }

    #[test]
    fn a_mob_box_is_reached_from_its_side() {
        let mob = Mob::new(1, MobKind::Zombie, 0.0, 64.0, 0.0);
        assert!(mob.within((1.0, 65.0, 0.0), 1.0));
        assert!(!mob.within((3.0, 65.0, 0.0), 1.0));
        let mut baby = Mob::new(2, MobKind::Cow, 0.0, 64.0, 0.0);
        baby.age = BABY_AGE;
        assert_eq!(baby.size(), (0.45, 0.7));
        assert!(data_packet(&baby).is_some());
        assert!(data_packet(&mob).is_none());
    }
}
