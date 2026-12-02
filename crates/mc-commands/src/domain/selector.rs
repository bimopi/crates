//! Selectores de entidad (`@a`, `@p[distance=..5]`, un nombre o un UUID).
//! Port de `EntitySelectorParser`, `EntitySelectorOptions` y `EntitySelector`.

use super::error::CommandError;
use super::ranges::{FloatRange, IntRange};
use super::reader::StringReader;
use super::text::Text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorSort {
    Arbitrary,
    Nearest,
    Furthest,
    Random,
}

/// Una condición que puede ir negada con `!` (`gamemode=!creative`).
#[derive(Debug, Clone, PartialEq)]
pub struct Negatable<T> {
    pub value: T,
    pub negated: bool,
}

impl<T: PartialEq> Negatable<T> {
    fn accepts(&self, actual: &T) -> bool {
        (self.value == *actual) != self.negated
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SelectorTarget {
    /// Un jugador por su nombre (sin distinguir mayúsculas, como `getPlayerByName`).
    Name(String),
    /// Una entidad por su UUID.
    Uuid(u128),
    /// `@p`, `@a`, `@r`, `@s`, `@e`, `@n`.
    Variable(char),
}

/// Un selector ya leído. No sabe de jugadores: `select` filtra los candidatos.
#[derive(Debug, Clone, PartialEq)]
pub struct EntitySelector {
    pub target: SelectorTarget,
    pub max_results: usize,
    /// Puede devolver entidades que no son jugadores.
    pub includes_entities: bool,
    pub sort: SelectorSort,
    pub names: Vec<Negatable<String>>,
    pub types: Vec<Negatable<String>>,
    pub gamemodes: Vec<Negatable<u8>>,
    pub tags: Vec<Negatable<String>>,
    pub teams: Vec<Negatable<String>>,
    pub distance: Option<FloatRange>,
    pub level: Option<IntRange>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    pub dx: Option<f64>,
    pub dy: Option<f64>,
    pub dz: Option<f64>,
    pub x_rotation: Option<FloatRange>,
    pub y_rotation: Option<FloatRange>,
}

/// Lo que el selector necesita saber de cada entidad candidata.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub id: i32,
    pub uuid: u128,
    pub name: String,
    /// `minecraft:player`, `minecraft:cow`...
    pub entity_type: String,
    pub is_player: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    /// Modo de juego (0–3) si es un jugador.
    pub gamemode: Option<u8>,
    pub level: i32,
    pub tags: Vec<String>,
    pub team: Option<String>,
}

/// Desde dónde se evalúa el selector: la entidad que ejecuta (para `@s`) y su posición.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SelectorOrigin {
    pub entity: Option<i32>,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Semilla para `@r` y `sort=random`.
    pub seed: u64,
}

pub const GAMEMODE_NAMES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];

pub fn gamemode_by_name(name: &str) -> Option<u8> {
    GAMEMODE_NAMES
        .iter()
        .position(|candidate| *candidate == name)
        .map(|index| index as u8)
}

impl EntitySelector {
    fn new(target: SelectorTarget) -> Self {
        Self {
            target,
            max_results: usize::MAX,
            includes_entities: true,
            sort: SelectorSort::Arbitrary,
            names: Vec::new(),
            types: Vec::new(),
            gamemodes: Vec::new(),
            tags: Vec::new(),
            teams: Vec::new(),
            distance: None,
            level: None,
            x: None,
            y: None,
            z: None,
            dx: None,
            dy: None,
            dz: None,
            x_rotation: None,
            y_rotation: None,
        }
    }

    /// Lee un selector, un nombre de jugador o un UUID.
    pub fn parse(reader: &mut StringReader) -> Result<Self, CommandError> {
        if reader.can_read() && reader.peek() == '@' {
            reader.skip();
            return Self::parse_variable(reader);
        }
        let start = reader.cursor();
        let text = reader.read_string()?;
        if let Some(uuid) = parse_uuid(&text) {
            let mut selector = Self::new(SelectorTarget::Uuid(uuid));
            selector.max_results = 1;
            return Ok(selector);
        }
        if text.is_empty() || text.chars().count() > 16 {
            reader.set_cursor(start);
            return Err(reader.error(Text::key("argument.entity.invalid")));
        }
        let mut selector = Self::new(SelectorTarget::Name(text));
        selector.max_results = 1;
        selector.includes_entities = false;
        Ok(selector)
    }

    fn parse_variable(reader: &mut StringReader) -> Result<Self, CommandError> {
        if !reader.can_read() {
            return Err(reader.error(Text::key("argument.entity.selector.missing")));
        }
        let start = reader.cursor();
        let kind = reader.read();
        let mut selector = Self::new(SelectorTarget::Variable(kind));
        match kind {
            'p' => {
                selector.max_results = 1;
                selector.includes_entities = false;
                selector.sort = SelectorSort::Nearest;
            }
            'a' => selector.includes_entities = false,
            'r' => {
                selector.max_results = 1;
                selector.includes_entities = false;
                selector.sort = SelectorSort::Random;
            }
            's' => selector.max_results = 1,
            'e' => {}
            'n' => {
                selector.max_results = 1;
                selector.sort = SelectorSort::Nearest;
            }
            _ => {
                reader.set_cursor(start);
                return Err(reader.error(Text::translatable(
                    "argument.entity.selector.unknown",
                    vec![format!("@{kind}").into()],
                )));
            }
        }
        if !selector.includes_entities {
            selector.types.push(Negatable {
                value: "minecraft:player".to_owned(),
                negated: false,
            });
        }
        if reader.can_read() && reader.peek() == '[' {
            reader.skip();
            selector.parse_options(reader)?;
        }
        Ok(selector)
    }

