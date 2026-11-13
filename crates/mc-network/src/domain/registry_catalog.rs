use super::{NetworkTagRegistry, SynchronizedRegistry};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryCatalog {
    pub registries: Vec<SynchronizedRegistry>,
    pub tags: Vec<NetworkTagRegistry>,
}
