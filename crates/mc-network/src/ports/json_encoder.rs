use crate::domain::ServerStatus;

pub trait JsonEncoder {
    fn status(&self, status: &ServerStatus) -> String;
    fn text_component(&self, text: &str) -> String;
}
