#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkTag {
    pub name: String,
    pub ids: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkTagRegistry {
    pub key: String,
    pub tags: Vec<NetworkTag>,
}
