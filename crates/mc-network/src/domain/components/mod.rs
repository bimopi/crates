//! Componentes de objeto (`DataComponentPatch` de vanilla).
//!
//! Un objeto de vanilla es un tipo, una cantidad y un parche de componentes: lo que
//! cambia respecto al prototipo del tipo (nombre, encantamientos, daño...). Aquí el
//! parche vive internado (`ComponentsRef`), así `ItemStack` sigue siendo `Copy` y
//! comparar dos pilas sigue siendo comparar números.
//!
//! Solo se interpretan los componentes que el juego usa. El resto llega del cliente
//! (creativo) con su tamaño delimitado y se guarda tal cual (`Component::Raw`), así
//! que vuelve al cliente idéntico aunque el servidor no lo entienda.

pub mod enchantment_ids;
mod interner;
pub mod text_format;

pub use interner::ComponentsRef;

use super::item_stack::ItemStack;

/// Ids de red de los tipos de componente que se interpretan (orden de registro
/// de `DataComponents` en 26.3).
pub mod ids {
    pub const CUSTOM_DATA: i32 = 0;
    pub const MAX_STACK_SIZE: i32 = 1;
    pub const MAX_DAMAGE: i32 = 2;
    pub const DAMAGE: i32 = 3;
    pub const UNBREAKABLE: i32 = 4;
    pub const CUSTOM_NAME: i32 = 6;
    pub const ITEM_NAME: i32 = 9;
    pub const LORE: i32 = 11;
    pub const RARITY: i32 = 12;
    pub const ENCHANTMENTS: i32 = 13;
    pub const REPAIR_COST: i32 = 19;
    pub const ENCHANTMENT_GLINT_OVERRIDE: i32 = 21;
    pub const STORED_ENCHANTMENTS: i32 = 45;
    pub const DYED_COLOR: i32 = 47;
    pub const POTION_CONTENTS: i32 = 53;
    pub const CONTAINER: i32 = 77;
    /// Número de tipos registrados: un id mayor no es válido.
    pub const COUNT: i32 = 122;
}

/// Un texto (`Component` de vanilla) tal como viaja: una etiqueta NBT sin nombre.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Text(pub Vec<u8>);

const TAG_END: u8 = 0;
const TAG_STRING: u8 = 8;
const TAG_COMPOUND: u8 = 10;

impl Text {
    /// Texto literal sin estilo. Vanilla lo codifica como una etiqueta de texto suelta.
    pub fn plain(text: &str) -> Self {
        let bytes = java_utf8(text);
        let mut out = Vec::with_capacity(bytes.len() + 3);
        out.push(TAG_STRING);
        out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        out.extend_from_slice(&bytes);
        Self(out)
    }

    /// El texto visible, si es un literal (etiqueta de texto o compuesto con `text`).
    pub fn plain_text(&self) -> Option<String> {
        let bytes = &self.0;
        match *bytes.first()? {
            TAG_STRING => read_nbt_string(bytes.get(1..)?).map(|(text, _)| text),
            TAG_COMPOUND => {
                // Busca la primera entrada de texto llamada `text`.
                let mut at = 1;
                while let Some(&kind) = bytes.get(at) {
                    if kind == TAG_END || kind != TAG_STRING {
                        return None;
                    }
                    let (name, used) = read_nbt_string(bytes.get(at + 1..)?)?;
                    let (value, value_used) = read_nbt_string(bytes.get(at + 1 + used..)?)?;
                    if name == "text" {
                        return Some(value);
                    }
                    at += 1 + used + value_used;
                }
                None
            }
            _ => None,
        }
    }
}

