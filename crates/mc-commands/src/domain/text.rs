//! Componentes de texto (`net.minecraft.network.chat.Component`).
//!
//! Los comandos de vanilla responden con claves de traducción (`commands.gamemode.success.self`)
//! y el cliente las muestra en su idioma. Aquí se modela lo mismo: un texto literal o una
//! traducción con sus argumentos, un estilo y una lista de hijos. La codificación a NBT o
//! JSON vive en la red; este tipo no sabe de bytes.

/// Contenido de un componente.
#[derive(Debug, Clone, PartialEq)]
pub enum TextContent {
    Literal(String),
    Translatable {
        key: String,
        args: Vec<Text>,
        /// Texto que el cliente usa si no conoce la clave.
        fallback: Option<String>,
    },
    /// Tecla configurada del cliente (`key.jump`).
    Keybind(String),
}

/// Colores con nombre de `ChatFormatting`, en el orden de su id.
pub const NAMED_COLORS: [&str; 16] = [
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "dark_gray",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
];

/// Estilo de un componente. `None` hereda del padre, como en vanilla.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    /// Nombre de color (`red`) o `#RRGGBB`.
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underlined: Option<bool>,
    pub strikethrough: Option<bool>,
    pub obfuscated: Option<bool>,
    /// Texto que se inserta en el chat con mayús-clic.
    pub insertion: Option<String>,
    /// Acción al hacer clic.
    pub click: Option<ClickAction>,
    /// Texto que aparece al pasar el ratón.
    pub hover: Option<Box<Text>>,
}

impl Style {
    pub fn is_empty(&self) -> bool {
        *self == Style::default()
    }
}

/// `ClickEvent` de vanilla, solo las acciones que manda un servidor.
#[derive(Debug, Clone, PartialEq)]
pub enum ClickAction {
    OpenUrl(String),
    RunCommand(String),
    SuggestCommand(String),
    CopyToClipboard(String),
}

impl ClickAction {
    /// Nombre de la acción en el formato de red (`suggest_command`).
    pub fn name(&self) -> &'static str {
        match self {
            ClickAction::OpenUrl(_) => "open_url",
            ClickAction::RunCommand(_) => "run_command",
            ClickAction::SuggestCommand(_) => "suggest_command",
            ClickAction::CopyToClipboard(_) => "copy_to_clipboard",
        }
    }

    /// El campo que acompaña a la acción (`url`, `command` o `value`) y su valor.
    pub fn field(&self) -> (&'static str, &str) {
        match self {
            ClickAction::OpenUrl(url) => ("url", url),
            ClickAction::RunCommand(command) | ClickAction::SuggestCommand(command) => {
                ("command", command)
            }
            ClickAction::CopyToClipboard(value) => ("value", value),
        }
    }
}

/// Un componente de texto con su estilo y sus hijos.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub content: TextContent,
    pub style: Style,
    pub extra: Vec<Text>,
}

impl Text {
    pub fn literal(text: impl Into<String>) -> Self {
        Self {
            content: TextContent::Literal(text.into()),
            style: Style::default(),
            extra: Vec::new(),
        }
    }

    pub fn empty() -> Self {
        Self::literal("")
    }

    pub fn translatable(key: impl Into<String>, args: Vec<Text>) -> Self {
        Self {
            content: TextContent::Translatable {
                key: key.into(),
                args,
                fallback: None,
            },
            style: Style::default(),
            extra: Vec::new(),
        }
    }

    /// Traducción sin argumentos.
    pub fn key(key: impl Into<String>) -> Self {
        Self::translatable(key, Vec::new())
    }

    pub fn color(mut self, color: &str) -> Self {
        self.style.color = Some(color.to_owned());
        self
    }

    pub fn italic(mut self) -> Self {
        self.style.italic = Some(true);
        self
    }

    pub fn bold(mut self) -> Self {
        self.style.bold = Some(true);
        self
    }

    pub fn underlined(mut self) -> Self {
        self.style.underlined = Some(true);
        self
    }

    pub fn on_click(mut self, action: ClickAction) -> Self {
        self.style.click = Some(action);
        self
    }

