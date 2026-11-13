#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigurationStage {
    AwaitingKnownPacks,
    AwaitingFinish,
}
