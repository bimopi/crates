//! Dispatcher de comandos: port de `com.mojang.brigadier.CommandDispatcher`.
//!
//! Los comandos son un árbol de nodos literales (`gamemode`) y de argumento
//! (`<target>`). Leer una línea es buscar el camino que la consume entera; ejecutar es
//! llamar al ejecutor del último nodo. El mismo árbol sirve para autocompletar y se
//! describe al cliente en el paquete `Commands` (solo los nodos que puede usar).

use std::collections::{HashMap, VecDeque};

use crate::application::context::{CommandContext, ParsedArgument};
use crate::domain::arguments::ArgumentType;
use crate::domain::error::{CommandError, CommandResult};
use crate::domain::reader::StringReader;
use crate::domain::text::Text;
use crate::domain::wire;
use crate::ports::CommandSource;

/// Ejecutor de un nodo. Devuelve el resultado del comando (como `Command.run`).
pub type Executor<S> = fn(&mut S, &CommandContext) -> CommandResult;
/// Sugerencias propias de un argumento (las que el cliente pide al servidor).
pub type Suggester<S> = fn(&S, &CommandContext) -> Vec<String>;

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Root,
    Literal(String),
    Argument { name: String, kind: ArgumentType },
}

pub struct Node<S: ?Sized> {
    pub kind: NodeKind,
    children: Vec<usize>,
    /// Nivel de permiso necesario para usar el nodo (0 = todos).
    requirement: u8,
    executor: Option<Executor<S>>,
    redirect: Option<usize>,
    suggester: Option<Suggester<S>>,
}

impl<S: ?Sized> Node<S> {
    fn name(&self) -> &str {
        match &self.kind {
            NodeKind::Root => "",
            NodeKind::Literal(name) => name,
            NodeKind::Argument { name, .. } => name,
        }
    }

    fn usage_text(&self) -> String {
        match &self.kind {
            NodeKind::Root => String::new(),
            NodeKind::Literal(name) => name.clone(),
            NodeKind::Argument { name, .. } => format!("<{name}>"),
        }
    }
}

/// Constructor de nodos (`LiteralArgumentBuilder` / `RequiredArgumentBuilder`).
pub struct NodeBuilder<S: ?Sized> {
    kind: NodeKind,
    requirement: u8,
    executor: Option<Executor<S>>,
    children: Vec<NodeBuilder<S>>,
    redirect: Option<Vec<String>>,
    suggester: Option<Suggester<S>>,
}

pub fn literal<S: ?Sized>(name: &str) -> NodeBuilder<S> {
    NodeBuilder {
        kind: NodeKind::Literal(name.to_owned()),
        requirement: 0,
        executor: None,
        children: Vec::new(),
        redirect: None,
        suggester: None,
    }
}

pub fn argument<S: ?Sized>(name: &str, kind: ArgumentType) -> NodeBuilder<S> {
    NodeBuilder {
        kind: NodeKind::Argument {
            name: name.to_owned(),
            kind,
        },
        requirement: 0,
        executor: None,
        children: Vec::new(),
        redirect: None,
        suggester: None,
    }
}

impl<S: ?Sized> NodeBuilder<S> {
    /// `requires(hasPermission(level))`.
    pub fn requires(mut self, level: u8) -> Self {
        self.requirement = level;
        self
    }

    pub fn executes(mut self, executor: Executor<S>) -> Self {
        self.executor = Some(executor);
        self
    }

    pub fn then(mut self, child: NodeBuilder<S>) -> Self {
        self.children.push(child);
        self
    }

    pub fn suggests(mut self, suggester: Suggester<S>) -> Self {
        self.suggester = Some(suggester);
        self
    }

    /// Redirige a un nodo ya registrado, por su camino de literales (`["teleport"]`).
    pub fn redirect(mut self, path: &[&str]) -> Self {
        self.redirect = Some(path.iter().map(|part| (*part).to_owned()).collect());
        self
    }
}

/// Un trozo de la línea con su sugerencia de reemplazo.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestions {
    /// Byte de la línea donde empieza lo que se sustituye.
    pub start: usize,
    pub length: usize,
    pub matches: Vec<String>,
}

/// Resultado de leer una línea: el contexto del mejor camino y hasta dónde llegó.
struct ParseOutcome {
    context: CommandContext,
    cursor: usize,
    errors: Vec<CommandError>,
    executor_node: Option<usize>,
}

pub struct CommandDispatcher<S: ?Sized> {
    nodes: Vec<Node<S>>,
}

const ROOT: usize = 0;

