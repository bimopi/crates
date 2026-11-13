use std::collections::HashMap;

use crate::domain::Command;
use crate::ports::CommandSource;

pub type Handler<S> = fn(&mut S, &[&str]) -> Result<(), String>;

pub struct CommandDispatcher<S: CommandSource> {
    commands: HashMap<String, (Command, Handler<S>)>,
}

impl<S: CommandSource> CommandDispatcher<S> {
    pub fn new() -> Self {
        Self {
            commands: HashMap::new(),
        }
    }

    pub fn register(&mut self, command: Command, handler: Handler<S>) {
        self.commands.insert(command.name.clone(), (command, handler));
    }

    pub fn dispatch(&self, source: &mut S, line: &str) -> Result<(), String> {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else {
            return Err("comando vacío".to_owned());
        };
        let Some((command, handler)) = self.commands.get(name) else {
            return Err(format!("comando desconocido: {name}"));
        };
        if source.permission_level() < command.permission_level {
            return Err("permisos insuficientes".to_owned());
        }
        let args: Vec<&str> = parts.collect();
        handler(source, &args)
    }
}

impl<S: CommandSource> Default for CommandDispatcher<S> {
    fn default() -> Self {
        Self::new()
    }
}