    fn parse_options(&mut self, reader: &mut StringReader) -> Result<(), CommandError> {
        reader.skip_whitespace();
        while reader.can_read() && reader.peek() != ']' {
            reader.skip_whitespace();
            let key_start = reader.cursor();
            let key = reader.read_string()?;
            reader.skip_whitespace();
            if !reader.can_read() || reader.peek() != '=' {
                reader.set_cursor(key_start);
                return Err(reader.error(Text::translatable(
                    "argument.entity.options.valueless",
                    vec![key.into()],
                )));
            }
            reader.skip();
            reader.skip_whitespace();
            self.parse_option(reader, &key, key_start)?;
            reader.skip_whitespace();
            if !reader.can_read() {
                break;
            }
            if reader.peek() == ',' {
                reader.skip();
                continue;
            }
            if reader.peek() != ']' {
                return Err(reader.error(Text::key("argument.entity.options.unterminated")));
            }
        }
        if !reader.can_read() {
            return Err(reader.error(Text::key("argument.entity.options.unterminated")));
        }
        reader.skip();
        Ok(())
    }

    fn parse_option(
        &mut self,
        reader: &mut StringReader,
        key: &str,
        key_start: usize,
    ) -> Result<(), CommandError> {
        match key {
            "name" => {
                let negated = read_negation(reader);
                let value = reader.read_string()?;
                self.names.push(Negatable { value, negated });
            }
            "distance" => {
                let start = reader.cursor();
                let range = FloatRange::parse(reader)?;
                if range.min.is_some_and(|min| min < 0.0) || range.max.is_some_and(|max| max < 0.0) {
                    reader.set_cursor(start);
                    return Err(reader.error(Text::key("argument.entity.options.distance.negative")));
                }
                self.distance = Some(range);
            }
            "level" => {
                let start = reader.cursor();
                let range = IntRange::parse(reader)?;
                if range.min.is_some_and(|min| min < 0) || range.max.is_some_and(|max| max < 0) {
                    reader.set_cursor(start);
                    return Err(reader.error(Text::key("argument.entity.options.level.negative")));
                }
                self.level = Some(range);
            }
            "x" => self.x = Some(reader.read_double()?),
            "y" => self.y = Some(reader.read_double()?),
            "z" => self.z = Some(reader.read_double()?),
            "dx" => self.dx = Some(reader.read_double()?),
            "dy" => self.dy = Some(reader.read_double()?),
            "dz" => self.dz = Some(reader.read_double()?),
            "x_rotation" => self.x_rotation = Some(FloatRange::parse(reader)?),
            "y_rotation" => self.y_rotation = Some(FloatRange::parse(reader)?),
            "limit" => {
                let start = reader.cursor();
                let limit = reader.read_int()?;
                if limit < 1 {
                    reader.set_cursor(start);
                    return Err(reader.error(Text::key("argument.entity.options.limit.toosmall")));
                }
                self.max_results = limit as usize;
            }
            "sort" => {
                let start = reader.cursor();
                let name = reader.read_unquoted_string();
                self.sort = match name {
                    "nearest" => SelectorSort::Nearest,
                    "furthest" => SelectorSort::Furthest,
                    "random" => SelectorSort::Random,
                    "arbitrary" => SelectorSort::Arbitrary,
                    _ => {
                        reader.set_cursor(start);
                        return Err(reader.error(Text::translatable(
                            "argument.entity.options.sort.irreversible",
                            vec![name.into()],
                        )));
                    }
                };
            }
            "gamemode" => {
                let start = reader.cursor();
                let negated = read_negation(reader);
                let name = reader.read_unquoted_string();
                let Some(mode) = gamemode_by_name(name) else {
                    reader.set_cursor(start);
                    return Err(reader.error(Text::translatable(
                        "argument.entity.options.mode.invalid",
                        vec![name.into()],
                    )));
                };
                self.gamemodes.push(Negatable { value: mode, negated });
            }
            "team" => {
                let negated = read_negation(reader);
                let value = reader.read_unquoted_string().to_owned();
                self.teams.push(Negatable { value, negated });
            }
            "tag" => {
                let negated = read_negation(reader);
                let value = reader.read_unquoted_string().to_owned();
                self.tags.push(Negatable { value, negated });
            }
            "type" => {
                let negated = read_negation(reader);
                let start = reader.cursor();
                let id = read_identifier(reader);
                if id.is_empty() {
                    reader.set_cursor(start);
                    return Err(reader.error(Text::key("argument.id.invalid")));
                }
                let id = qualify(&id);
                if id == "minecraft:player" && !negated {
                    self.includes_entities = false;
                }
                self.types.push(Negatable { value: id, negated });
            }
            "nbt" | "scores" | "advancements" | "predicate" => {
                // Se aceptan para que el comando se pueda escribir; sin datos de entidad
                // todavía no filtran nada.
                skip_value(reader)?;
            }
            _ => {
                reader.set_cursor(key_start);
                return Err(reader.error(Text::translatable(
                    "argument.entity.options.unknown",
                    vec![key.into()],
                )));
            }
        }
        Ok(())
    }

