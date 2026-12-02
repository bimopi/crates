//! Codificación de componentes de texto: NBT de red (`ComponentSerialization.TRUSTED_STREAM_CODEC`)
//! y JSON (estado del servidor y desconexión en el login).
//!
//! Las cadenas NBT van en UTF-8 modificado de Java: el carácter nulo ocupa dos bytes y
//! los que están fuera del plano básico (emojis) van como dos sustitutos de tres bytes.
//! Sin esto, un emoji en el chat rompía el paquete.

use mc_commands::domain::text::{Style, Text, TextContent};

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;

/// Escribe una cadena en UTF-8 modificado con su longitud en `u16`.
pub fn write_mutf8(out: &mut Vec<u8>, text: &str) {
    let mut bytes = Vec::with_capacity(text.len());
    for unit in text.encode_utf16() {
        match unit {
            0x0001..=0x007f => bytes.push(unit as u8),
            0x0000 | 0x0080..=0x07ff => {
                bytes.push(0xc0 | ((unit >> 6) & 0x1f) as u8);
                bytes.push(0x80 | (unit & 0x3f) as u8);
            }
            _ => {
                bytes.push(0xe0 | ((unit >> 12) & 0x0f) as u8);
                bytes.push(0x80 | ((unit >> 6) & 0x3f) as u8);
                bytes.push(0x80 | (unit & 0x3f) as u8);
            }
        }
    }
    // Una cadena NBT no pasa de 65535 bytes: se corta en un carácter completo.
    if bytes.len() > usize::from(u16::MAX) {
        let mut cut = usize::from(u16::MAX);
        while cut > 0 && (bytes[cut] & 0xc0) == 0x80 {
            cut -= 1;
        }
        bytes.truncate(cut);
    }
    out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(&bytes);
}

fn named(out: &mut Vec<u8>, tag: u8, name: &str) {
    out.push(tag);
    write_mutf8(out, name);
}

fn string_field(out: &mut Vec<u8>, name: &str, value: &str) {
    named(out, TAG_STRING, name);
    write_mutf8(out, value);
}

fn bool_field(out: &mut Vec<u8>, name: &str, value: Option<bool>) {
    if let Some(value) = value {
        named(out, TAG_BYTE, name);
        out.push(u8::from(value));
    }
}

fn write_style(out: &mut Vec<u8>, style: &Style) {
    if let Some(color) = &style.color {
        string_field(out, "color", color);
    }
    bool_field(out, "bold", style.bold);
    bool_field(out, "italic", style.italic);
    bool_field(out, "underlined", style.underlined);
    bool_field(out, "strikethrough", style.strikethrough);
    bool_field(out, "obfuscated", style.obfuscated);
    if let Some(insertion) = &style.insertion {
        string_field(out, "insertion", insertion);
    }
    if let Some(click) = &style.click {
        named(out, TAG_COMPOUND, "click_event");
        string_field(out, "action", click.name());
        let (field, value) = click.field();
        string_field(out, field, value);
        out.push(TAG_END);
    }
    if let Some(hover) = &style.hover {
        named(out, TAG_COMPOUND, "hover_event");
        string_field(out, "action", "show_text");
        named(out, TAG_COMPOUND, "value");
        write_compound_body(out, hover);
        out.push(TAG_END);
    }
}

fn write_list(out: &mut Vec<u8>, name: &str, items: &[Text]) {
    named(out, TAG_LIST, name);
    out.push(TAG_COMPOUND);
    out.extend_from_slice(&(items.len() as i32).to_be_bytes());
    for item in items {
        write_compound_body(out, item);
    }
}

/// Los campos de un componente y el `TAG_END` que cierra su compuesto.
fn write_compound_body(out: &mut Vec<u8>, text: &Text) {
    match &text.content {
        TextContent::Literal(value) => string_field(out, "text", value),
        TextContent::Keybind(key) => string_field(out, "keybind", key),
        TextContent::Translatable {
            key,
            args,
            fallback,
        } => {
            string_field(out, "translate", key);
            if let Some(fallback) = fallback {
                string_field(out, "fallback", fallback);
            }
            if !args.is_empty() {
                write_list(out, "with", args);
            }
        }
    }
    write_style(out, &text.style);
    if !text.extra.is_empty() {
        write_list(out, "extra", &text.extra);
    }
    out.push(TAG_END);
}

/// Componente en NBT de red (sin nombre de raíz). Un literal sin estilo va como cadena,
/// como hace vanilla.
pub fn write_nbt(out: &mut Vec<u8>, text: &Text) {
    if let (true, TextContent::Literal(value)) = (text.is_plain(), &text.content) {
        out.push(TAG_STRING);
        write_mutf8(out, value);
        return;
    }
    out.push(TAG_COMPOUND);
    write_compound_body(out, text);
}

