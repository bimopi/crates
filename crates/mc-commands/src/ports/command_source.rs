pub trait CommandSource {
    fn permission_level(&self) -> u8;
    fn send_feedback(&mut self, message: &str);
}