    /// ¿Es `@s`?
    pub fn is_self(&self) -> bool {
        self.target == SelectorTarget::Variable('s')
    }

    /// Los índices de `candidates` que cumplen el selector, ordenados y limitados.
    pub fn select(&self, candidates: &[Candidate], origin: &SelectorOrigin) -> Vec<usize> {
        let ox = self.x.unwrap_or(origin.x);
        let oy = self.y.unwrap_or(origin.y);
        let oz = self.z.unwrap_or(origin.z);
        let mut found: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| self.matches(candidate, origin, (ox, oy, oz)))
            .map(|(index, _)| index)
            .collect();
        let distance = |index: &usize| {
            let c = &candidates[*index];
            (c.x - ox).powi(2) + (c.y - oy).powi(2) + (c.z - oz).powi(2)
        };
        match self.sort {
            SelectorSort::Arbitrary => {}
            SelectorSort::Nearest => found.sort_by(|a, b| distance(a).total_cmp(&distance(b))),
            SelectorSort::Furthest => found.sort_by(|a, b| distance(b).total_cmp(&distance(a))),
            SelectorSort::Random => shuffle(&mut found, origin.seed),
        }
        found.truncate(self.max_results);
        found
    }

    fn matches(&self, candidate: &Candidate, origin: &SelectorOrigin, centre: (f64, f64, f64)) -> bool {
        match &self.target {
            SelectorTarget::Name(name) => {
                return candidate.is_player && candidate.name.eq_ignore_ascii_case(name);
            }
            SelectorTarget::Uuid(uuid) => return candidate.uuid == *uuid,
            SelectorTarget::Variable('s') => {
                if origin.entity != Some(candidate.id) {
                    return false;
                }
            }
            SelectorTarget::Variable(_) => {}
        }
        if !self.includes_entities && !candidate.is_player {
            return false;
        }
        if !self.names.iter().all(|name| name.accepts(&candidate.name)) {
            return false;
        }
        if !self.types.iter().all(|kind| kind.accepts(&candidate.entity_type)) {
            return false;
        }
        if !self.gamemodes.is_empty() {
            let Some(mode) = candidate.gamemode else {
                return false;
            };
            // Varias condiciones positivas no pueden cumplirse a la vez; vanilla solo
            // admite una sin negar, así que basta con exigirlas todas.
            if !self.gamemodes.iter().all(|wanted| wanted.accepts(&mode)) {
                return false;
            }
        }
        if !self.tags.iter().all(|tag| {
            let has = if tag.value.is_empty() {
                !candidate.tags.is_empty()
            } else {
                candidate.tags.contains(&tag.value)
            };
            has != tag.negated
        }) {
            return false;
        }
        if !self.teams.iter().all(|team| {
            let on = if team.value.is_empty() {
                candidate.team.is_some()
            } else {
                candidate.team.as_deref() == Some(team.value.as_str())
            };
            on != team.negated
        }) {
            return false;
        }
        if let Some(level) = self.level {
            if !level.contains(candidate.level) {
                return false;
            }
        }
        if let Some(range) = self.distance {
            let distance = ((candidate.x - centre.0).powi(2)
                + (candidate.y - centre.1).powi(2)
                + (candidate.z - centre.2).powi(2))
            .sqrt();
            if !range.contains(distance) {
                return false;
            }
        }
        if self.dx.is_some() || self.dy.is_some() || self.dz.is_some() {
            // Caja de `EntitySelectorParser.createAabb`: de la esquina a la esquina +d.
            let (min_x, max_x) = span(centre.0, self.dx.unwrap_or(0.0));
            let (min_y, max_y) = span(centre.1, self.dy.unwrap_or(0.0));
            let (min_z, max_z) = span(centre.2, self.dz.unwrap_or(0.0));
            // La entidad es una caja de 0,6 × 1,8; basta con que se toquen.
            let inside = candidate.x + 0.3 > min_x
                && candidate.x - 0.3 < max_x
                && candidate.y + 1.8 > min_y
                && candidate.y < max_y
                && candidate.z + 0.3 > min_z
                && candidate.z - 0.3 < max_z;
            if !inside {
                return false;
            }
        }
        if let Some(range) = self.x_rotation {
            if !range.contains_wrapped(f64::from(candidate.pitch)) {
                return false;
            }
        }
        if let Some(range) = self.y_rotation {
            if !range.contains_wrapped(f64::from(candidate.yaw)) {
                return false;
            }
        }
        true
    }
}
include!("selector/span_to_type_player_restricts_to.rs");
