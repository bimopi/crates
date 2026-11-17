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

impl ArgumentType {
    pub fn integer() -> Self {
        Self::Integer {
            min: i32::MIN,
            max: i32::MAX,
        }
    }

    pub fn integer_min(min: i32) -> Self {
        Self::Integer { min, max: i32::MAX }
    }

    pub fn integer_range(min: i32, max: i32) -> Self {
        Self::Integer { min, max }
    }

    pub fn float_min(min: f32) -> Self {
        Self::Float { min, max: f32::MAX }
    }

    pub fn double() -> Self {
        Self::Double {
            min: f64::MIN,
            max: f64::MAX,
        }
    }

    pub fn word() -> Self {
        Self::String(StringKind::Word)
    }

    pub fn string() -> Self {
        Self::String(StringKind::Quotable)
    }

    pub fn greedy() -> Self {
        Self::String(StringKind::Greedy)
    }

    pub fn entity() -> Self {
        Self::Entity {
            single: true,
            players_only: false,
        }
    }

    pub fn entities() -> Self {
        Self::Entity {
            single: false,
            players_only: false,
        }
    }

    pub fn player() -> Self {
        Self::Entity {
            single: true,
            players_only: true,
        }
    }

    pub fn players() -> Self {
        Self::Entity {
            single: false,
            players_only: true,
        }
    }

