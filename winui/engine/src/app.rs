use anyhow::{Result, ensure};
use rusty_aiavatar_engine::{gallery, studio::Studio};
use serde_json::Value;

#[derive(Default)]
pub struct Engine {
    studio: Option<Studio>,
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        if self.studio.is_none() {
            ensure!(
                request["op"] == "studio",
                "The design engine restarted. Note your unsaved layer choices and reopen Avatar."
            );
            self.studio = Some(Studio::load(crate::data_dir()?.join(gallery::FILE)));
        }
        self.studio.as_mut().unwrap().handle(request)
    }
}
