use crate::domain::BlockPos;
use crate::ports::BlockStore;

pub struct WorldService<S: BlockStore> {
    store: S,
}

impl<S: BlockStore> WorldService<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }

    pub fn block_at(&self, pos: BlockPos) -> Option<S::Block> {
        self.store.get_block(pos)
    }

    pub fn place_block(&mut self, pos: BlockPos, block: S::Block) {
        self.store.set_block(pos, block);
    }
}
