//! Registro `command_argument_type`: el índice es el id que viaja en el árbol
//! de comandos. El orden es el de `ArgumentTypeInfos.bootstrap` y el de las
//! tablas `argumenttypes` de ViaVersion/Mappings (26.3, 26.2 y 26.1).

use super::version::JavaTarget;

/// Tipos de 26.3. Los cinco que 26.2 no tiene están al final, antes de `uuid`.
pub static ARGUMENT_TYPES_26_3: &[&str] = &[
    "brigadier:bool",
    "brigadier:float",
    "brigadier:double",
    "brigadier:integer",
    "brigadier:long",
    "brigadier:string",
    "entity",
    "game_profile",
    "block_pos",
    "column_pos",
    "vec3",
    "vec2",
    "block_state",
    "block_predicate",
    "item_stack",
    "item_predicate",
    "team_color",
    "hex_color",
    "component",
    "style",
    "message",
    "nbt_compound_tag",
    "nbt_tag",
    "nbt_path",
    "objective",
    "objective_criteria",
    "operation",
    "particle",
    "angle",
    "rotation",
    "scoreboard_slot",
    "score_holder",
    "swizzle",
    "team",
    "item_slot",
    "item_slots",
    "resource_location",
    "function",
    "entity_anchor",
    "int_range",
    "float_range",
    "dimension",
    "gamemode",
    "time",
    "resource_or_tag",
    "resource_or_tag_key",
    "resource",
    "resource_key",
    "resource_selector",
    "template_mirror",
    "template_rotation",
    "heightmap",
    "loot_table",
    "loot_predicate",
    "loot_modifier",
    "context_float_provider",
    "context_int_provider",
    "slot_source",
    "dialog",
    "feature",
    "swing_animation",
    "uuid",
];

pub static ARGUMENT_TYPES_26_2: &[&str] = &[
    "brigadier:bool",
    "brigadier:float",
    "brigadier:double",
    "brigadier:integer",
    "brigadier:long",
    "brigadier:string",
    "entity",
    "game_profile",
    "block_pos",
    "column_pos",
    "vec3",
    "vec2",
    "block_state",
    "block_predicate",
    "item_stack",
    "item_predicate",
    "team_color",
    "hex_color",
    "component",
    "style",
    "message",
    "nbt_compound_tag",
    "nbt_tag",
    "nbt_path",
    "objective",
    "objective_criteria",
    "operation",
    "particle",
    "angle",
    "rotation",
    "scoreboard_slot",
    "score_holder",
    "swizzle",
    "team",
    "item_slot",
    "item_slots",
    "resource_location",
    "function",
    "entity_anchor",
    "int_range",
    "float_range",
    "dimension",
    "gamemode",
    "time",
    "resource_or_tag",
    "resource_or_tag_key",
    "resource",
    "resource_key",
    "resource_selector",
    "template_mirror",
    "template_rotation",
    "heightmap",
    "loot_table",
    "loot_predicate",
    "loot_modifier",
    "dialog",
    "uuid",
];

/// Igual que 26.2, con `team_color` llamado `color` en el mismo puesto.
pub static ARGUMENT_TYPES_26_1: &[&str] = &[
    "brigadier:bool",
    "brigadier:float",
    "brigadier:double",
    "brigadier:integer",
    "brigadier:long",
    "brigadier:string",
    "entity",
    "game_profile",
    "block_pos",
    "column_pos",
    "vec3",
    "vec2",
    "block_state",
    "block_predicate",
    "item_stack",
    "item_predicate",
    "color",
    "hex_color",
    "component",
    "style",
    "message",
    "nbt_compound_tag",
    "nbt_tag",
    "nbt_path",
    "objective",
    "objective_criteria",
    "operation",
    "particle",
    "angle",
    "rotation",
    "scoreboard_slot",
    "score_holder",
    "swizzle",
    "team",
    "item_slot",
    "item_slots",
    "resource_location",
    "function",
    "entity_anchor",
    "int_range",
    "float_range",
    "dimension",
    "gamemode",
    "time",
    "resource_or_tag",
    "resource_or_tag_key",
    "resource",
    "resource_key",
    "resource_selector",
    "template_mirror",
    "template_rotation",
    "heightmap",
    "loot_table",
    "loot_predicate",
    "loot_modifier",
    "dialog",
    "uuid",
];

/// Tipos de 26.3 que el cliente no tiene. No llevan propiedades: en el cliente
/// se ven como `brigadier:string` entrecomillado (ViaVersion `mapping-26.3to26.2`).
const STRING_STAND_IN: &[&str] = &[
    "context_float_provider",
    "context_int_provider",
    "slot_source",
    "feature",
    "swing_animation",
];

/// Cómo escribir el id del tipo en el cliente.
#[derive(Debug, PartialEq, Eq)]
pub enum ArgumentMapping {
    /// El formato de las propiedades no cambia. `name` es el del servidor.
    Same { id: i32, name: &'static str },
    /// Sin propiedades en el servidor; el cliente espera el VarInt de `brigadier:string`.
    QuotedString { id: i32 },
}

pub fn map_argument(target: JavaTarget, server_id: i32) -> Option<ArgumentMapping> {
    let name = usize::try_from(server_id)
        .ok()
        .and_then(|index| ARGUMENT_TYPES_26_3.get(index).copied())?;
    if STRING_STAND_IN.contains(&name) {
        let id = index_of(target.argument_types(), "brigadier:string")?;
        return Some(ArgumentMapping::QuotedString { id });
    }
    let client_name = if target == JavaTarget::V26_1 && name == "team_color" {
        "color"
    } else {
        name
    };
    let id = index_of(target.argument_types(), client_name)?;
    Some(ArgumentMapping::Same { id, name })
}

fn index_of(table: &[&str], name: &str) -> Option<i32> {
    table
        .iter()
        .position(|candidate| *candidate == name)
        .map(|index| index as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_moves_and_the_new_types_become_a_string() {
        for target in [JavaTarget::V26_2, JavaTarget::V26_1] {
            match map_argument(target, 61) {
                Some(ArgumentMapping::Same { id, name }) => {
                    assert_eq!(id, 56);
                    assert_eq!(name, "uuid");
                }
                other => panic!("{target:?} {other:?}"),
            }
            match map_argument(target, 60) {
                Some(ArgumentMapping::QuotedString { id }) => assert_eq!(id, 5),
                other => panic!("{target:?} {other:?}"),
            }
            match map_argument(target, 16) {
                Some(ArgumentMapping::Same { id, name }) => {
                    assert_eq!(id, 16);
                    assert_eq!(name, "team_color");
                }
                other => panic!("{target:?} {other:?}"),
            }
            assert!(map_argument(target, 99).is_none());
        }
    }
}
