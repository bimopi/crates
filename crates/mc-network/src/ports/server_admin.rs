//! Puertos del servidor multijugador: dónde se guardan las listas de acceso y los
//! ganchos de comandos que implementan otros sistemas (efectos, experiencia,
//! encantamientos, invocar criaturas).

use mc_commands::domain::access::AccessLists;
use mc_commands::domain::error::CommandError;
use mc_commands::domain::text::Text;

/// Persistencia de `ops.json`, `whitelist.json`, `banned-players.json` y `banned-ips.json`.
pub trait AccessStore: Send + Sync {
    fn load(&self) -> AccessLists;
    fn save(&self, lists: &AccessLists);
}

/// Un objetivo de un comando de gancho: el jugador por su id de entidad y nombre.
#[derive(Debug, Clone, PartialEq)]
pub struct HookTarget {
    pub entity_id: i32,
    pub name: String,
}

/// Lo que piden los comandos que dependen de sistemas que no son de esta fase. Cada
/// método devuelve el texto de éxito (lo que vanilla manda con `sendSuccess`) o el
/// error. Por defecto todos fallan con "todavía no disponible".
pub trait CommandHooks: Send + Sync {
    /// `/effect give <targets> <effect> [seconds] [amplifier] [hideParticles]`.
    fn effect_give(
        &self,
        _targets: &[HookTarget],
        _effect: &str,
        _seconds: Option<i32>,
        _amplifier: i32,
        _hide_particles: bool,
    ) -> Result<Text, CommandError> {
        Err(unavailable("effect"))
    }

    /// `/effect clear <targets> [effect]`.
    fn effect_clear(
        &self,
        _targets: &[HookTarget],
        _effect: Option<&str>,
    ) -> Result<Text, CommandError> {
        Err(unavailable("effect"))
    }

    /// `/xp add|set <targets> <amount> [points|levels]`.
    fn experience(
        &self,
        _targets: &[HookTarget],
        _amount: i32,
        _levels: bool,
        _set: bool,
    ) -> Result<Text, CommandError> {
        Err(unavailable("xp"))
    }

    /// `/xp query <target> points|levels`.
    fn experience_query(
        &self,
        _target: &HookTarget,
        _levels: bool,
    ) -> Result<(Text, i32), CommandError> {
        Err(unavailable("xp"))
    }

    /// `/enchant <targets> <enchantment> [level]`.
    fn enchant(
        &self,
        _targets: &[HookTarget],
        _enchantment: &str,
        _level: i32,
    ) -> Result<Text, CommandError> {
        Err(unavailable("enchant"))
    }

    /// `/summon <entity> [pos]`; la posición ya está resuelta.
    fn summon(&self, _entity: &str, _position: (f64, f64, f64)) -> Result<Text, CommandError> {
        Err(unavailable("summon"))
    }
}

/// Ganchos vacíos: todo comando de gancho falla con un mensaje claro.
pub struct NoHooks;

impl CommandHooks for NoHooks {}

fn unavailable(command: &str) -> CommandError {
    CommandError::failure(Text::literal(format!(
        "/{command} todavía no está disponible en este servidor"
    )))
}
