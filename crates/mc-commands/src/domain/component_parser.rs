//! Lee un componente de texto como lo escribe un jugador en `/tellraw` o `/title`:
//! JSON (`{"text":"hola","color":"red"}`) o SNBT (`{text:'hola',color:red}`), una
//! cadena suelta o una lista. Port reducido de `ComponentArgument` + `TagParser`.

use super::error::CommandError;
use super::reader::StringReader;
use super::text::{ClickAction, Style, Text, TextContent};

/// Valor genérico de JSON/SNBT.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Str(String),
    Number(String),
    Bool(bool),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
}

fn invalid(reader: &StringReader, start: usize, detail: &str) -> CommandError {
    reader.error_at(
        Text::translatable("argument.component.invalid", vec![detail.into()]),
        start,
    )
}

pub fn parse_component(reader: &mut StringReader) -> Result<Text, CommandError> {
    let start = reader.cursor();
    let value = read_value(reader, start)?;
    to_text(&value).ok_or_else(|| invalid(reader, start, "componente no válido"))
}

fn read_value(reader: &mut StringReader, start: usize) -> Result<Value, CommandError> {
    reader.skip_whitespace();
    if !reader.can_read() {
        return Err(invalid(reader, start, "falta un valor"));
    }
    match reader.peek() {
        '{' => {
            reader.skip();
            let mut fields = Vec::new();
            reader.skip_whitespace();
            if reader.peek() == '}' {
                reader.skip();
                return Ok(Value::Object(fields));
            }
            loop {
                reader.skip_whitespace();
                let key = read_key(reader, start)?;
                reader.skip_whitespace();
                if reader.peek() != ':' {
                    return Err(invalid(reader, start, "se esperaba ':'"));
                }
                reader.skip();
                let value = read_value(reader, start)?;
                fields.push((key, value));
                reader.skip_whitespace();
                match reader.read() {
                    ',' => continue,
                    '}' => return Ok(Value::Object(fields)),
                    _ => return Err(invalid(reader, start, "se esperaba ',' o '}'")),
                }
            }
        }
        '[' => {
            reader.skip();
            let mut items = Vec::new();
            reader.skip_whitespace();
            if reader.peek() == ']' {
                reader.skip();
                return Ok(Value::List(items));
            }
            loop {
                items.push(read_value(reader, start)?);
                reader.skip_whitespace();
                match reader.read() {
                    ',' => continue,
                    ']' => return Ok(Value::List(items)),
                    _ => return Err(invalid(reader, start, "se esperaba ',' o ']'")),
                }
            }
        }
        '"' | '\'' => {
            let quote = reader.read();
            Ok(Value::Str(read_json_string(reader, quote, start)?))
        }
        _ => {
            let word_start = reader.cursor();
            while reader.can_read() {
                let c = reader.peek();
                if StringReader::is_allowed_in_unquoted_string(c) {
                    reader.skip();
                } else {
                    break;
                }
            }
            let word = &reader.string()[word_start..reader.cursor()];
            if word.is_empty() {
                return Err(invalid(reader, start, "valor no válido"));
            }
            Ok(match word {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ if looks_numeric(word) => Value::Number(word.to_owned()),
                _ => Value::Str(word.to_owned()),
            })
        }
    }
}

fn looks_numeric(word: &str) -> bool {
    let trimmed = word.trim_end_matches(['b', 'B', 's', 'S', 'l', 'L', 'f', 'F', 'd', 'D']);
    !trimmed.is_empty() && trimmed.parse::<f64>().is_ok()
}

fn read_key(reader: &mut StringReader, start: usize) -> Result<String, CommandError> {
    if StringReader::is_quoted_string_start(reader.peek()) {
        let quote = reader.read();
        return read_json_string(reader, quote, start);
    }
    let key = reader.read_unquoted_string();
    if key.is_empty() {
        return Err(invalid(reader, start, "se esperaba una clave"));
    }
    Ok(key.to_owned())
}

/// Cadena con los escapes de JSON (`\n`, `é`) además de los de Brigadier.
fn read_json_string(reader: &mut StringReader, quote: char, start: usize) -> Result<String, CommandError> {
    let mut out = String::new();
    while reader.can_read() {
        let c = reader.read();
        if c == quote {
            return Ok(out);
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let escaped = reader.read();
        match escaped {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'u' => {
                let mut code = String::new();
                for _ in 0..4 {
                    code.push(reader.read());
                }
                let value = u32::from_str_radix(&code, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| invalid(reader, start, "escape \\u no válido"))?;
                out.push(value);
            }
            '\0' => break,
            other => out.push(other),
        }
    }
    Err(invalid(reader, start, "cadena sin cerrar"))
}

fn field<'v>(fields: &'v [(String, Value)], name: &str) -> Option<&'v Value> {
    fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

