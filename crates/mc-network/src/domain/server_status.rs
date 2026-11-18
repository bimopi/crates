#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    pub description: String,
    /// Icono `data:image/png;base64,...` de `server-icon.png`.
    pub favicon: Option<String>,
    pub players: Option<Players>,
    pub version: Option<Version>,
    pub enforces_secure_chat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Players {
    pub max: i32,
    pub online: i32,
    /// Muestra de jugadores conectados (nombre e id), como enseña la lista de servidores.
    pub sample: Vec<(String, super::Uuid)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    pub protocol: i32,
}
