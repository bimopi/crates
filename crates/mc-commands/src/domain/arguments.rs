//! Tipos de argumento: cómo se leen de la línea, qué valor dan y cómo se describen al
//! cliente en el paquete `Commands` (id de `command_argument_type` y propiedades).
//! Ids en el orden de registro de `ArgumentTypeInfos.bootstrap` (26.3).

use super::component_parser::parse_component;
use super::coordinates::{Column, Coordinates, Rotation};
use super::error::CommandError;
use super::ranges::{FloatRange, IntRange};
use super::reader::StringReader;
use super::selector::{self, gamemode_by_name, EntitySelector, GAMEMODE_NAMES};
use super::text::{Text, NAMED_COLORS};
use super::wire;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringKind {
    /// Una palabra sin comillas.
    Word,
    /// Una palabra o una cadena entre comillas.
    Quotable,
    /// Todo lo que queda de la línea.
    Greedy,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArgumentType {
    Bool,
    Float { min: f32, max: f32 },
    Double { min: f64, max: f64 },
    Integer { min: i32, max: i32 },
    Long { min: i64, max: i64 },
    String(StringKind),
    Entity { single: bool, players_only: bool },
    GameProfile,
    BlockPos,
    ColumnPos,
    Vec3,
    Vec2,
    BlockState,
    BlockPredicate,
    ItemStack,
    ItemPredicate,
    TeamColor,
    Component,
    Message,
    Objective,
    ObjectiveCriteria,
    Operation,
    Angle,
    Rotation,
    ScoreboardSlot,
    ScoreHolder { multiple: bool },
    Team,
    ResourceLocation,
    IntRange,
    FloatRange,
    Dimension,
    GameMode,
    Time { min: i32 },
    /// Un elemento de un registro (`resource`, `minecraft:mob_effect`...).
    Resource { registry: &'static str },
    Uuid,
}

/// Valor ya leído de un argumento.
#[derive(Debug, Clone, PartialEq)]
pub enum ArgValue {
    Bool(bool),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    Selector(EntitySelector),
    Coordinates(Coordinates),
    Column(Column),
    Rotation(Rotation),
    Angle { relative: bool, value: f32 },
    Block(BlockInput),
    Item(ItemInput),
    Text(Text),
    IntRange(IntRange),
    FloatRange(FloatRange),
    GameMode(u8),
    Uuid(u128),
}

/// `bloque[propiedad=valor]{nbt}` de `BlockStateArgument`.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockInput {
    /// Con espacio de nombres (`minecraft:stone`); un tag empieza por `#`.
    pub id: String,
    pub properties: Vec<(String, String)>,
    /// NBT de entidad de bloque, sin interpretar.
    pub nbt: Option<String>,
}

/// `objeto[componentes]` de `ItemArgument`.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemInput {
    pub id: String,
    /// Componentes tal cual se escribieron, sin interpretar.
    pub components: Option<String>,
}

pub const OPERATIONS: [&str; 9] = ["=", "+=", "-=", "*=", "/=", "%=", "<", ">", "><"];

pub fn scoreboard_slots() -> Vec<String> {
    let mut slots = vec!["list".to_owned(), "sidebar".to_owned(), "below_name".to_owned()];
    slots.extend(NAMED_COLORS.iter().map(|color| format!("sidebar.team.{color}")));
    slots
}

fn number_flags(has_min: bool, has_max: bool) -> u8 {
    u8::from(has_min) | (u8::from(has_max) << 1)
}

fn check_bounds<T: PartialOrd + ToString>(
    reader: &mut StringReader,
    start: usize,
    value: T,
    min: T,
    max: T,
    kind: &str,
) -> Result<(), CommandError> {
    if value < min {
        reader.set_cursor(start);
        return Err(reader.error(Text::translatable(
            format!("argument.{kind}.low"),
            vec![min.to_string().into(), value.to_string().into()],
        )));
    }
    if value > max {
        reader.set_cursor(start);
        return Err(reader.error(Text::translatable(
            format!("argument.{kind}.big"),
            vec![max.to_string().into(), value.to_string().into()],
        )));
    }
    Ok(())
}

