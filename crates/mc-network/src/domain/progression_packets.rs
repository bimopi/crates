//! Paquetes de la fase 6 (contenedores, experiencia, estadísticas, logros y libro
//! de recetas). Viven aparte de `packet.rs` para no tocar los que ya hay: cada
//! dirección tiene una sola variante (`ClientboundPacket::Progression`,
//! `ServerboundPacket::Progression`) que envuelve estos.

use super::{BlockCoord, ItemStack};

/// Un logro tal como viaja (`ClientboundUpdateAdvancementsPacket.PositionedAdvancement`).
#[derive(Debug, Clone, PartialEq)]
pub struct AdvancementWire {
    pub id: String,
    pub parent: Option<String>,
    pub display: Option<DisplayWire>,
    pub requirements: Vec<Vec<String>>,
    pub sends_telemetry: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisplayWire {
    /// Título y descripción en JSON de texto (se pasan a NBT al codificar).
    pub title: String,
    pub description: String,
    pub icon: ItemStack,
    pub frame: i32,
    pub background: Option<String>,
    pub show_toast: bool,
    pub hidden: bool,
    pub x: f32,
    pub y: f32,
}

/// Una receta del libro (`RecipeDisplayEntry`), ya convertida a lo que enseña el cliente.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeDisplayWire {
    /// Id de la receta para el cliente (`RecipeDisplayId`): su índice en el servidor.
    pub id: i32,
    pub display: RecipeDisplayKind,
    /// Grupo del libro (`OptionalInt`), o `None`.
    pub group: Option<i32>,
    /// Id del registro `recipe_book_category`.
    pub category: i32,
    /// Ingredientes para el filtro "fabricable" (`Optional<List<Ingredient>>`).
    pub requirements: Option<Vec<Vec<i32>>>,
    pub notification: bool,
    pub highlight: bool,
}

/// `RecipeDisplay` con sus casillas como listas de objetos (`SlotDisplay.Composite`).
#[derive(Debug, Clone, PartialEq)]
pub enum RecipeDisplayKind {
    Shapeless {
        ingredients: Vec<Vec<i32>>,
        result: ItemStack,
    },
    Shaped {
        width: i32,
        height: i32,
        /// Vacía = casilla vacía.
        ingredients: Vec<Vec<i32>>,
        result: ItemStack,
    },
    Furnace {
        ingredient: Vec<i32>,
        result: ItemStack,
        duration: i32,
        experience: f32,
    },
    Stonecutter {
        input: Vec<i32>,
        result: ItemStack,
    },
    Smithing {
        template: Vec<i32>,
        base: Vec<i32>,
        addition: Vec<i32>,
        result: ItemStack,
    },
}

/// Progreso de un logro: criterios con su momento (milisegundos) o `None`.
pub type AdvancementProgressWire = (String, Vec<(String, Option<i64>)>);

#[derive(Debug, Clone, PartialEq)]
pub enum ProgressionPacket {
    OpenScreen {
        container_id: i32,
        menu_type: i32,
        /// Clave de traducción del título (`container.chest`).
        title: String,
    },
    ContainerClose {
        container_id: i32,
    },
    ContainerContent {
        container_id: i32,
        state_id: i32,
        slots: Vec<ItemStack>,
        carried: ItemStack,
    },
    ContainerSlot {
        container_id: i32,
        state_id: i32,
        slot: i16,
        item: ItemStack,
    },
    ContainerData {
        container_id: i32,
        property: i16,
        value: i16,
    },
    SetExperience {
        progress: f32,
        level: i32,
        total: i32,
    },
    /// (tipo de estadística, id del valor, cantidad).
    AwardStats(Vec<(i32, i32, i32)>),
    /// Animación de bloque (tapa del cofre): acción, parámetro e id del registro de bloques.
    BlockEvent {
        position: BlockCoord,
        action: u8,
        param: u8,
        block: i32,
    },
    UpdateAdvancements {
        reset: bool,
        added: Vec<AdvancementWire>,
        removed: Vec<String>,
        /// Logro → criterios con su momento (milisegundos), `None` si no se cumplió.
        progress: Vec<AdvancementProgressWire>,
        show: bool,
    },
    RecipeBookAdd {
        entries: Vec<RecipeDisplayWire>,
        replace: bool,
    },
    /// Abierto y filtrado de las cuatro pestañas.
    RecipeBookSettings([(bool, bool); 4]),
    /// Lista del cortapiedras (`ClientboundUpdateRecipesPacket`): entrada y resultado.
    UpdateRecipes {
        /// Conjuntos de propiedades (`RecipePropertySet`): qué admite cada casilla.
        property_sets: Vec<(String, Vec<i32>)>,
        stonecutter: Vec<(Vec<i32>, ItemStack)>,
    },
    /// Sonido en una posición (`ClientboundSoundPacket`, por id de registro).
    Sound {
        sound_id: i32,
        category: i32,
        x: f64,
        y: f64,
        z: f64,
        volume: f32,
        pitch: f32,
        seed: i64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProgressionServerbound {
    RenameItem {
        name: String,
    },
    SeenAdvancements {
        opened: bool,
        tab: Option<String>,
    },
    RecipeBookChangeSettings {
        book: i32,
        open: bool,
        filtering: bool,
    },
    RecipeBookSeenRecipe {
        recipe: i32,
    },
    PlaceRecipe {
        container_id: i32,
        recipe: i32,
        use_max: bool,
    },
}
