use crate::domain::ItemStack;

/// Una criatura que muere y lo que hace falta saber para decidir qué suelta.
pub struct EntityDeath<'a> {
    /// Nombre del tipo de entidad sin espacio de nombres (`zombie`, `cow`...).
    pub entity_type: &'a str,
    /// La mató un jugador o la golpeó hace menos de 5 s (`killed_by_player`).
    pub killed_by_player: bool,
    /// Objeto de la mano del jugador que la mató, con sus encantamientos (Saqueo).
    pub weapon: Option<ItemStack>,
    /// Ardía al morir: la carne sale cocinada (`furnace_smelt` con `is_on_fire`).
    pub on_fire: bool,
    pub baby: bool,
    /// Tipo de daño que la mató (`minecraft:player_attack`, `minecraft:explosion`...).
    pub damage_type: &'a str,
    /// Tipo de entidad del atacante directo, si lo hay (`player`, `arrow`...).
    pub direct_attacker: Option<&'a str>,
}

/// Qué suelta una criatura al morir. Lo implementa un adaptador (las tablas de botín
/// `minecraft:entities/*`); el tic del mundo solo lo consulta.
pub trait EntityDrops: Send + Sync {
    /// Pilas que caen al suelo, o `None` si no conoce esa criatura.
    fn drops(&self, death: &EntityDeath) -> Option<Vec<ItemStack>>;
}
