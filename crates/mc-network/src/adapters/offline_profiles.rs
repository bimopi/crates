use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use crate::domain::{PlayerProfile, Uuid};
use crate::ports::ProfileResolver;

pub struct OfflineProfiles;

impl ProfileResolver for OfflineProfiles {
    fn offline_profile(&self, name: &str) -> PlayerProfile {
        let digest = md5::compute(format!("OfflinePlayer:{name}"));
        PlayerProfile {
            id: Uuid::name_based(digest.0),
            name: name.to_owned(),
        }
    }

    fn new_session_id(&self) -> Uuid {
        let high = u128::from(random_u64());
        let low = u128::from(random_u64());
        Uuid::from_u128((high << 64) | low)
    }
}

fn random_u64() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_vanilla() {
        let profile = OfflineProfiles.offline_profile("Notch");
        assert_eq!(
            Uuid::from_be_bytes(
                u128::from_str_radix("b50ad385829d3141a2167e7d7539ba7f", 16)
                    .unwrap()
                    .to_be_bytes()
            ),
            profile.id
        );
    }
}
