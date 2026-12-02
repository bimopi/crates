//! Internado de parches de componentes.
//!
//! Cada parche distinto se guarda una vez en una tabla global y las pilas llevan
//! solo su índice. El 0 es el parche vacío, así un objeto sin componentes no toca la
//! tabla. Dos pilas con los mismos componentes tienen el mismo índice: comparar,
//! fusionar y apilar no cuesta más que antes.
//!
//! Los parches no se liberan nunca. El número de parches distintos lo marcan las
//! combinaciones que existen en el juego (nombre, encantamientos, daño...): con
//! decenas de miles de herramientas gastadas son unos pocos MB.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use super::DataComponentPatch;

#[derive(Default)]
struct Interner {
    patches: Vec<Arc<DataComponentPatch>>,
    index: HashMap<Arc<DataComponentPatch>, u32>,
}

fn interner() -> &'static RwLock<Interner> {
    static INTERNER: OnceLock<RwLock<Interner>> = OnceLock::new();
    INTERNER.get_or_init(|| {
        let empty = Arc::new(DataComponentPatch::new());
        let mut index = HashMap::new();
        index.insert(empty.clone(), 0);
        RwLock::new(Interner {
            patches: vec![empty],
            index,
        })
    })
}

/// Índice de un parche internado. `EMPTY` es el parche sin cambios.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ComponentsRef(u32);

impl ComponentsRef {
    pub const EMPTY: Self = Self(0);

    pub fn intern(patch: DataComponentPatch) -> Self {
        if patch.is_empty() {
            return Self::EMPTY;
        }
        if let Some(&id) = interner()
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .index
            .get(&patch)
        {
            return Self(id);
        }
        let mut table = interner().write().unwrap_or_else(PoisonError::into_inner);
        if let Some(&id) = table.index.get(&patch) {
            return Self(id);
        }
        let id = table.patches.len() as u32;
        let patch = Arc::new(patch);
        table.patches.push(patch.clone());
        table.index.insert(patch, id);
        Self(id)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn get(self) -> Arc<DataComponentPatch> {
        let table = interner().read().unwrap_or_else(PoisonError::into_inner);
        table
            .patches
            .get(self.0 as usize)
            .cloned()
            .unwrap_or_else(|| table.patches[0].clone())
    }
}

impl fmt::Debug for ComponentsRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            f.write_str("ComponentsRef::EMPTY")
        } else {
            write!(f, "{:?}", self.get().entries())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Component;
    use super::*;

    #[test]
    fn equal_patches_share_one_index() {
        let mut a = DataComponentPatch::new();
        a.set(Component::Damage(9));
        let mut b = DataComponentPatch::new();
        b.set(Component::Damage(9));
        let first = ComponentsRef::intern(a);
        assert_eq!(first, ComponentsRef::intern(b));
        assert!(!first.is_empty());
        assert_eq!(
            first.get().get(super::super::ids::DAMAGE),
            Some(&Component::Damage(9))
        );
        assert_eq!(
            ComponentsRef::intern(DataComponentPatch::new()),
            ComponentsRef::EMPTY
        );
    }
}
