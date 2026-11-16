//! Lo que el motor de botín necesita del exterior.

use crate::domain::BlockSnapshot;

/// Fuente de aleatoriedad con la interfaz de `RandomSource` que usa el botín.
pub trait LootRandom {
    /// Real en `[0, 1)`.
    fn next_float(&mut self) -> f32;
    /// Entero en `[0, bound)`. `bound` es mayor que cero.
    fn next_int(&mut self, bound: i32) -> i32;
}

/// Bloques alrededor del origen de la tirada (para `location_check`).
pub trait WorldView {
    fn block_at_offset(&self, dx: i32, dy: i32, dz: i32) -> Option<BlockSnapshot>;
}