    /// Lee el argumento en la posición del lector.
    pub fn parse(&self, reader: &mut StringReader) -> Result<ArgValue, CommandError> {
        let start = reader.cursor();
        match self {
            ArgumentType::Bool => Ok(ArgValue::Bool(reader.read_boolean()?)),
            ArgumentType::Integer { min, max } => {
                let value = reader.read_int()?;
                check_bounds(reader, start, value, *min, *max, "integer")?;
                Ok(ArgValue::Int(value))
            }
            ArgumentType::Long { min, max } => {
                let value = reader.read_long()?;
                check_bounds(reader, start, value, *min, *max, "long")?;
                Ok(ArgValue::Long(value))
            }
            ArgumentType::Float { min, max } => {
                let value = reader.read_float()?;
                check_bounds(reader, start, value, *min, *max, "float")?;
                Ok(ArgValue::Float(value))
            }
            ArgumentType::Double { min, max } => {
                let value = reader.read_double()?;
                check_bounds(reader, start, value, *min, *max, "double")?;
                Ok(ArgValue::Double(value))
            }
            ArgumentType::String(kind) => Ok(ArgValue::String(match kind {
                StringKind::Word => reader.read_unquoted_string().to_owned(),
                StringKind::Quotable => reader.read_string()?,
                StringKind::Greedy => {
                    let text = reader.remaining().to_owned();
                    reader.set_cursor(reader.string().len());
                    text
                }
            })),
            ArgumentType::Entity { single, players_only } => {
                let selector = EntitySelector::parse(reader)?;
                if *single && selector.max_results > 1 {
                    reader.set_cursor(start);
                    let key = if selector.includes_entities {
                        "argument.entity.toomany"
                    } else {
                        "argument.player.toomany"
                    };
                    return Err(reader.error(Text::key(key)));
                }
                if *players_only && selector.includes_entities && !selector.is_self() {
                    reader.set_cursor(start);
                    return Err(reader.error(Text::key("argument.player.entities")));
                }
                Ok(ArgValue::Selector(selector))
            }
            ArgumentType::GameProfile | ArgumentType::ScoreHolder { .. } => {
                if matches!(self, ArgumentType::ScoreHolder { .. }) && reader.peek() == '*' {
                    reader.skip();
                    return Ok(ArgValue::String("*".to_owned()));
                }
                if reader.peek() == '@' {
                    return Ok(ArgValue::Selector(EntitySelector::parse(reader)?));
                }
                // Un nombre suelto (puede ser de alguien desconectado).
                let name = reader.read_until_space().to_owned();
                if name.is_empty() {
                    return Err(reader.error(Text::key("argument.player.unknown")));
                }
                Ok(ArgValue::String(name))
            }
            ArgumentType::BlockPos => Ok(ArgValue::Coordinates(Coordinates::parse_block_pos(reader)?)),
            ArgumentType::Vec3 => Ok(ArgValue::Coordinates(Coordinates::parse_vec3(reader, true)?)),
            ArgumentType::ColumnPos => Ok(ArgValue::Column(Column::parse(reader, true)?)),
            ArgumentType::Vec2 => Ok(ArgValue::Column(Column::parse(reader, false)?)),
            ArgumentType::Rotation => Ok(ArgValue::Rotation(Rotation::parse(reader)?)),
            ArgumentType::Angle => {
                if !reader.can_read() {
                    return Err(reader.error(Text::key("argument.angle.incomplete")));
                }
                let relative = reader.peek() == '~';
                if relative {
                    reader.skip();
                }
                let value = if reader.can_read() && reader.peek() != ' ' {
                    reader.read_float()?
                } else {
                    0.0
                };
                if !value.is_finite() {
                    return Err(reader.error(Text::key("argument.angle.invalid")));
                }
                Ok(ArgValue::Angle { relative, value })
            }
            ArgumentType::BlockState | ArgumentType::BlockPredicate => {
                Ok(ArgValue::Block(parse_block(reader, matches!(self, ArgumentType::BlockPredicate))?))
            }
            ArgumentType::ItemStack | ArgumentType::ItemPredicate => {
                let id_start = reader.cursor();
                let id = selector::read_identifier(reader);
                if id.is_empty() || (id.starts_with('#') && matches!(self, ArgumentType::ItemStack)) {
                    reader.set_cursor(id_start);
                    return Err(reader.error(Text::translatable("argument.item.id.invalid", vec![id.into()])));
                }
                let components = if reader.can_read() && (reader.peek() == '[' || reader.peek() == '{') {
                    Some(read_balanced(reader)?)
                } else {
                    None
                };
                Ok(ArgValue::Item(ItemInput {
                    id: selector::qualify(&id),
                    components,
                }))
            }
            ArgumentType::TeamColor => {
                let name = reader.read_unquoted_string();
                if name == "reset" || NAMED_COLORS.contains(&name) {
                    Ok(ArgValue::String(name.to_owned()))
                } else {
                    reader.set_cursor(start);
                    Err(reader.error(Text::translatable("argument.color.invalid", vec![name.into()])))
                }
            }
            ArgumentType::Component => Ok(ArgValue::Text(parse_component(reader)?)),
            ArgumentType::Message => {
                let text = reader.remaining().to_owned();
                reader.set_cursor(reader.string().len());
                Ok(ArgValue::String(text))
            }
            ArgumentType::Objective | ArgumentType::Team => {
                Ok(ArgValue::String(reader.read_unquoted_string().to_owned()))
            }
            ArgumentType::ObjectiveCriteria => {
                let text = reader.read_until_space().to_owned();
                if text.is_empty() {
                    return Err(reader.error(Text::translatable(
                        "argument.criteria.invalid",
                        vec![text.into()],
                    )));
                }
                Ok(ArgValue::String(text))
            }
            ArgumentType::Operation => {
                let text = reader.read_until_space();
                if OPERATIONS.contains(&text) {
                    Ok(ArgValue::String(text.to_owned()))
                } else {
                    reader.set_cursor(start);
                    Err(reader.error(Text::key("arguments.operation.invalid")))
                }
            }
            ArgumentType::ScoreboardSlot => {
                let text = reader.read_unquoted_string();
                if scoreboard_slots().iter().any(|slot| slot == text) {
                    Ok(ArgValue::String(text.to_owned()))
                } else {
                    reader.set_cursor(start);
                    Err(reader.error(Text::translatable(
                        "argument.scoreboardDisplaySlot.invalid",
                        vec![text.into()],
                    )))
                }
            }
            ArgumentType::ResourceLocation | ArgumentType::Dimension | ArgumentType::Resource { .. } => {
                let id = selector::read_identifier(reader);
                if id.is_empty() || id.starts_with('#') {
                    reader.set_cursor(start);
                    return Err(reader.error(Text::key("argument.id.invalid")));
                }
                Ok(ArgValue::String(selector::qualify(&id)))
            }
            ArgumentType::IntRange => Ok(ArgValue::IntRange(IntRange::parse(reader)?)),
            ArgumentType::FloatRange => Ok(ArgValue::FloatRange(FloatRange::parse(reader)?)),
            ArgumentType::GameMode => {
                let name = reader.read_unquoted_string();
                match gamemode_by_name(name) {
                    Some(mode) => Ok(ArgValue::GameMode(mode)),
                    None => {
                        reader.set_cursor(start);
                        Err(reader.error(Text::translatable("argument.gamemode.invalid", vec![name.into()])))
                    }
                }
            }
            ArgumentType::Time { min } => {
                let value = reader.read_float()?;
                let unit = match reader.read_unquoted_string() {
                    "" | "t" => 1.0,
                    "s" => 20.0,
                    "d" => 24000.0,
                    _ => {
                        return Err(reader.error(Text::key("argument.time.invalid_unit")));
                    }
                };
                let ticks = (value * unit).round() as i32;
                if ticks < *min {
                    return Err(reader.error_at(
                        Text::translatable(
                            "argument.time.tick_count_too_low",
                            vec![min.to_string().into(), ticks.to_string().into()],
                        ),
                        start,
                    ));
                }
                Ok(ArgValue::Int(ticks))
            }
            ArgumentType::Uuid => {
                let text = reader.read_until_space();
                match selector::parse_uuid(text) {
                    Some(uuid) => Ok(ArgValue::Uuid(uuid)),
                    None => {
                        reader.set_cursor(start);
                        Err(reader.error(Text::key("argument.uuid.invalid")))
                    }
                }
            }
        }
    }