/// Codifica en el UTF-8 modificado de Java (lo que usa NBT). Para el texto
/// corriente coincide con UTF-8; el carácter nulo va en dos bytes.
fn java_utf8(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\0' {
            out.extend_from_slice(&[0xC0, 0x80]);
        } else if (ch as u32) > 0xFFFF {
            // Pares sustitutos de UTF-16, cada uno en tres bytes.
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units).iter() {
                let unit = *unit as u32;
                out.push(0xE0 | ((unit >> 12) & 0x0F) as u8);
                out.push(0x80 | ((unit >> 6) & 0x3F) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
        } else {
            let mut buffer = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
        }
    }
    out
}

/// Lee una cadena NBT (longitud u16 + bytes). Devuelve el texto y los bytes usados.
fn read_nbt_string(bytes: &[u8]) -> Option<(String, usize)> {
    let length = u16::from_be_bytes([*bytes.first()?, *bytes.get(1)?]) as usize;
    let raw = bytes.get(2..2 + length)?;
    Some((String::from_utf8_lossy(raw).into_owned(), 2 + length))
}

/// Encantamientos de un objeto (`ItemEnchantments`): nombre completo y nivel, en
/// el orden en que se añadieron (vanilla usa un mapa enlazado).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Enchantments(pub Vec<(String, i32)>);

impl Enchantments {
    pub fn level(&self, name: &str) -> i32 {
        let name = full_name(name);
        self.0
            .iter()
            .find(|(enchantment, _)| *enchantment == name)
            .map_or(0, |(_, level)| *level)
    }

    /// Pone el nivel de un encantamiento (`set`); 0 lo quita.
    pub fn set(&mut self, name: &str, level: i32) {
        let name = full_name(name);
        if level <= 0 {
            self.0.retain(|(enchantment, _)| *enchantment != name);
            return;
        }
        let level = level.min(255);
        match self
            .0
            .iter_mut()
            .find(|(enchantment, _)| *enchantment == name)
        {
            Some(entry) => entry.1 = level,
            None => self.0.push((name, level)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `minecraft:` delante si el nombre no lleva espacio de nombres.
pub fn full_name(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// Contenido de una poción (`PotionContents`). Solo la poción base y el color.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct PotionContents {
    /// Nombre completo de la poción (`minecraft:healing`).
    pub potion: Option<String>,
    pub custom_color: Option<i32>,
}

/// Un componente con su valor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Component {
    MaxStackSize(i32),
    MaxDamage(i32),
    Damage(i32),
    Unbreakable,
    CustomName(Text),
    ItemName(Text),
    Lore(Vec<Text>),
    Rarity(i32),
    Enchantments(Enchantments),
    RepairCost(i32),
    EnchantmentGlintOverride(bool),
    StoredEnchantments(Enchantments),
    DyedColor(i32),
    PotionContents(PotionContents),
    /// Contenido de una caja de shulker o similar: casillas en orden, vacías incluidas.
    Container(Vec<ItemStack>),
    /// Un componente que el servidor no interpreta, con su valor tal como llegó.
    Raw {
        type_id: i32,
        bytes: Vec<u8>,
    },
}

impl Component {
    pub fn type_id(&self) -> i32 {
        match self {
            Self::MaxStackSize(_) => ids::MAX_STACK_SIZE,
            Self::MaxDamage(_) => ids::MAX_DAMAGE,
            Self::Damage(_) => ids::DAMAGE,
            Self::Unbreakable => ids::UNBREAKABLE,
            Self::CustomName(_) => ids::CUSTOM_NAME,
            Self::ItemName(_) => ids::ITEM_NAME,
            Self::Lore(_) => ids::LORE,
            Self::Rarity(_) => ids::RARITY,
            Self::Enchantments(_) => ids::ENCHANTMENTS,
            Self::RepairCost(_) => ids::REPAIR_COST,
            Self::EnchantmentGlintOverride(_) => ids::ENCHANTMENT_GLINT_OVERRIDE,
            Self::StoredEnchantments(_) => ids::STORED_ENCHANTMENTS,
            Self::DyedColor(_) => ids::DYED_COLOR,
            Self::PotionContents(_) => ids::POTION_CONTENTS,
            Self::Container(_) => ids::CONTAINER,
            Self::Raw { type_id, .. } => *type_id,
        }
    }
}

/// Una entrada del parche: el componente puesto, o quitado respecto al prototipo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PatchEntry {
    Set(Component),
    Removed(i32),
}

impl PatchEntry {
    pub fn type_id(&self) -> i32 {
        match self {
            Self::Set(component) => component.type_id(),
            Self::Removed(type_id) => *type_id,
        }
    }
}

/// Lo que cambia un objeto respecto a su prototipo. Ordenado por id de tipo, así
/// dos parches iguales son iguales byte a byte (y se internan una sola vez).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct DataComponentPatch {
    entries: Vec<PatchEntry>,
}

impl DataComponentPatch {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[PatchEntry] {
        &self.entries
    }