impl<S: CommandSource + ?Sized> Default for CommandDispatcher<S> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::arguments::ArgValue;

    #[derive(Default)]
    struct Probe {
        level: u8,
        log: Vec<String>,
    }

    impl CommandSource for Probe {
        fn permission_level(&self) -> u8 {
            self.level
        }

        fn player_names(&self) -> Vec<String> {
            vec!["Steve".to_owned(), "Alex".to_owned()]
        }
    }

    fn mode_self(source: &mut Probe, context: &CommandContext) -> CommandResult {
        let mode = context.gamemode("gamemode")?;
        source.log.push(format!("self {mode}"));
        Ok(1)
    }

    fn mode_other(source: &mut Probe, context: &CommandContext) -> CommandResult {
        let mode = context.gamemode("gamemode")?;
        let Some(ArgValue::Selector(_)) = context.get("target") else {
            return Err(CommandError::failure(Text::literal("sin objetivo")));
        };
        source.log.push(format!("other {mode}"));
        Ok(1)
    }

    fn say(source: &mut Probe, context: &CommandContext) -> CommandResult {
        let message = context.string("message")?;
        source.log.push(format!("say {message}"));
        Ok(1)
    }

    fn names(_: &Probe, _: &CommandContext) -> Vec<String> {
        vec!["baneado".to_owned(), "otro".to_owned()]
    }

    fn noop(_: &mut Probe, _: &CommandContext) -> CommandResult {
        Ok(1)
    }

    fn dispatcher() -> CommandDispatcher<Probe> {
        let mut dispatcher = CommandDispatcher::new();
        dispatcher.register(
            literal("gamemode").requires(2).then(
                argument("gamemode", ArgumentType::GameMode)
                    .executes(mode_self)
                    .then(argument("target", ArgumentType::players()).executes(mode_other)),
            ),
        );
        dispatcher.register(literal("say").then(argument("message", ArgumentType::Message).executes(say)));
        dispatcher.register(literal("pardon").requires(3).then(argument("targets", ArgumentType::GameProfile).suggests(names).executes(noop)));
        dispatcher.register(literal("msg").then(argument("targets", ArgumentType::players()).then(argument("message", ArgumentType::Message).executes(say))));
        dispatcher.register(literal("tell").redirect(&["msg"]));
        dispatcher
    }

    #[test]
    fn commands_run_their_deepest_executor() {
        let dispatcher = dispatcher();
        let mut probe = Probe { level: 2, ..Probe::default() };
        assert_eq!(dispatcher.execute(&mut probe, "gamemode creative"), Ok(1));
        assert_eq!(dispatcher.execute(&mut probe, "gamemode survival @a"), Ok(1));
        assert_eq!(dispatcher.execute(&mut probe, "say hola mundo"), Ok(1));
        assert_eq!(dispatcher.execute(&mut probe, "tell Steve hola"), Ok(1));
        assert_eq!(probe.log, vec!["self 1", "other 0", "say hola mundo", "say hola"]);
    }

    #[test]
    fn errors_point_where_vanilla_points() {
        let dispatcher = dispatcher();
        let mut probe = Probe { level: 2, ..Probe::default() };
        let unknown = dispatcher.execute(&mut probe, "nada").unwrap_err();
        assert_eq!(unknown.message, Text::key("command.unknown.command"));
        assert_eq!(unknown.context, Some(("nada".to_owned(), 0)));

        let incomplete = dispatcher.execute(&mut probe, "gamemode").unwrap_err();
        assert_eq!(incomplete.message, Text::key("command.unknown.command"));
        assert_eq!(incomplete.context, Some(("gamemode".to_owned(), 8)));

        let bad = dispatcher.execute(&mut probe, "gamemode volar").unwrap_err();
        assert_eq!(bad.message.plain(), "Unknown game mode: volar");
        assert_eq!(bad.context, Some(("gamemode volar".to_owned(), 9)));

        let trailing = dispatcher.execute(&mut probe, "gamemode creative Steve extra").unwrap_err();
        assert_eq!(trailing.message, Text::key("command.unknown.argument"));
    }

    #[test]
    fn permission_hides_commands() {
        let dispatcher = dispatcher();
        let mut probe = Probe::default();
        let error = dispatcher.execute(&mut probe, "gamemode creative").unwrap_err();
        assert_eq!(error.message, Text::key("command.unknown.command"));
        assert!(dispatcher.smart_usage(0).iter().all(|usage| !usage.starts_with("gamemode")));
        assert!(dispatcher.smart_usage(4).iter().any(|usage| usage == "gamemode <gamemode> [<target>]"));
    }

    #[test]
    fn suggestions_complete_literals_arguments_and_names() {
        let dispatcher = dispatcher();
        let probe = Probe { level: 4, ..Probe::default() };
        let commands = dispatcher.suggest(&probe, "ga");
        assert_eq!(commands, Suggestions { start: 0, length: 2, matches: vec!["gamemode".to_owned()] });
        let modes = dispatcher.suggest(&probe, "gamemode c");
        assert_eq!(modes.start, 9);
        assert_eq!(modes.matches, vec!["creative".to_owned()]);
        let players = dispatcher.suggest(&probe, "gamemode creative ");
        assert!(players.matches.contains(&"Steve".to_owned()));
        assert!(players.matches.contains(&"@a".to_owned()));
        let custom = dispatcher.suggest(&probe, "pardon b");
        assert_eq!(custom.matches, vec!["baneado".to_owned()]);
        let redirected = dispatcher.suggest(&probe, "tell St");
        assert_eq!(redirected.matches, vec!["Steve".to_owned()]);
    }

    #[test]
    fn the_wire_tree_matches_the_commands_packet_layout() {
        let mut dispatcher: CommandDispatcher<Probe> = CommandDispatcher::new();
        dispatcher.register(literal("seed").requires(2).executes(noop));
        dispatcher.register(literal("me").then(argument("action", ArgumentType::greedy()).executes(noop)));
        // Nivel 0: la raíz y `me <action>`.
        let body = dispatcher.wire_body(0);
        let mut expected = vec![3u8];
        expected.extend_from_slice(&[0x00, 1, 1]); // raíz con un hijo (1)
        expected.extend_from_slice(&[0x01, 1, 2, 2, b'm', b'e']); // literal "me" → 2
        expected.extend_from_slice(&[0x06, 0, 6]); // argumento ejecutable sin hijos
        expected.extend_from_slice(b"action");
        expected.extend_from_slice(&[5, 2]); // brigadier:string, greedy
        expected.push(0); // índice de la raíz
        assert_eq!(body, expected);
        // Nivel 2: aparece `seed`, marcado como restringido y ejecutable.
        let body = dispatcher.wire_body(2);
        assert_eq!(body[0], 4);
        assert!(body.windows(5).any(|window| window == [0x25, 0, 4, b's', b'e']));
    }
}
include!("dispatcher/new_to_command_names.rs");
