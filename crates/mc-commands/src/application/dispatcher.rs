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

impl<S: CommandSource + ?Sized> CommandDispatcher<S> {
    pub fn new() -> Self {
        Self {
            nodes: vec![Node {
                kind: NodeKind::Root,
                children: Vec::new(),
                requirement: 0,
                executor: None,
                redirect: None,
                suggester: None,
            }],
        }
    }

    /// Registra un comando. Si ya existe un literal con ese nombre, junta los hijos
    /// (como `CommandNode.addChild`).
    pub fn register(&mut self, builder: NodeBuilder<S>) {
        let mut pending_redirects = Vec::new();
        self.insert(ROOT, builder, &mut pending_redirects);
        for (node, path) in pending_redirects {
            if let Some(target) = self.find(&path) {
                self.nodes[node].redirect = Some(target);
            }
        }
    }

    fn insert(
        &mut self,
        parent: usize,
        builder: NodeBuilder<S>,
        redirects: &mut Vec<(usize, Vec<String>)>,
    ) -> usize {
        let existing = self.nodes[parent]
            .children
            .iter()
            .copied()
            .find(|child| self.nodes[*child].kind == builder.kind);
        let id = match existing {
            Some(id) => {
                let node = &mut self.nodes[id];
                if builder.executor.is_some() {
                    node.executor = builder.executor;
                }
                if builder.suggester.is_some() {
                    node.suggester = builder.suggester;
                }
                node.requirement = node.requirement.min(builder.requirement);
                id
            }
            None => {
                let id = self.nodes.len();
                self.nodes.push(Node {
                    kind: builder.kind,
                    children: Vec::new(),
                    requirement: builder.requirement,
                    executor: builder.executor,
                    redirect: None,
                    suggester: builder.suggester,
                });
                // En orden de registro, como el `LinkedHashMap` de Brigadier; la
                // prioridad de los literales la da `relevant_children`.
                self.nodes[parent].children.push(id);
                id
            }
        };
        if let Some(path) = builder.redirect {
            redirects.push((id, path));
        }
        for child in builder.children {
            self.insert(id, child, redirects);
        }
        id
    }

    /// Nodo al final de un camino de nombres desde la raíz.
    pub fn find(&self, path: &[String]) -> Option<usize> {
        let mut node = ROOT;
        for part in path {
            node = self.nodes[node]
                .children
                .iter()
                .copied()
                .find(|child| self.nodes[*child].name() == part)?;
        }
        Some(node)
    }

    fn can_use(&self, node: usize, level: u8) -> bool {
        self.nodes[node].requirement <= level
    }

    /// Hijos que vale la pena probar (`CommandNode.getRelevantNodes`): si la palabra
    /// siguiente es un literal, solo ese; si no, los argumentos.
    fn relevant_children(&self, node: usize, reader: &StringReader) -> Vec<usize> {
        let children = &self.nodes[node].children;
        let word: String = reader.remaining().chars().take_while(|c| *c != ' ').collect();
        if let Some(literal) = children
            .iter()
            .copied()
            .find(|child| matches!(&self.nodes[*child].kind, NodeKind::Literal(name) if *name == word))
        {
            return vec![literal];
        }
        children
            .iter()
            .copied()
            .filter(|child| matches!(self.nodes[*child].kind, NodeKind::Argument { .. }))
            .collect()
    }

    fn parse_nodes(
        &self,
        node: usize,
        reader: &StringReader,
        context: &CommandContext,
        level: u8,
    ) -> ParseOutcome {
        let mut errors = Vec::new();
        let mut potentials: Vec<ParseOutcome> = Vec::new();
        for child in self.relevant_children(node, reader) {
            if !self.can_use(child, level) {
                continue;
            }
            let mut child_reader = reader.clone();
            let mut child_context = context.clone();
            let start = child_reader.cursor();
            match &self.nodes[child].kind {
                NodeKind::Root => continue,
                NodeKind::Literal(name) => {
                    // `relevant_children` ya comprobó que la palabra es este literal.
                    child_reader.set_cursor(start + name.len());
                }
                NodeKind::Argument { name, kind } => match kind.parse(&mut child_reader) {
                    Ok(value) => child_context.args.push(ParsedArgument {
                        name: name.clone(),
                        value,
                        range: (start, child_reader.cursor()),
                    }),
                    Err(error) => {
                        errors.push(error);
                        continue;
                    }
                },
            }
            if child_reader.can_read() && child_reader.peek() != ' ' {
                errors.push(child_reader.error(Text::key("command.expected.separator")));
                continue;
            }
            child_context.path.push((child, start, child_reader.cursor()));
            let redirect = self.nodes[child].redirect;
            let needed = if redirect.is_some() { 1 } else { 2 };
            if child_reader.can_read_n(needed) {
                child_reader.skip();
                let next = redirect.unwrap_or(child);
                let mut outcome = self.parse_nodes(next, &child_reader, &child_context, level);
                if outcome.executor_node.is_none() && outcome.cursor == child_reader.cursor() {
                    // Nada se leyó más allá: el ejecutor sigue siendo el de este nodo.
                    outcome.executor_node = Some(child);
                }
                potentials.push(outcome);
            } else {
                potentials.push(ParseOutcome {
                    context: child_context,
                    cursor: child_reader.cursor(),
                    errors: Vec::new(),
                    executor_node: Some(child),
                });
            }
        }
        if potentials.is_empty() {
            return ParseOutcome {
                context: context.clone(),
                cursor: reader.cursor(),
                errors,
                executor_node: None,
            };
        }
        let input_len = reader.string().len();
        potentials.sort_by_key(|outcome| (outcome.cursor < input_len, !outcome.errors.is_empty()));
        potentials.swap_remove(0)
    }

