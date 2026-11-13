use std::collections::HashMap;

use crate::domain::BlockPos;
use crate::ports::BlockStore;

pub struct MemoryBlockStore<B> {
    blocks: HashMap<BlockPos, B>,
}

impl<B> Default for MemoryBlockStore<B> {
    fn default() -> Self {
        Self {
            blocks: HashMap::new(),
        }
    }
}

impl<B: Clone> BlockStore for MemoryBlockStore<B> {
    type Block = B;

    fn get_block(&self, pos: BlockPos) -> Option<B> {
        self.blocks.get(&pos).cloned()
    }

    fn set_block(&mut self, pos: BlockPos, block: B) {
        self.blocks.insert(pos, block);
    }
}
