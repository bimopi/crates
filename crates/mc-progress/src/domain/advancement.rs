use mc_shared::domain::Identifier;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advancement {
    pub id: Identifier,
    pub parent: Option<Identifier>,
    pub criteria: Vec<String>,
}
