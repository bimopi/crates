use crate::domain::{PlayerProfile, Uuid};

pub trait ProfileResolver {
    fn offline_profile(&self, name: &str) -> PlayerProfile;
    fn new_session_id(&self) -> Uuid;
}
