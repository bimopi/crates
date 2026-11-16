pub const GAME_VERSION_NAME: &str = "26.3";
pub const PROTOCOL_VERSION: i32 = 777;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameVersion {
    pub name: &'static str,
    pub protocol: i32,
}

impl GameVersion {
    pub const VANILLA_26_3: Self = Self {
        name: GAME_VERSION_NAME,
        protocol: PROTOCOL_VERSION,
    };

    pub const SUPPORTED: [Self; 1] = [Self::VANILLA_26_3];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::SUPPORTED
            .into_iter()
            .find(|version| version.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_version_profile_resolves_by_name() {
        assert_eq!(
            GameVersion::from_name("26.3"),
            Some(GameVersion::VANILLA_26_3)
        );
        assert_eq!(GameVersion::from_name("26.2"), None);
    }
}
