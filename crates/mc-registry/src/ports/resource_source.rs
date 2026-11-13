use mc_shared::domain::Identifier;

pub trait ResourceSource {
    fn read(&self, id: &Identifier) -> Option<Vec<u8>>;
}
