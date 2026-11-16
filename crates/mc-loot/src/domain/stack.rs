/// Resultado de una tirada: objeto por nombre (`minecraft:...`) y cantidad.
/// Los componentes (encantamientos, datos copiados del bloque...) aún no viajan:
/// el servidor representa un objeto como id y cantidad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LootStack {
    pub item: String,
    pub count: i32,
}

impl LootStack {
    pub fn new(item: impl Into<String>, count: i32) -> Self {
        Self {
            item: item.into(),
            count,
        }
    }
}
