//! Lector de la línea de comando: port de `com.mojang.brigadier.StringReader`.
//!
//! Trabaja con índices de byte sobre `&str`; solo avanza por caracteres completos, así
//! que un nombre con tildes no parte un carácter por la mitad.

use super::error::CommandError;
use super::text::Text;

#[derive(Debug, Clone)]
pub struct StringReader<'a> {
    input: &'a str,
    cursor: usize,
}

impl<'a> StringReader<'a> {
    pub fn new(input: &'a str) -> Self {
        Self { input, cursor: 0 }
    }

    pub fn string(&self) -> &'a str {
        self.input
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.cursor = cursor.min(self.input.len());
    }

    pub fn remaining(&self) -> &'a str {
        &self.input[self.cursor..]
    }

    pub fn can_read(&self) -> bool {
        self.cursor < self.input.len()
    }

    /// ¿Quedan al menos `count` caracteres?
    pub fn can_read_n(&self, count: usize) -> bool {
        self.remaining().chars().nth(count - 1).is_some()
    }

    pub fn peek(&self) -> char {
        self.remaining().chars().next().unwrap_or('\0')
    }

    pub fn peek_at(&self, offset: usize) -> char {
        self.remaining().chars().nth(offset).unwrap_or('\0')
    }

    pub fn read(&mut self) -> char {
        let c = self.peek();
        if self.can_read() {
            self.cursor += c.len_utf8();
        }
        c
    }

    pub fn skip(&mut self) {
        self.read();
    }

    pub fn skip_whitespace(&mut self) {
        while self.can_read() && self.peek().is_whitespace() {
            self.skip();
        }
    }

    /// Error de sintaxis en la posición actual.
    pub fn error(&self, message: Text) -> CommandError {
        CommandError::syntax(message, self.input, self.cursor)
    }

    /// Error de sintaxis en `cursor`.
    pub fn error_at(&self, message: Text, cursor: usize) -> CommandError {
        CommandError::syntax(message, self.input, cursor)
    }

    pub fn is_allowed_number(c: char) -> bool {
        c.is_ascii_digit() || c == '.' || c == '-'
    }

    pub fn is_quoted_string_start(c: char) -> bool {
        c == '"' || c == '\''
    }

    pub fn is_allowed_in_unquoted_string(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' || c == '+'
    }

    fn read_number_text(&mut self) -> &'a str {
        let start = self.cursor;
        while self.can_read() && Self::is_allowed_number(self.peek()) {
            self.skip();
        }
        &self.input[start..self.cursor]
    }

    pub fn read_int(&mut self) -> Result<i32, CommandError> {
        let start = self.cursor;
        let number = self.read_number_text();
        if number.is_empty() {
            return Err(self.error(Text::key("parsing.int.expected")));
        }
        number.parse().map_err(|_| {
            self.cursor = start;
            self.error(Text::translatable("parsing.int.invalid", vec![number.into()]))
        })
    }

    pub fn read_long(&mut self) -> Result<i64, CommandError> {
        let start = self.cursor;
        let number = self.read_number_text();
        if number.is_empty() {
            return Err(self.error(Text::key("parsing.long.expected")));
        }
        number.parse().map_err(|_| {
            self.cursor = start;
            self.error(Text::translatable("parsing.long.invalid", vec![number.into()]))
        })
    }

    pub fn read_double(&mut self) -> Result<f64, CommandError> {
        let start = self.cursor;
        let number = self.read_number_text();
        if number.is_empty() {
            return Err(self.error(Text::key("parsing.double.expected")));
        }
        number.parse().map_err(|_| {
            self.cursor = start;
            self.error(Text::translatable("parsing.double.invalid", vec![number.into()]))
        })
    }

    pub fn read_float(&mut self) -> Result<f32, CommandError> {
        let start = self.cursor;
        let number = self.read_number_text();
        if number.is_empty() {
            return Err(self.error(Text::key("parsing.float.expected")));
        }
        number.parse().map_err(|_| {
            self.cursor = start;
            self.error(Text::translatable("parsing.float.invalid", vec![number.into()]))
        })
    }

    pub fn read_unquoted_string(&mut self) -> &'a str {
        let start = self.cursor;
        while self.can_read() && Self::is_allowed_in_unquoted_string(self.peek()) {
            self.skip();
        }
        &self.input[start..self.cursor]
    }

    /// Lee una cadena entre comillas; la comilla de apertura aún no se ha leído.
    pub fn read_quoted_string(&mut self) -> Result<String, CommandError> {
        if !self.can_read() {
            return Ok(String::new());
        }
        let quote = self.peek();
        if !Self::is_quoted_string_start(quote) {
            return Err(self.error(Text::key("parsing.quote.expected.start")));
        }
        self.skip();
        self.read_string_until(quote)
    }

    /// Lee hasta la comilla `terminator`, con `\` como escape.
    pub fn read_string_until(&mut self, terminator: char) -> Result<String, CommandError> {
        let mut result = String::new();
        let mut escaped = false;
        while self.can_read() {
            let c = self.read();
            if escaped {
                if c == terminator || c == '\\' {
                    result.push(c);
                    escaped = false;
                } else {
                    self.cursor -= c.len_utf8();
                    return Err(self.error(Text::translatable(
                        "parsing.quote.escape",
                        vec![c.to_string().into()],
                    )));
                }
            } else if c == '\\' {
                escaped = true;
            } else if c == terminator {
                return Ok(result);
            } else {
                result.push(c);
            }
        }
        Err(self.error(Text::key("parsing.quote.expected.end")))
    }

    /// Cadena entre comillas o, si no empieza por comilla, sin ellas.
    pub fn read_string(&mut self) -> Result<String, CommandError> {
        if !self.can_read() {
            return Ok(String::new());
        }
        if Self::is_quoted_string_start(self.peek()) {
            let quote = self.read();
            return self.read_string_until(quote);
        }
        Ok(self.read_unquoted_string().to_owned())
    }

    pub fn read_boolean(&mut self) -> Result<bool, CommandError> {
        let start = self.cursor;
        let value = self.read_string()?;
        if value.is_empty() {
            return Err(self.error(Text::key("parsing.bool.expected")));
        }
        match value.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => {
                self.cursor = start;
                Err(self.error(Text::translatable("parsing.bool.invalid", vec![value.into()])))
            }
        }
    }

    pub fn expect(&mut self, c: char) -> Result<(), CommandError> {
        if !self.can_read() || self.peek() != c {
            return Err(self.error(Text::translatable(
                "parsing.expected",
                vec![c.to_string().into()],
            )));
        }
        self.skip();
        Ok(())
    }

    /// Lee hasta el siguiente espacio (o el final): una palabra cualquiera.
    pub fn read_until_space(&mut self) -> &'a str {
        let start = self.cursor;
        while self.can_read() && self.peek() != ' ' {
            self.skip();
        }
        &self.input[start..self.cursor]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_strings_and_booleans_read_like_brigadier() {
        let mut reader = StringReader::new("12 -3.5 hola \"con espacio\" 'c\\'x' true");
        assert_eq!(reader.read_int().unwrap(), 12);
        reader.skip();
        assert_eq!(reader.read_double().unwrap(), -3.5);
        reader.skip();
        assert_eq!(reader.read_string().unwrap(), "hola");
        reader.skip();
        assert_eq!(reader.read_string().unwrap(), "con espacio");
        reader.skip();
        assert_eq!(reader.read_string().unwrap(), "c'x");
        reader.skip();
        assert!(reader.read_boolean().unwrap());
        assert!(!reader.can_read());
    }

    #[test]
    fn a_bad_integer_points_at_its_start() {
        let mut reader = StringReader::new("give 1.5");
        reader.set_cursor(5);
        let error = reader.read_int().unwrap_err();
        assert_eq!(error.context, Some(("give 1.5".to_owned(), 5)));
        assert_eq!(error.message.plain(), "Invalid integer '1.5'");
    }

    #[test]
    fn an_unclosed_quote_is_an_error() {
        let mut reader = StringReader::new("\"abierta");
        assert!(reader.read_string().is_err());
    }
}