    pub fn get(&self, type_id: i32) -> Option<&Component> {
        self.entries.iter().find_map(|entry| match entry {
            PatchEntry::Set(component) if component.type_id() == type_id => Some(component),
            _ => None,
        })
    }

    pub fn is_removed(&self, type_id: i32) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry, PatchEntry::Removed(id) if *id == type_id))
    }

    fn put(&mut self, entry: PatchEntry) {
        let type_id = entry.type_id();
        match self
            .entries
            .binary_search_by_key(&type_id, PatchEntry::type_id)
        {
            Ok(index) => self.entries[index] = entry,
            Err(index) => self.entries.insert(index, entry),
        }
    }

    pub fn set(&mut self, component: Component) {
        self.put(PatchEntry::Set(component));
    }

    /// Marca el componente como quitado del prototipo.
    pub fn remove(&mut self, type_id: i32) {
        self.put(PatchEntry::Removed(type_id));
    }

    /// Vuelve al valor del prototipo: borra la entrada, puesta o quitada.
    pub fn clear(&mut self, type_id: i32) {
        self.entries.retain(|entry| entry.type_id() != type_id);
    }

    pub fn push_entry(&mut self, entry: PatchEntry) {
        self.put(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_patch_stays_sorted_and_replaces_by_type() {
        let mut patch = DataComponentPatch::new();
        patch.set(Component::RepairCost(3));
        patch.set(Component::Damage(5));
        patch.set(Component::Damage(7));
        patch.remove(ids::LORE);
        let types: Vec<i32> = patch.entries().iter().map(PatchEntry::type_id).collect();
        assert_eq!(types, vec![ids::DAMAGE, ids::LORE, ids::REPAIR_COST]);
        assert_eq!(patch.get(ids::DAMAGE), Some(&Component::Damage(7)));
        assert!(patch.is_removed(ids::LORE));
        patch.clear(ids::LORE);
        assert!(!patch.is_removed(ids::LORE));
    }

    #[test]
    fn plain_text_round_trips() {
        let text = Text::plain("Espada ñ");
        assert_eq!(text.0[0], TAG_STRING);
        assert_eq!(text.plain_text().as_deref(), Some("Espada ñ"));
        let mut compound = vec![TAG_COMPOUND, TAG_STRING, 0, 4];
        compound.extend_from_slice(b"text");
        compound.extend_from_slice(&[0, 2, b'h', b'i', TAG_END]);
        assert_eq!(Text(compound).plain_text().as_deref(), Some("hi"));
    }

    #[test]
    fn enchantment_levels_are_set_and_removed() {
        let mut enchantments = Enchantments::default();
        enchantments.set("sharpness", 3);
        enchantments.set("minecraft:unbreaking", 2);
        assert_eq!(enchantments.level("minecraft:sharpness"), 3);
        assert_eq!(enchantments.level("unbreaking"), 2);
        enchantments.set("sharpness", 0);
        assert_eq!(enchantments.level("sharpness"), 0);
        assert_eq!(enchantments.0.len(), 1);
    }
}
