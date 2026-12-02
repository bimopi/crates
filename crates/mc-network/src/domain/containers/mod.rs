//! Menús de contenedor (`AbstractContainerMenu` y sus hijos) y entidades de bloque
//! con inventario (cofres, hornos, tolvas...).
//!
//! Un menú es una lista de casillas: primero las del contenedor y detrás las 36 del
//! jugador (27 del inventario y 9 de la barra), igual que en vanilla. El menú del
//! propio jugador (id 0) usa directamente sus 46 casillas.

pub mod block_entities;
pub mod brewing;
pub mod experience;
pub mod menu;
pub mod stations;

use super::crafting::CookingKind;

/// Qué menú es, con su tipo de `MenuType` de 26.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuKind {
    /// `InventoryMenu`: el inventario propio, con la rejilla 2×2.
    Player,
    /// Cofre, barril, cofre de ender o cofre doble: `rows` filas de 9.
    Generic {
        rows: usize,
    },
    /// Dispensador y soltador.
    Generic3x3,
    Hopper,
    ShulkerBox,
    Crafting,
    Furnace(CookingKind),
    Anvil,
    Grindstone,
    Smithing,
    Stonecutter,
    Enchantment,
    Loom,
    Cartography,
    Brewing,
}

impl MenuKind {
    /// Id del registro `menu` (`MenuType`) que viaja en `OpenScreen`.
    pub fn menu_type(self) -> Option<i32> {
        Some(match self {
            Self::Player => return None,
            Self::Generic { rows } => (rows.clamp(1, 6) - 1) as i32,
            Self::Generic3x3 => 6,
            Self::Anvil => 8,
            Self::Furnace(CookingKind::Blasting) => 10,
            Self::Brewing => 11,
            Self::Crafting => 12,
            Self::Enchantment => 13,
            Self::Furnace(CookingKind::Smoking) => 22,
            Self::Furnace(_) => 14,
            Self::Grindstone => 15,
            Self::Hopper => 16,
            Self::Loom => 18,
            Self::ShulkerBox => 20,
            Self::Smithing => 21,
            Self::Cartography => 23,
            Self::Stonecutter => 24,
        })
    }

    /// Casillas propias del contenedor (sin las del jugador).
    pub fn container_size(self) -> usize {
        match self {
            Self::Player => 0,
            Self::Generic { rows } => rows * 9,
            Self::Generic3x3 => 9,
            Self::Hopper => 5,
            Self::ShulkerBox => 27,
            Self::Crafting => 10,
            Self::Furnace(_) => 3,
            Self::Anvil | Self::Grindstone | Self::Cartography => 3,
            Self::Smithing | Self::Loom => 4,
            Self::Stonecutter | Self::Enchantment => 2,
            Self::Brewing => 5,
        }
    }

    /// Título por defecto (clave de traducción de vanilla).
    pub fn default_title(self) -> &'static str {
        match self {
            Self::Player => "container.inventory",
            Self::Generic { rows: 6 } => "container.chestDouble",
            Self::Generic { .. } => "container.chest",
            Self::Generic3x3 => "container.dispenser",
            Self::Hopper => "container.hopper",
            Self::ShulkerBox => "container.shulkerBox",
            Self::Crafting => "container.crafting",
            Self::Furnace(CookingKind::Blasting) => "container.blast_furnace",
            Self::Furnace(CookingKind::Smoking) => "container.smoker",
            Self::Furnace(_) => "container.furnace",
            Self::Anvil => "container.repair",
            Self::Grindstone => "container.grindstone_title",
            Self::Smithing => "container.upgrade",
            Self::Stonecutter => "container.stonecutter",
            Self::Enchantment => "container.enchant",
            Self::Loom => "container.loom",
            Self::Cartography => "container.cartography_table",
            Self::Brewing => "container.brewing",
        }
    }

    /// ¿Las casillas del contenedor son temporales (mesas de trabajo)? Al cerrar,
    /// lo que quede vuelve al jugador.
    pub fn is_workstation(self) -> bool {
        matches!(
            self,
            Self::Crafting
                | Self::Anvil
                | Self::Grindstone
                | Self::Smithing
                | Self::Stonecutter
                | Self::Enchantment
                | Self::Loom
                | Self::Cartography
        )
    }

    /// Casilla de resultado calculado (un `ResultContainer`): se coge entera y no se
    /// puede poner nada en ella.
    pub fn result_slot(self) -> Option<usize> {
        match self {
            Self::Player | Self::Crafting => Some(0),
            Self::Anvil | Self::Grindstone | Self::Cartography => Some(2),
            Self::Smithing | Self::Loom => Some(3),
            Self::Stonecutter => Some(1),
            _ => None,
        }
    }
}
