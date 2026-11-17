//! Contexto de un comando ya leído: la línea y los argumentos por nombre
//! (`com.mojang.brigadier.context.CommandContext`).

use crate::domain::arguments::{ArgValue, BlockInput, ItemInput};
use crate::domain::coordinates::{Column, Coordinates, Rotation};
use crate::domain::error::CommandError;
use crate::domain::ranges::IntRange;
use crate::domain::selector::EntitySelector;
use crate::domain::text::Text;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedArgument {
    pub name: String,
    pub value: ArgValue,
    /// Bytes de la línea que ocupa el argumento.
    pub range: (usize, usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandContext {
    pub input: String,
    pub args: Vec<ParsedArgument>,
    /// Nodos recorridos con su rango en la línea: (nodo, inicio, fin).
    pub path: Vec<(usize, usize, usize)>,
}

fn missing(name: &str) -> CommandError {
    CommandError::failure(Text::translatable(
        "command.unknown.argument",
        vec![name.into()],
    ))
}

impl CommandContext {
    pub fn new(input: &str) -> Self {
        Self {
            input: input.to_owned(),
            args: Vec::new(),
            path: Vec::new(),
        }
    }

    pub fn get(&self, name: &str) -> Option<&ArgValue> {
        self.args
            .iter()
            .rev()
            .find(|argument| argument.name == name)
            .map(|argument| &argument.value)
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// El texto tal cual se escribió para un argumento.
    pub fn raw(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .rev()
            .find(|argument| argument.name == name)
            .map(|argument| &self.input[argument.range.0..argument.range.1])
    }

    pub fn int(&self, name: &str) -> Result<i32, CommandError> {
        match self.get(name) {
            Some(ArgValue::Int(value)) => Ok(*value),
            _ => Err(missing(name)),
        }
    }

    pub fn int_or(&self, name: &str, default: i32) -> i32 {
        self.int(name).unwrap_or(default)
    }

    pub fn long(&self, name: &str) -> Result<i64, CommandError> {
        match self.get(name) {
            Some(ArgValue::Long(value)) => Ok(*value),
            Some(ArgValue::Int(value)) => Ok(i64::from(*value)),
            _ => Err(missing(name)),
        }
    }

    pub fn float(&self, name: &str) -> Result<f32, CommandError> {
        match self.get(name) {
            Some(ArgValue::Float(value)) => Ok(*value),
            _ => Err(missing(name)),
        }
    }

    pub fn double(&self, name: &str) -> Result<f64, CommandError> {
        match self.get(name) {
            Some(ArgValue::Double(value)) => Ok(*value),
            _ => Err(missing(name)),
        }
    }

    pub fn bool(&self, name: &str) -> Result<bool, CommandError> {
        match self.get(name) {
            Some(ArgValue::Bool(value)) => Ok(*value),
            _ => Err(missing(name)),
        }
    }

    pub fn string(&self, name: &str) -> Result<String, CommandError> {
        match self.get(name) {
            Some(ArgValue::String(value)) => Ok(value.clone()),
            _ => Err(missing(name)),
        }
    }

    pub fn gamemode(&self, name: &str) -> Result<u8, CommandError> {
        match self.get(name) {
            Some(ArgValue::GameMode(mode)) => Ok(*mode),
            _ => Err(missing(name)),
        }
    }

    pub fn selector(&self, name: &str) -> Result<&EntitySelector, CommandError> {
        match self.get(name) {
            Some(ArgValue::Selector(selector)) => Ok(selector),
            _ => Err(missing(name)),
        }
    }

    pub fn coordinates(&self, name: &str) -> Result<Coordinates, CommandError> {
        match self.get(name) {
            Some(ArgValue::Coordinates(coordinates)) => Ok(*coordinates),
            _ => Err(missing(name)),
        }
    }

    pub fn column(&self, name: &str) -> Result<Column, CommandError> {
        match self.get(name) {
            Some(ArgValue::Column(column)) => Ok(*column),
            _ => Err(missing(name)),
        }
    }

    pub fn rotation(&self, name: &str) -> Result<Rotation, CommandError> {
        match self.get(name) {
            Some(ArgValue::Rotation(rotation)) => Ok(*rotation),
            _ => Err(missing(name)),
        }
    }

    pub fn block(&self, name: &str) -> Result<&BlockInput, CommandError> {
        match self.get(name) {
            Some(ArgValue::Block(block)) => Ok(block),
            _ => Err(missing(name)),
        }
    }

    pub fn item(&self, name: &str) -> Result<&ItemInput, CommandError> {
        match self.get(name) {
            Some(ArgValue::Item(item)) => Ok(item),
            _ => Err(missing(name)),
        }
    }

    pub fn text(&self, name: &str) -> Result<Text, CommandError> {
        match self.get(name) {
            Some(ArgValue::Text(text)) => Ok(text.clone()),
            _ => Err(missing(name)),
        }
    }

    pub fn int_range(&self, name: &str) -> Result<IntRange, CommandError> {
        match self.get(name) {
            Some(ArgValue::IntRange(range)) => Ok(*range),
            _ => Err(missing(name)),
        }
    }

    /// Lo que se llevaba de la línea hasta el argumento `name` (para errores).
    pub fn range(&self, name: &str) -> Option<(usize, usize)> {
        self.args
            .iter()
            .rev()
            .find(|argument| argument.name == name)
            .map(|argument| argument.range)
    }

    /// ¿El camino pasó por el literal `name`? Sirve a ejecutores compartidos.
    pub fn used_literal(&self, word: &str) -> bool {
        self.path
            .iter()
            .any(|(_, start, end)| &self.input[*start..*end] == word)
    }
}