fn as_bool(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(flag) => Some(*flag),
        Value::Number(number) => Some(number.trim_end_matches(['b', 'B']) != "0"),
        Value::Str(text) => match text.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn as_string(value: &Value) -> Option<String> {
    match value {
        Value::Str(text) | Value::Number(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn to_text(value: &Value) -> Option<Text> {
    match value {
        Value::Str(text) | Value::Number(text) => Some(Text::literal(text.clone())),
        Value::Bool(flag) => Some(Text::literal(flag.to_string())),
        Value::List(items) => {
            // Como vanilla: el primero es el padre y el resto sus hijos.
            let mut iter = items.iter();
            let mut first = to_text(iter.next()?)?;
            for item in iter {
                first.extra.push(to_text(item)?);
            }
            Some(first)
        }
        Value::Object(fields) => {
            let content = if let Some(text) = field(fields, "text") {
                TextContent::Literal(as_string(text)?)
            } else if let Some(key) = field(fields, "translate") {
                let args = match field(fields, "with") {
                    Some(Value::List(items)) => items.iter().map(to_text).collect::<Option<Vec<_>>>()?,
                    _ => Vec::new(),
                };
                TextContent::Translatable {
                    key: as_string(key)?,
                    args,
                    fallback: field(fields, "fallback").and_then(as_string),
                }
            } else if let Some(key) = field(fields, "keybind") {
                TextContent::Keybind(as_string(key)?)
            } else if let Some(selector) = field(fields, "selector") {
                // Sin resolver: el comando que lo use cambia el texto por los nombres.
                TextContent::Literal(as_string(selector)?)
            } else {
                // `{"color":"red","extra":[...]}`: contenido vacío, como vanilla.
                TextContent::Literal(String::new())
            };
            let mut style = Style {
                color: field(fields, "color").and_then(as_string),
                bold: as_bool(field(fields, "bold")),
                italic: as_bool(field(fields, "italic")),
                underlined: as_bool(field(fields, "underlined")),
                strikethrough: as_bool(field(fields, "strikethrough")),
                obfuscated: as_bool(field(fields, "obfuscated")),
                insertion: field(fields, "insertion").and_then(as_string),
                click: None,
                hover: None,
            };
            if let Some(Value::Object(click)) = field(fields, "click_event").or(field(fields, "clickEvent")) {
                style.click = click_action(click);
            }
            if let Some(Value::Object(hover)) = field(fields, "hover_event").or(field(fields, "hoverEvent")) {
                let shown = field(hover, "value").or(field(hover, "contents"));
                style.hover = shown.and_then(to_text).map(Box::new);
            }
            let extra = match field(fields, "extra") {
                Some(Value::List(items)) => items.iter().map(to_text).collect::<Option<Vec<_>>>()?,
                _ => Vec::new(),
            };
            Some(Text {
                content,
                style,
                extra,
            })
        }
    }
}

fn click_action(fields: &[(String, Value)]) -> Option<ClickAction> {
    let action = as_string(field(fields, "action")?)?;
    let value = field(fields, "url")
        .or(field(fields, "command"))
        .or(field(fields, "value"))
        .and_then(as_string)?;
    Some(match action.as_str() {
        "open_url" => ClickAction::OpenUrl(value),
        "run_command" => ClickAction::RunCommand(value),
        "suggest_command" => ClickAction::SuggestCommand(value),
        "copy_to_clipboard" => ClickAction::CopyToClipboard(value),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Text {
        parse_component(&mut StringReader::new(text)).unwrap()
    }

    #[test]
    fn json_snbt_strings_and_lists_become_text() {
        let json = parse(r#"{"text":"Hola","color":"red","bold":true}"#);
        assert_eq!(json.plain(), "Hola");
        assert_eq!(json.style.color.as_deref(), Some("red"));
        assert_eq!(json.style.bold, Some(true));

        let snbt = parse("{text:'Adiós',italic:1b}");
        assert_eq!(snbt.plain(), "Adiós");
        assert_eq!(snbt.style.italic, Some(true));

        assert_eq!(parse("\"solo texto\"").plain(), "solo texto");
        assert_eq!(parse(r#"["a",{"text":"b"},"c"]"#).plain(), "abc");

        let translated = parse(r#"{"translate":"chat.type.text","with":["Steve","hola"]}"#);
        assert_eq!(translated.plain(), "<Steve> hola");
    }

    #[test]
    fn broken_components_are_rejected() {
        assert!(parse_component(&mut StringReader::new("{\"text\":")).is_err());
        assert!(parse_component(&mut StringReader::new("{\"text\" \"a\"}")).is_err());
    }
}
