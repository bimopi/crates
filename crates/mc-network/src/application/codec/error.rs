use crate::domain::ProtocolState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    UnexpectedEnd,
    VarIntTooBig,
    InvalidStringLength(i32),
    StringTooLong { length: usize, max: usize },
    InvalidUtf8,
    EmptyFrame,
    FrameTooLarge(usize),
    UnknownPacket { state: ProtocolState, id: i32 },
    UnknownIntent(i32),
    TooManyKnownPacks(usize),
    TooManyComponents,
    PaletteTooLarge(usize),
}
