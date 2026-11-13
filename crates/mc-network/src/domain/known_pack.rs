use super::game_version::GAME_VERSION_NAME;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPack {
    pub namespace: String,
    pub id: String,
    pub version: String,
}

impl KnownPack {
    pub fn vanilla_core() -> Self {
        Self {
            namespace: "minecraft".to_owned(),
            id: "core".to_owned(),
            version: GAME_VERSION_NAME.to_owned(),
        }
    }
}
