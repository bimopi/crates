use crate::domain::ItemStack;

/// Un bloque que se destruye y lo que hace falta saber para decidir qué suelta.
pub struct BlockBreak<'a> {
    /// Estado de bloque (id de red de 26.3) que había antes de romperse.
    pub state: i32,
    /// Objeto de la mano del jugador que rompe, si lo hay.
    pub held_item: Option<i32>,
    /// Radio de la explosión que lo destruye, si la causa es una explosión.
    pub explosion_radius: Option<f32>,
    /// Lo rompe una entidad (el jugador). Las explosiones de TNT no cuentan.
    pub by_entity: bool,
    /// Estado del bloque en una posición relativa al roto (`location_check`).
    pub neighbour: &'a dyn Fn(i32, i32, i32) -> i32,
}

/// Qué suelta un bloque al destruirse. Lo implementa un adaptador (las tablas de
/// botín del data pack); la sesión y el tick solo lo consultan.
pub trait BlockDrops: Send + Sync {
    /// Pilas que caen al suelo. `None` si no sabe nada de ese bloque: el llamante
    /// usa entonces su regla de reserva (un objeto del propio bloque).
    fn drops(&self, event: &BlockBreak) -> Option<Vec<ItemStack>>;

    /// Experiencia que suelta el bloque roto a mano (`DropExperienceBlock`): las menas
    /// dan su intervalo de vanilla. Por defecto ninguna.
    fn experience(&self, _state: i32, _held_item: Option<i32>) -> i32 {
        0
    }

    /// Como `drops`, con la pila entera de la mano: sus encantamientos activan el
    /// toque de seda y la fortuna. Por defecto ignora los componentes.
    fn drops_with_tool(&self, event: &BlockBreak, tool: ItemStack) -> Option<Vec<ItemStack>> {
        let _ = tool;
        self.drops(event)
    }
}
