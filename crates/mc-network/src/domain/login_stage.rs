#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginStage {
    Hello,
    AwaitingAcknowledgement,
}
