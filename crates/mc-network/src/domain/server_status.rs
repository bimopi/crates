#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    pub description: String,
    pub players: Option<Players>,
    pub version: Option<Version>,
    pub enforces_secure_chat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Players {
    pub max: i32,
    pub online: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    pub protocol: i32,
}
