//! Errores de comando: los de sintaxis de Brigadier (`CommandSyntaxException`), que llevan
//! la entrada y la posición del error, y los fallos de ejecución (`sendFailure`).

use super::text::Text;

/// Un error de comando. Va en una caja: los `Result` de los comandos siguen siendo
/// pequeños aunque el texto con estilo ocupe cientos de bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandError(Box<ErrorDetail>);

#[derive(Debug, Clone, PartialEq)]
pub struct ErrorDetail {
    pub message: Text,
    /// Entrada completa y posición donde falló, si es un error de sintaxis.
    pub context: Option<(String, usize)>,
}

impl std::ops::Deref for CommandError {
    type Target = ErrorDetail;

    fn deref(&self) -> &ErrorDetail {
        &self.0
    }
}

impl CommandError {
    /// Fallo de ejecución sin posición (`commands.gamerule.not_set`...).
    pub fn failure(message: Text) -> Self {
        Self(Box::new(ErrorDetail {
            message,
            context: None,
        }))
    }

    /// Fallo con clave de traducción y argumentos.
    pub fn translated(key: &str, args: Vec<Text>) -> Self {
        Self::failure(Text::translatable(key, args))
    }

    /// Error de sintaxis en `cursor` de `input`.
    pub fn syntax(message: Text, input: &str, cursor: usize) -> Self {
        Self(Box::new(ErrorDetail {
            message,
            context: Some((input.to_owned(), cursor)),
        }))
    }

    pub fn is_syntax(&self) -> bool {
        self.context.is_some()
    }

    /// Las líneas que vanilla manda al jugador: el mensaje en rojo y, si hay posición,
    /// la línea de contexto con los últimos 10 caracteres y `<--[HERE]`
    /// (`Commands.performCommand`). `command` es la línea sin la barra.
    pub fn feedback(&self, command: &str) -> Vec<Text> {
        let mut lines = vec![self.message.clone().color("red")];
        if let Some((input, cursor)) = &self.context {
            let cursor = (*cursor).min(input.len());
            let mut context = Text::empty()
                .color("gray")
                .on_click(super::text::ClickAction::SuggestCommand(format!("/{command}")));
            let start = floor_char_boundary(input, cursor.saturating_sub(10));
            if cursor > 10 {
                context = context.append(Text::literal("..."));
            }
            context = context.append(Text::literal(&input[start..cursor]));
            if cursor < input.len() {
                context = context.append(
                    Text::literal(&input[cursor..])
                        .color("red")
                        .underlined(),
                );
            }
            context = context.append(Text::key("command.context.here").color("red").italic());
            lines.push(context);
        }
        lines
    }
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

impl From<Text> for CommandError {
    fn from(message: Text) -> Self {
        Self::failure(message)
    }
}

pub type CommandResult = Result<i32, CommandError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syntax_errors_show_the_last_ten_characters_and_the_marker() {
        let error = CommandError::syntax(Text::key("parsing.int.expected"), "gamemode creative abc", 18);
        let lines = error.feedback("gamemode creative abc");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].plain(), "... creative abc<--[HERE]");
    }

    #[test]
    fn failures_are_a_single_red_line() {
        let error = CommandError::translated("commands.kick.failed", vec![]);
        let lines = error.feedback("kick");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].style.color.as_deref(), Some("red"));
    }
}
