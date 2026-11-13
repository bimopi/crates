use crate::domain::BlockPos;

pub trait BlockStore {
    type Block;

    fn get_block(&self, pos: BlockPos) -> Option<Self::Block>;
    fn set_block(&mut self, pos: BlockPos, block: Self::Block);
}
