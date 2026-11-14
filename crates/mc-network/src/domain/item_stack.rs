/// Pila de objeto tal como viaja en el protocolo. `count == 0` es una casilla vacía.
/// `item_id` es el id de red del objeto: su índice en el registro de objetos de 26.3, sin sumar nada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    pub count: i32,
    pub item_id: i32,
}

impl ItemStack {
    pub const fn empty() -> Self {
        Self {
            count: 0,
            item_id: 0,
        }
    }

    pub const fn of(item_id: i32) -> Self {
        Self { count: 64, item_id }
    }

    pub const fn one(item_id: i32) -> Self {
        Self { count: 1, item_id }
    }

    pub const fn is_empty(self) -> bool {
        self.count <= 0
    }
}