/// `Optional<Component>`: un booleano y, si hay, el componente.
pub fn write_optional_nbt(out: &mut Vec<u8>, text: Option<&Text>) {
    match text {
        Some(text) => {
            out.push(1);
            write_nbt(out, text);
        }
        None => out.push(0),
    }
}

fn json_string(value: &str) -> String {
    serde_json::Value::String(value.to_owned()).to_string()
}

fn json_style(fields: &mut Vec<String>, style: &Style) {
    if let Some(color) = &style.color {
        fields.push(format!("\"color\":{}", json_string(color)));
    }
    for (name, value) in [
        ("bold", style.bold),
        ("italic", style.italic),
        ("underlined", style.underlined),
        ("strikethrough", style.strikethrough),
        ("obfuscated", style.obfuscated),
    ] {
        if let Some(value) = value {
            fields.push(format!("\"{name}\":{value}"));
        }
    }
    if let Some(insertion) = &style.insertion {
        fields.push(format!("\"insertion\":{}", json_string(insertion)));
    }
    if let Some(click) = &style.click {
        let (field, value) = click.field();
        fields.push(format!(
            "\"click_event\":{{\"action\":\"{}\",\"{field}\":{}}}",
            click.name(),
            json_string(value)
        ));
    }
    if let Some(hover) = &style.hover {
        fields.push(format!(
            "\"hover_event\":{{\"action\":\"show_text\",\"value\":{}}}",
            to_json(hover)
        ));
    }
}

/// Componente en JSON, para el estado del servidor y la desconexión del login.
pub fn to_json(text: &Text) -> String {
    let mut fields = Vec::new();
    match &text.content {
        TextContent::Literal(value) => fields.push(format!("\"text\":{}", json_string(value))),
        TextContent::Keybind(key) => fields.push(format!("\"keybind\":{}", json_string(key))),
        TextContent::Translatable {
            key,
            args,
            fallback,
        } => {
            fields.push(format!("\"translate\":{}", json_string(key)));
            if let Some(fallback) = fallback {
                fields.push(format!("\"fallback\":{}", json_string(fallback)));
            }
            if !args.is_empty() {
                let args: Vec<String> = args.iter().map(to_json).collect();
                fields.push(format!("\"with\":[{}]", args.join(",")));
            }
        }
    }
    json_style(&mut fields, &text.style);
    if !text.extra.is_empty() {
        let extra: Vec<String> = text.extra.iter().map(to_json).collect();
        fields.push(format!("\"extra\":[{}]", extra.join(",")));
    }
    format!("{{{}}}", fields.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_literals_are_a_bare_string_tag() {
        let mut out = Vec::new();
        write_nbt(&mut out, &Text::literal("hi"));
        assert_eq!(out, vec![TAG_STRING, 0, 2, b'h', b'i']);
    }

    #[test]
    fn translations_carry_their_arguments_as_a_compound_list() {
        let mut out = Vec::new();
        write_nbt(
            &mut out,
            &Text::translatable("a.b", vec![Text::literal("x")]).color("red"),
        );
        let mut expected = vec![TAG_COMPOUND];
        expected.extend_from_slice(&[TAG_STRING, 0, 9]);
        expected.extend_from_slice(b"translate");
        expected.extend_from_slice(&[0, 3]);
        expected.extend_from_slice(b"a.b");
        expected.extend_from_slice(&[TAG_LIST, 0, 4]);
        expected.extend_from_slice(b"with");
        expected.extend_from_slice(&[TAG_COMPOUND, 0, 0, 0, 1]);
        expected.extend_from_slice(&[TAG_STRING, 0, 4]);
        expected.extend_from_slice(b"text");
        expected.extend_from_slice(&[0, 1, b'x', TAG_END]);
        expected.extend_from_slice(&[TAG_STRING, 0, 5]);
        expected.extend_from_slice(b"color");
        expected.extend_from_slice(&[0, 3]);
        expected.extend_from_slice(b"red");
        expected.push(TAG_END);
        assert_eq!(out, expected);
    }

    #[test]
    fn emoji_and_nul_use_modified_utf8() {
        let mut out = Vec::new();
        write_mutf8(&mut out, "\u{0}😀");
        // nulo (2 bytes) + dos sustitutos (3 + 3 bytes).
        assert_eq!(
            out,
            vec![0, 8, 0xc0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80]
        );
    }

    #[test]
    fn json_matches_the_component_codec() {
        let text = Text::translatable("multiplayer.disconnect.kicked", vec![])
            .append(Text::literal("\"x\""));
        assert_eq!(
            to_json(&text),
            r#"{"translate":"multiplayer.disconnect.kicked","extra":[{"text":"\"x\""}]}"#
        );
    }
}
