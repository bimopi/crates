use mc_shared::domain::Identifier;

use crate::domain::{Advancement, PlayerId};
use crate::ports::ProgressStore;

pub struct ProgressService<S: ProgressStore> {
    store: S,
}

impl<S: ProgressStore> ProgressService<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }

    pub fn complete(&mut self, player: PlayerId, advancement: &Advancement) {
        self.store.mark_completed(player, advancement.id.clone());
    }

    pub fn completed(&self, player: PlayerId) -> Vec<Identifier> {
        self.store.completed(player)
    }
}
