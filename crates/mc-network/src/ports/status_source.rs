use crate::domain::ServerStatus;

pub trait StatusSource {
    fn current_status(&self) -> ServerStatus;
}
