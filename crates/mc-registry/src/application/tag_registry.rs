use std::collections::HashMap;

use mc_shared::domain::Identifier;

use crate::domain::Tag;

#[derive(Default)]
pub struct TagRegistry {
    tags: HashMap<Identifier, Tag>,
}

impl TagRegistry {
    pub fn insert(&mut self, tag: Tag) {
        self.tags.insert(tag.id.clone(), tag);
    }

    pub fn get(&self, id: &Identifier) -> Option<&Tag> {
        self.tags.get(id)
    }
}