    fn parse(&self, input: &str, level: u8) -> ParseOutcome {
        let reader = StringReader::new(input);
        let context = CommandContext::new(input);
        self.parse_nodes(ROOT, &reader, &context, level)
    }

    /// Lee y ejecuta una línea (sin la barra inicial).
    pub fn execute(&self, source: &mut S, input: &str) -> CommandResult {
        let level = source.permission_level();
        let outcome = self.parse(input, level);
        if outcome.cursor < input.len() {
            if outcome.errors.len() == 1 {
                return Err(outcome.errors.into_iter().next().unwrap_or_else(|| {
                    CommandError::syntax(Text::key("command.unknown.command"), input, 0)
                }));
            }
            let key = if outcome.context.path.is_empty() {
                "command.unknown.command"
            } else {
                "command.unknown.argument"
            };
            return Err(CommandError::syntax(Text::key(key), input, outcome.cursor));
        }
        let executor = outcome
            .executor_node
            .and_then(|node| self.nodes[node].executor);
        match executor {
            Some(executor) => executor(source, &outcome.context),
            None => Err(CommandError::syntax(
                Text::key("command.unknown.command"),
                input,
                outcome.cursor,
            )),
        }
    }

    /// Sugerencias para lo que lleva escrito el jugador (`getCompletionSuggestions`).
    pub fn suggest(&self, source: &S, input: &str) -> Suggestions {
        let level = source.permission_level();
        let outcome = self.parse(input, level);
        let mut parent = ROOT;
        let mut start = 0usize;
        for (node, node_start, node_end) in &outcome.context.path {
            if *node_end < input.len() {
                parent = self.nodes[*node].redirect.unwrap_or(*node);
                start = node_end + 1;
            } else {
                start = *node_start;
                break;
            }
        }
        let start = start.min(input.len());
        let typed = &input[start..];
        let typed_lower = typed.to_lowercase();
        let mut matches = Vec::new();
        for child in &self.nodes[parent].children {
            if !self.can_use(*child, level) {
                continue;
            }
            let node = &self.nodes[*child];
            match &node.kind {
                NodeKind::Root => {}
                NodeKind::Literal(name) => {
                    if name.to_lowercase().starts_with(&typed_lower) {
                        matches.push(name.clone());
                    }
                }
                NodeKind::Argument { kind, .. } => {
                    let mut options = match node.suggester {
                        Some(suggester) => suggester(source, &outcome.context),
                        None => kind.builtin_suggestions(),
                    };
                    if node.suggester.is_none() && kind.suggests_players() {
                        options.extend(source.player_names());
                    }
                    for option in options {
                        if option.to_lowercase().starts_with(&typed_lower) && !matches.contains(&option) {
                            matches.push(option);
                        }
                    }
                }
            }
        }
        matches.sort_by_key(|text| text.to_lowercase());
        Suggestions {
            start,
            length: typed.len(),
            matches,
        }
    }

    /// Uso de cada comando que puede usar este nivel, para `/help` (`getSmartUsage`).
    pub fn smart_usage(&self, level: u8) -> Vec<String> {
        self.nodes[ROOT]
            .children
            .iter()
            .filter(|child| self.can_use(**child, level))
            .filter_map(|child| self.usage_of(*child, level, false, false))
            .collect()
    }

    /// Uso de un comando concreto (`/help gamemode`), con sus variantes.
    pub fn usage_for(&self, command: &str, level: u8) -> Option<Vec<String>> {
        let node = self.find(&[command.to_owned()])?;
        if !self.can_use(node, level) {
            return None;
        }
        let mut lines = Vec::new();
        self.all_usage(node, level, String::new(), &mut lines);
        Some(lines)
    }

    fn all_usage(&self, node: usize, level: u8, prefix: String, out: &mut Vec<String>) {
        let current = if prefix.is_empty() {
            self.nodes[node].usage_text()
        } else {
            format!("{prefix} {}", self.nodes[node].usage_text())
        };
        if self.nodes[node].executor.is_some() {
            out.push(current.clone());
        }
        if let Some(redirect) = self.nodes[node].redirect {
            out.push(format!("{current} -> {}", self.nodes[redirect].usage_text()));
            return;
        }
        for child in &self.nodes[node].children {
            if self.can_use(*child, level) {
                self.all_usage(*child, level, current.clone(), out);
            }
        }
    }

