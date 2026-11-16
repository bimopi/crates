use super::game_version::GAME_VERSION_NAME;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPack {
    pub namespace: String,
    pub id: String,
    pub version: String,
}

impl KnownPack {
    pub fn vanilla_core() -> Self {
        Self::vanilla_core_for(GAME_VERSION_NAME)
    }

    pub fn vanilla_core_for(version: &str) -> Self {
        Self {
            namespace: "minecraft".to_owned(),
            id: "core".to_owned(),
            version: version.to_owned(),
        }
    }
}
