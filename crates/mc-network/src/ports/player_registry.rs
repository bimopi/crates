use crate::domain::combat::damage::DamageKind;
use crate::domain::{ItemStack, PlayerSnapshot};

/// Daño que otra parte del servidor (otra sesión, el tic del mundo) deja en el buzón
/// de un jugador. Lo aplica su propia sesión: escudo, armadura, empuje y muerte.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerDamage {
    pub amount: f32,
    pub message: String,
    pub kind: DamageKind,
    /// Entidad que lo causa (el jugador o la criatura que pega o dispara).
    pub attacker: Option<i32>,
    /// El que lo causa es una criatura: el daño se ajusta a la dificultad.
    pub from_mob: bool,
    /// Desde dónde llega, para el escudo y el empuje.
    pub source: Option<(f64, f64, f64)>,
    /// Empuje extra en la dirección del golpe: fuerza y dirección `(x, z)`.
    pub extra_push: Option<(f64, (f64, f64))>,
    /// Segundos que deja inútil el escudo si lo para (hachas).
    pub disables_shield_seconds: f32,
    /// Llevar al jugador a otro sitio antes del daño (perla de ender).
    pub teleport: Option<(f64, f64, f64)>,
    /// Cruce de una puerta del End iniciado por una perla de ender.
    pub gateway: Option<crate::domain::BlockCoord>,
    /// Quiebre: se suma a 1 y escala la defensa de la víctima (`armor_effectiveness`).
    pub breach: f32,
    /// Tics de fuego que enciende el golpe (Aspecto ígneo o Llama).
    pub ignite_ticks: i32,
    /// Duración en tics de Levitación que aplica el golpe (`ShulkerBullet`).
    pub levitation_ticks: i32,
}

impl PlayerDamage {
    /// Daño sin tipo (`minecraft:generic`): no lo para la armadura ni empuja.
    pub fn new(amount: f32, message: String) -> Self {
        Self {
            amount,
            message,
            kind: DamageKind::Generic,
            attacker: None,
            from_mob: false,
            source: None,
            extra_push: None,
            disables_shield_seconds: 0.0,
            teleport: None,
            gateway: None,
            breach: 0.0,
            ignite_ticks: 0,
            levitation_ticks: 0,
        }
    }

    pub fn with_kind(mut self, kind: DamageKind) -> Self {
        self.kind = kind;
        self
    }
}

pub trait PlayerRegistry {
    fn allocate_entity_id(&self) -> i32;
    fn register(&self, player: PlayerSnapshot);
    fn update_position(&self, entity_id: i32, x: f64, y: f64, z: f64);
    fn update_rotation(&self, entity_id: i32, yaw: f32, pitch: f32);
    fn update_motion(
        &self,
        entity_id: i32,
        position: Option<(f64, f64, f64)>,
        rotation: Option<(f32, f32)>,
        _on_ground: bool,
    ) {
        if let Some((x, y, z)) = position {
            self.update_position(entity_id, x, y, z);
        }
        if let Some((yaw, pitch)) = rotation {
            self.update_rotation(entity_id, yaw, pitch);
        }
    }
    fn set_tracking_epoch(&self, _entity_id: i32, _epoch: Option<u32>) {}
    fn update_held(&self, entity_id: i32, held: ItemStack);
    fn update_equipment(&self, entity_id: i32, offhand: ItemStack, armor: [ItemStack; 4]);
    fn enqueue_damage(&self, entity_id: i32, damage: PlayerDamage);
    fn take_damage(&self, entity_id: i32) -> Vec<PlayerDamage>;
    fn snapshot(&self) -> Vec<PlayerSnapshot>;
    fn remove(&self, entity_id: i32) -> Option<PlayerSnapshot>;
    /// Un jugador por su id de entidad. Por defecto busca en la instantánea; los
    /// adaptadores lo sirven sin copiar a todos (se pide en cada paquete de movimiento).
    fn get(&self, entity_id: i32) -> Option<PlayerSnapshot> {
        self.snapshot()
            .into_iter()
            .find(|player| player.entity_id == entity_id)
    }
    /// Jugadores dentro del mundo. Por defecto cuenta la instantánea; los adaptadores
    /// pueden contarlos sin copiar a nadie.
    fn count(&self) -> usize {
        self.snapshot().len()
    }
    /// Marca si al jugador se le puede atacar (supervivencia y vivo). Por defecto no
    /// guarda nada; el adaptador en memoria sí, para la IA de las criaturas.
    fn set_vulnerable(&self, _entity_id: i32, _vulnerable: bool) {}
    /// ¿Se le puede atacar? Por defecto sí.
    fn is_vulnerable(&self, _entity_id: i32) -> bool {
        true
    }
}
