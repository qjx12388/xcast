use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

const CAPS_LOCK_USAGE: u64 = 0x700000039;
const RIGHT_CTRL_USAGE: u64 = 0x7000000E4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HyperKeyConfig {
    pub enabled: bool,
    pub include_control: bool,
    pub include_option: bool,
    pub include_shift: bool,
    pub include_command: bool,
}

impl Default for HyperKeyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            include_control: true,
            include_option: true,
            include_shift: true,
            include_command: true,
        }
    }
}

impl HyperKeyConfig {
    pub fn default_path() -> PathBuf {
        xcast_core::default_db_path().with_file_name("hyper-key.json")
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read(path)?;
        Ok(serde_json::from_slice(&raw)?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        xcast_core::focus::write_json_atomic(path, self)
    }
}

pub fn hidutil_user_key_mapping_arg(enabled: bool) -> String {
    if enabled {
        json!({
            "UserKeyMapping": [{
                "HIDKeyboardModifierMappingSrc": CAPS_LOCK_USAGE,
                "HIDKeyboardModifierMappingDst": RIGHT_CTRL_USAGE
            }]
        })
        .to_string()
    } else {
        json!({ "UserKeyMapping": [] }).to_string()
    }
}

pub fn apply_hyper_key(enabled: bool) -> Result<String> {
    let arg = hidutil_user_key_mapping_arg(enabled);
    let out = Command::new("/usr/bin/hidutil")
        .args(["property", "--set", &arg])
        .output()?;
    if !out.status.success() {
        bail!(
            "hidutil failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(if enabled {
        "Hyper Key Caps Lock remap enabled (Caps Lock → Right Control)".into()
    } else {
        "Hyper Key mapping restored to macOS defaults".into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidutil_payload_maps_and_restores_cleanly() {
        let on: serde_json::Value = serde_json::from_str(&hidutil_user_key_mapping_arg(true)).unwrap();
        assert_eq!(on["UserKeyMapping"][0]["HIDKeyboardModifierMappingSrc"], CAPS_LOCK_USAGE);
        assert_eq!(on["UserKeyMapping"][0]["HIDKeyboardModifierMappingDst"], RIGHT_CTRL_USAGE);

        let off: serde_json::Value = serde_json::from_str(&hidutil_user_key_mapping_arg(false)).unwrap();
        assert_eq!(off["UserKeyMapping"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn config_round_trips() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("hyper-key.json");
        let cfg = HyperKeyConfig {
            enabled: true,
            ..Default::default()
        };
        cfg.save_to(&path)?;
        assert_eq!(HyperKeyConfig::load_from(&path)?, cfg);
        Ok(())
    }
}