    pub fn on_hover(mut self, text: Text) -> Self {
        self.style.hover = Some(Box::new(text));
        self
    }

    pub fn append(mut self, child: Text) -> Self {
        self.extra.push(child);
        self
    }

    /// ¿Es un texto literal sin estilo ni hijos? Se puede mandar como cadena simple.
    pub fn is_plain(&self) -> bool {
        matches!(self.content, TextContent::Literal(_)) && self.style.is_empty() && self.extra.is_empty()
    }

    /// Texto sin formato, como lo vería alguien sin traducciones: los literales tal cual
    /// y las traducciones con su clave (o su texto de reserva) y sus argumentos.
    /// Lo usan la consola, RCON y el registro.
    pub fn plain(&self) -> String {
        let mut out = String::new();
        self.write_plain(&mut out);
        out
    }

    fn write_plain(&self, out: &mut String) {
        match &self.content {
            TextContent::Literal(text) => out.push_str(text),
            TextContent::Keybind(key) => out.push_str(key),
            TextContent::Translatable { key, args, fallback } => {
                let pattern = english(key)
                    .map(str::to_owned)
                    .or_else(|| fallback.clone());
                match pattern {
                    Some(pattern) => out.push_str(&format_pattern(&pattern, args)),
                    None => {
                        out.push_str(key);
                        if !args.is_empty() {
                            let rendered: Vec<String> = args.iter().map(Text::plain).collect();
                            out.push_str(&format!(" [{}]", rendered.join(", ")));
                        }
                    }
                }
            }
        }
        for child in &self.extra {
            child.write_plain(out);
        }
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Text::literal(text)
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Text::literal(text)
    }
}

/// Sustituye `%s` y `%1$s` por los argumentos, como `TranslatableContents`.
pub fn format_pattern(pattern: &str, args: &[Text]) -> String {
    let mut out = String::new();
    let mut next = 0usize;
    let mut chars = pattern.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.peek().map(|(_, c)| *c) {
            Some('%') => {
                chars.next();
                out.push('%');
            }
            Some('s') => {
                chars.next();
                if let Some(arg) = args.get(next) {
                    out.push_str(&arg.plain());
                }
                next += 1;
            }
            Some(d) if d.is_ascii_digit() => {
                let mut digits = String::new();
                while let Some((_, d)) = chars.peek() {
                    if d.is_ascii_digit() {
                        digits.push(*d);
                        chars.next();
                    } else {
                        break;
                    }
                }
                // `%1$s`
                if chars.peek().map(|(_, c)| *c) == Some('$') {
                    chars.next();
                    if chars.peek().map(|(_, c)| *c) == Some('s') {
                        chars.next();
                    }
                }
                let index = digits.parse::<usize>().unwrap_or(1).saturating_sub(1);
                if let Some(arg) = args.get(index) {
                    out.push_str(&arg.plain());
                }
            }
            _ => out.push('%'),
        }
    }
    out
}

/// Textos en inglés de las claves que usan los comandos, para la consola y RCON (el
/// servidor de vanilla también los resuelve con su `en_us.json` al escribir el registro).
/// Lo que no está aquí sale como clave y argumentos.
pub fn english(key: &str) -> Option<&'static str> {
    super::lang::lookup(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_takes_positional_and_sequential_arguments() {
        let args = [Text::literal("Steve"), Text::literal("Alex")];
        assert_eq!(format_pattern("%s y %s", &args), "Steve y Alex");
        assert_eq!(format_pattern("%2$s antes que %1$s", &args), "Alex antes que Steve");
        assert_eq!(format_pattern("100%%", &args), "100%");
    }

    #[test]
    fn plain_text_resolves_known_keys_and_falls_back_to_the_key() {
        let known = Text::translatable("commands.kill.success.single", vec!["Steve".into()]);
        assert_eq!(known.plain(), "Killed Steve");
        let unknown = Text::translatable("una.clave.rara", vec!["x".into()]);
        assert_eq!(unknown.plain(), "una.clave.rara [x]");
        let nested = Text::literal("a").append(Text::literal("b"));
        assert_eq!(nested.plain(), "ab");
    }
}
