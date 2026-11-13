use mc_shared::domain::Identifier;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub id: Identifier,
    pub values: Vec<Identifier>,
}
