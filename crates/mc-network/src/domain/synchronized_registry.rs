#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SynchronizedRegistry {
    pub key: String,
    pub entry_ids: Vec<String>,
}