    /// Sugerencias propias del tipo para lo que se lleva escrito (`remaining` es el
    /// trozo desde el inicio del argumento). Las de nombres de jugador las añade el
    /// dispatcher con lo que sabe de la fuente.
    pub fn builtin_suggestions(&self) -> Vec<String> {
        match self {
            ArgumentType::Bool => vec!["true".to_owned(), "false".to_owned()],
            ArgumentType::GameMode => GAMEMODE_NAMES.iter().map(|name| (*name).to_owned()).collect(),
            ArgumentType::TeamColor => {
                let mut colors: Vec<String> = NAMED_COLORS.iter().map(|name| (*name).to_owned()).collect();
                colors.push("reset".to_owned());
                colors
            }
            ArgumentType::Operation => OPERATIONS.iter().map(|op| (*op).to_owned()).collect(),
            ArgumentType::ScoreboardSlot => scoreboard_slots(),
            ArgumentType::Entity { players_only, .. } => {
                let mut options = vec!["@p", "@a", "@r", "@s"];
                if !players_only {
                    options.extend(["@e", "@n"]);
                }
                options.into_iter().map(str::to_owned).collect()
            }
            ArgumentType::GameProfile | ArgumentType::ScoreHolder { .. } => {
                ["@p", "@a", "@r", "@s", "@e", "@n"].iter().map(|s| (*s).to_owned()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// ¿Sugiere nombres de jugadores conectados?
    pub fn suggests_players(&self) -> bool {
        matches!(
            self,
            ArgumentType::Entity { .. } | ArgumentType::GameProfile | ArgumentType::ScoreHolder { .. }
        )
    }

    /// Id del tipo en el registro `command_argument_type`.
    pub fn wire_id(&self) -> i32 {
        match self {
            ArgumentType::Bool => 0,
            ArgumentType::Float { .. } => 1,
            ArgumentType::Double { .. } => 2,
            ArgumentType::Integer { .. } => 3,
            ArgumentType::Long { .. } => 4,
            ArgumentType::String(_) => 5,
            ArgumentType::Entity { .. } => 6,
            ArgumentType::GameProfile => 7,
            ArgumentType::BlockPos => 8,
            ArgumentType::ColumnPos => 9,
            ArgumentType::Vec3 => 10,
            ArgumentType::Vec2 => 11,
            ArgumentType::BlockState => 12,
            ArgumentType::BlockPredicate => 13,
            ArgumentType::ItemStack => 14,
            ArgumentType::ItemPredicate => 15,
            ArgumentType::TeamColor => 16,
            ArgumentType::Component => 18,
            ArgumentType::Message => 20,
            ArgumentType::Objective => 24,
            ArgumentType::ObjectiveCriteria => 25,
            ArgumentType::Operation => 26,
            ArgumentType::Angle => 28,
            ArgumentType::Rotation => 29,
            ArgumentType::ScoreboardSlot => 30,
            ArgumentType::ScoreHolder { .. } => 31,
            ArgumentType::Team => 33,
            ArgumentType::ResourceLocation => 36,
            ArgumentType::IntRange => 39,
            ArgumentType::FloatRange => 40,
            ArgumentType::Dimension => 41,
            ArgumentType::GameMode => 42,
            ArgumentType::Time { .. } => 43,
            ArgumentType::Resource { .. } => 46,
            ArgumentType::Uuid => 61,
        }
    }

    /// Propiedades del tipo tras su id (`ArgumentTypeInfo.serializeToNetwork`).
    pub fn write_properties(&self, out: &mut Vec<u8>) {
        match self {
            ArgumentType::Float { min, max } => {
                let has_min = *min != -f32::MAX;
                let has_max = *max != f32::MAX;
                out.push(number_flags(has_min, has_max));
                if has_min {
                    out.extend_from_slice(&min.to_be_bytes());
                }
                if has_max {
                    out.extend_from_slice(&max.to_be_bytes());
                }
            }
            ArgumentType::Double { min, max } => {
                let has_min = *min != f64::MIN;
                let has_max = *max != f64::MAX;
                out.push(number_flags(has_min, has_max));
                if has_min {
                    out.extend_from_slice(&min.to_be_bytes());
                }
                if has_max {
                    out.extend_from_slice(&max.to_be_bytes());
                }
            }
            ArgumentType::Integer { min, max } => {
                let has_min = *min != i32::MIN;
                let has_max = *max != i32::MAX;
                out.push(number_flags(has_min, has_max));
                if has_min {
                    out.extend_from_slice(&min.to_be_bytes());
                }
                if has_max {
                    out.extend_from_slice(&max.to_be_bytes());
                }
            }
            ArgumentType::Long { min, max } => {
                let has_min = *min != i64::MIN;
                let has_max = *max != i64::MAX;
                out.push(number_flags(has_min, has_max));
                if has_min {
                    out.extend_from_slice(&min.to_be_bytes());
                }
                if has_max {
                    out.extend_from_slice(&max.to_be_bytes());
                }
            }
            ArgumentType::String(kind) => wire::write_varint(
                out,
                match kind {
                    StringKind::Word => 0,
                    StringKind::Quotable => 1,
                    StringKind::Greedy => 2,
                },
            ),
            ArgumentType::Entity { single, players_only } => {
                out.push(u8::from(*single) | (u8::from(*players_only) << 1));
            }
            ArgumentType::ScoreHolder { multiple } => out.push(u8::from(*multiple)),
            ArgumentType::Time { min } => out.extend_from_slice(&min.to_be_bytes()),
            ArgumentType::Resource { registry } => wire::write_string(out, registry),
            _ => {}
        }
    }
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
