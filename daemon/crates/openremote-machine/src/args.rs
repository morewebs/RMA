use serde_json::Value;

/// Reads arguments the way agents send them: known aliases, numbers and
/// booleans as strings, null as absent. Errors are text for the agent.
pub(crate) struct Args<'a> {
    value: &'a Value,
}

impl<'a> Args<'a> {
    pub fn new(value: &'a Value) -> Self {
        Self { value }
    }

    /// The first of `names` that is present, as text.
    pub fn text(&self, names: &[&str]) -> Option<String> {
        let _ = (self.value, names);
        todo!()
    }

    pub fn need_text(&self, names: &[&str]) -> Result<String, String> {
        let _ = names;
        todo!()
    }

    pub fn number(&self, names: &[&str]) -> Result<Option<u64>, String> {
        let _ = names;
        todo!()
    }

    pub fn flag(&self, names: &[&str]) -> Result<Option<bool>, String> {
        let _ = names;
        todo!()
    }
}
