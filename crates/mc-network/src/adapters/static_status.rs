use crate::domain::ServerStatus;
use crate::ports::StatusSource;

pub struct StaticStatus {
    status: ServerStatus,
}

impl StaticStatus {
    pub fn new(status: ServerStatus) -> Self {
        Self { status }
    }
}

impl StatusSource for StaticStatus {
    fn current_status(&self) -> ServerStatus {
        self.status.clone()
    }
}
