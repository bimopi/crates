/// Quien ejecuta un comando, visto por el dispatcher: su nivel de permiso decide qué
/// nodos puede usar y qué se le describe al cliente.
pub trait CommandSource {
    /// Nivel de permiso de vanilla: 0 todos, 1 moderador, 2 maestro de juego,
    /// 3 administrador, 4 dueño (consola y RCON).
    fn permission_level(&self) -> u8;

    /// Nombres que se sugieren en argumentos de jugador (los conectados).
    fn player_names(&self) -> Vec<String> {
        Vec::new()
    }
}
