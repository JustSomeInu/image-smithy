//! `config.json` persistence. The frontend owns the shape of the settings, so
//! the backend stores any JSON object, writes it atomically and never fails a
//! read: a missing or corrupt file means "use the defaults".

use std::fs;
use std::sync::Mutex;

use serde_json::Value;

use crate::error::{ApiError, ApiResult};
use crate::paths;

/// Serializes writes to config.json.
static CONFIG_LOCK: Mutex<()> = Mutex::new(());

pub fn load_config() -> Value {
    fs::read_to_string(paths::config_path())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()))
}

/// Atomic write so a crash never leaves a half-written config.json.
pub fn save_config(cfg: &Value) -> ApiResult<()> {
    if !cfg.is_object() {
        return Err(ApiError::new("config must be a JSON object"));
    }
    let _guard = CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = paths::config_path();
    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| ".".into());
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!(".config.{}.json", uuid::Uuid::new_v4().simple()));
        let mut text = serde_json::to_string_pretty(cfg).map_err(std::io::Error::other)?;
        text.push('\n');
        fs::write(&tmp, text)?;
        fs::rename(&tmp, &path).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    };
    write().map_err(|e| ApiError::new(format!("could not save settings: {e}")))
}