    fn usage_of(&self, node: usize, level: u8, optional: bool, deep: bool) -> Option<String> {
        if !self.can_use(node, level) {
            return None;
        }
        let this = &self.nodes[node];
        let text = this.usage_text();
        let own = if optional { format!("[{text}]") } else { text };
        let child_optional = this.executor.is_some();
        let (open, close) = if child_optional { ("[", "]") } else { ("(", ")") };
        if deep {
            return Some(own);
        }
        if let Some(redirect) = this.redirect {
            let target = if redirect == ROOT {
                "...".to_owned()
            } else {
                format!("-> {}", self.nodes[redirect].usage_text())
            };
            return Some(format!("{own} {target}"));
        }
        let children: Vec<usize> = this
            .children
            .iter()
            .copied()
            .filter(|child| self.can_use(*child, level))
            .collect();
        match children.len() {
            0 => Some(own),
            1 => match self.usage_of(children[0], level, child_optional, child_optional) {
                Some(usage) => Some(format!("{own} {usage}")),
                None => Some(own),
            },
            _ => {
                let mut unique: Vec<String> = Vec::new();
                for child in &children {
                    if let Some(usage) = self.usage_of(*child, level, false, true) {
                        if !unique.contains(&usage) {
                            unique.push(usage);
                        }
                    }
                }
                if unique.len() == 1 {
                    let usage = &unique[0];
                    return Some(if child_optional {
                        format!("{own} [{usage}]")
                    } else {
                        format!("{own} {usage}")
                    });
                }
                let names: Vec<String> = children
                    .iter()
                    .map(|child| self.nodes[*child].usage_text())
                    .collect();
                Some(format!("{own} {open}{}{close}", names.join("|")))
            }
        }
    }

    /// Cuerpo del paquete `Commands` (sin el id) con lo que puede usar `level`:
    /// la lista de nodos en anchura desde la raíz y el índice de la raíz
    /// (`Commands.sendCommands` + `ClientboundCommandsPacket`).
    pub fn wire_body(&self, level: u8) -> Vec<u8> {
        // Numeración en anchura, solo de los nodos usables.
        let mut ids: HashMap<usize, i32> = HashMap::new();
        let mut order: Vec<usize> = Vec::new();
        let mut queue = VecDeque::from([ROOT]);
        while let Some(node) = queue.pop_front() {
            if ids.contains_key(&node) {
                continue;
            }
            ids.insert(node, order.len() as i32);
            order.push(node);
            for child in &self.nodes[node].children {
                if self.can_use(*child, level) {
                    queue.push_back(*child);
                }
            }
            if let Some(redirect) = self.nodes[node].redirect {
                if self.can_use(redirect, level) {
                    queue.push_back(redirect);
                }
            }
        }
        let mut out = Vec::new();
        wire::write_varint(&mut out, order.len() as i32);
        for node_id in &order {
            let node = &self.nodes[*node_id];
            let redirect = node.redirect.and_then(|target| ids.get(&target).copied());
            let mut flags: u8 = match node.kind {
                NodeKind::Root => 0,
                NodeKind::Literal(_) => 1,
                NodeKind::Argument { .. } => 2,
            };
            if node.executor.is_some() {
                flags |= 0x04;
            }
            if redirect.is_some() {
                flags |= 0x08;
            }
            let custom_suggestions = node.suggester.is_some() && matches!(node.kind, NodeKind::Argument { .. });
            if custom_suggestions {
                flags |= 0x10;
            }
            if node.requirement > 0 {
                flags |= 0x20;
            }
            out.push(flags);
            let children: Vec<i32> = node
                .children
                .iter()
                .filter_map(|child| ids.get(child).copied())
                .collect();
            wire::write_varint(&mut out, children.len() as i32);
            for child in children {
                wire::write_varint(&mut out, child);
            }
            if let Some(redirect) = redirect {
                wire::write_varint(&mut out, redirect);
            }
            match &node.kind {
                NodeKind::Root => {}
                NodeKind::Literal(name) => wire::write_string(&mut out, name),
                NodeKind::Argument { name, kind } => {
                    wire::write_string(&mut out, name);
                    wire::write_varint(&mut out, kind.wire_id());
                    kind.write_properties(&mut out);
                    if custom_suggestions {
                        wire::write_string(&mut out, "minecraft:ask_server");
                    }
                }
            }
        }
        wire::write_varint(&mut out, 0);
        out
    }

    /// Nombres de los comandos registrados (primer nivel), para pruebas y la consola.
    pub fn command_names(&self) -> Vec<String> {
        self.nodes[ROOT]
            .children
            .iter()
            .map(|child| self.nodes[*child].name().to_owned())
            .collect()
    }
}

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
