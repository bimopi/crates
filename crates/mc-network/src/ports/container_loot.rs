use crate::domain::ItemStack;

/// Rellena un contenedor con una tabla de botín (`chests/*`) la primera vez que se
/// abre, como `RandomizableContainer.unpackLootTable`. Lo implementa un adaptador
/// con las tablas del data pack.
pub trait ContainerLoot: Send + Sync {
    /// Casillas del contenedor (de tamaño `size`), o `None` si la tabla no existe.
    fn fill(&self, table: &str, seed: i64, size: usize) -> Option<Vec<ItemStack>>;
}
