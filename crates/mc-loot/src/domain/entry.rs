use super::condition::Condition;
use super::modifier::Modifier;

/// Qué es una entrada de un grupo (`entries`).
#[derive(Debug, Clone, PartialEq)]
pub enum EntryKind {
    Item {
        name: String,
        weight: i32,
        quality: i32,
        modifiers: Vec<Modifier>,
    },
    Empty {
        weight: i32,
        quality: i32,
    },
    /// Todos los objetos de un tag. Con `expand`, cada objeto es una entrada propia.
    Tag {
        items: Vec<String>,
        expand: bool,
        weight: i32,
        quality: i32,
        modifiers: Vec<Modifier>,
    },
    /// Tira otra tabla (`loot_table`).
    Reference {
        table: String,
        weight: i32,
        quality: i32,
        modifiers: Vec<Modifier>,
    },
    /// Contenido que depende de la entidad de bloque (`dynamic`, p. ej. los fragmentos
    /// de una vasija). Sin entidades de bloque aún no suelta nada.
    Dynamic {
        name: String,
    },
    /// La primera hija que se expande gana.
    Alternatives(Vec<Entry>),
    /// Todas las hijas.
    Group(Vec<Entry>),
    /// Hijas en orden hasta la primera que no se expande.
    Sequence(Vec<Entry>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub condition: Option<Condition>,
    pub kind: EntryKind,
}

impl Entry {
    pub fn new(kind: EntryKind) -> Self {
        Self {
            condition: None,
            kind,
        }
    }
}
