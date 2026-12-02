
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