fn parse_block(reader: &mut StringReader, allow_tag: bool) -> Result<BlockInput, CommandError> {
    let start = reader.cursor();
    let id = selector::read_identifier(reader);
    if id.is_empty() || (id.starts_with('#') && !allow_tag) {
        reader.set_cursor(start);
        return Err(reader.error(Text::translatable("argument.block.id.invalid", vec![id.into()])));
    }
    let mut properties = Vec::new();
    if reader.can_read() && reader.peek() == '[' {
        reader.skip();
        reader.skip_whitespace();
        while reader.can_read() && reader.peek() != ']' {
            reader.skip_whitespace();
            let key = reader.read_unquoted_string().to_owned();
            reader.skip_whitespace();
            if !reader.can_read() || reader.peek() != '=' {
                return Err(reader.error(Text::translatable(
                    "argument.block.property.novalue",
                    vec![key.into(), id.clone().into()],
                )));
            }
            reader.skip();
            reader.skip_whitespace();
            let value = reader.read_unquoted_string().to_owned();
            properties.push((key, value));
            reader.skip_whitespace();
            if reader.can_read() && reader.peek() == ',' {
                reader.skip();
            }
        }
        if !reader.can_read() {
            return Err(reader.error(Text::key("argument.block.property.unclosed")));
        }
        reader.skip();
    }
    let nbt = if reader.can_read() && reader.peek() == '{' {
        Some(read_balanced(reader)?)
    } else {
        None
    };
    Ok(BlockInput {
        id: selector::qualify(&id),
        properties,
        nbt,
    })
}

/// Lee un bloque `[...]` o `{...}` con sus anidados y cadenas, y lo devuelve tal cual.
fn read_balanced(reader: &mut StringReader) -> Result<String, CommandError> {
    let start = reader.cursor();
    let mut depth = 0i32;
    while reader.can_read() {
        match reader.peek() {
            '"' | '\'' => {
                reader.read_quoted_string()?;
                continue;
            }
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    reader.skip();
                    return Ok(reader.string()[start..reader.cursor()].to_owned());
                }
            }
            _ => {}
        }
        reader.skip();
    }
    Err(reader.error_at(Text::key("argument.nbt.expected.compound"), start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(kind: &ArgumentType, text: &str) -> Result<ArgValue, CommandError> {
        kind.parse(&mut StringReader::new(text))
    }

    #[test]
    fn integers_respect_their_bounds() {
        assert_eq!(parse(&ArgumentType::integer_range(1, 64), "5"), Ok(ArgValue::Int(5)));
        let error = parse(&ArgumentType::integer_range(1, 64), "0").unwrap_err();
        assert_eq!(error.message.plain(), "Integer must not be less than 1: found 0");
        assert!(parse(&ArgumentType::integer_range(1, 64), "65").is_err());
    }

    #[test]
    fn time_units_convert_to_ticks() {
        let time = ArgumentType::Time { min: 0 };
        assert_eq!(parse(&time, "1d"), Ok(ArgValue::Int(24000)));
        assert_eq!(parse(&time, "2s"), Ok(ArgValue::Int(40)));
        assert_eq!(parse(&time, "100"), Ok(ArgValue::Int(100)));
        assert!(parse(&time, "3x").is_err());
    }

    #[test]
    fn blocks_and_items_keep_their_properties() {
        let block = parse(&ArgumentType::BlockState, "oak_stairs[facing=east,half=top]{a:1}").unwrap();
        let ArgValue::Block(block) = block else { panic!() };
        assert_eq!(block.id, "minecraft:oak_stairs");
        assert_eq!(block.properties, vec![("facing".into(), "east".into()), ("half".into(), "top".into())]);
        assert_eq!(block.nbt.as_deref(), Some("{a:1}"));
        let item = parse(&ArgumentType::ItemStack, "minecraft:diamond_sword[damage=5]").unwrap();
        assert_eq!(
            item,
            ArgValue::Item(ItemInput {
                id: "minecraft:diamond_sword".into(),
                components: Some("[damage=5]".into()),
            })
        );
    }

    #[test]
    fn single_entity_arguments_refuse_many() {
        let error = parse(&ArgumentType::player(), "@a").unwrap_err();
        assert_eq!(error.message.plain(), "Only one player is allowed, but the provided selector allows more than one");
        assert!(parse(&ArgumentType::players(), "@e").is_err());
        assert!(parse(&ArgumentType::players(), "@s").is_ok());
        assert!(parse(&ArgumentType::players(), "@e[type=player]").is_ok());
    }

    #[test]
    fn wire_properties_match_vanilla() {
        let mut out = Vec::new();
        ArgumentType::integer_range(1, 64).write_properties(&mut out);
        assert_eq!(out, vec![3, 0, 0, 0, 1, 0, 0, 0, 64]);
        out.clear();
        ArgumentType::integer().write_properties(&mut out);
        assert_eq!(out, vec![0]);
        out.clear();
        ArgumentType::greedy().write_properties(&mut out);
        assert_eq!(out, vec![2]);
        out.clear();
        ArgumentType::player().write_properties(&mut out);
        assert_eq!(out, vec![3]);
        out.clear();
        ArgumentType::Resource { registry: "minecraft:mob_effect" }.write_properties(&mut out);
        assert_eq!(out[0], 20);
        assert_eq!(ArgumentType::GameMode.wire_id(), 42);
        assert_eq!(ArgumentType::Uuid.wire_id(), 61);
    }
}
include!("arguments/integer_to_write_properties.rs");
