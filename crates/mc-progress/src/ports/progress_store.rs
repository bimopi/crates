use mc_shared::domain::Identifier;

use crate::domain::PlayerId;

pub trait ProgressStore {
    fn completed(&self, player: PlayerId) -> Vec<Identifier>;
    fn mark_completed(&mut self, player: PlayerId, advancement: Identifier);
}
