#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub permission_level: u8,
}
