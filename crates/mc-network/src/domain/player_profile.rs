use super::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerProfile {
    pub id: Uuid,
    pub name: String,
}
