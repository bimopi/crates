pub fn is_valid_player_name(name: &str) -> bool {
    name.chars().count() <= 16 && name.chars().all(|c| (33..127).contains(&(c as u32)))
}
