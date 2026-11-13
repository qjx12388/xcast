#![allow(dead_code)]
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::mpsc};
#[path = "../../crates/xcast-desktop/src/container_runtime.rs"] mod container_runtime;
#[path = "../../crates/xcast-desktop/src/remote_extensions.rs"] mod remote_extensions;
#[path = "../../crates/xcast-desktop/src/remote_files.rs"] mod remote_files;
#[path = "../../crates/xcast-desktop/src/remote_oauth.rs"] mod remote_oauth;
#[path = "../../crates/xcast-desktop/src/oauth.rs"] mod oauth;
mod i18n { pub fn text(value: &str) -> String { value.into() } }
// This harness exercises manually configured runtimes; store safety is covered by desktop tests.
mod extension_safety {
    pub fn check_runtime_image(_: &str, image: &str) -> anyhow::Result<()> {
        anyhow::ensure!(!image.contains("/publishers/"), "store images require the full desktop safety validator");
        Ok(())
    }
    pub fn runtime_image(_: &str) -> anyhow::Result<Option<String>> { Ok(None) }
    pub fn check_runtime(_: &str) -> anyhow::Result<()> { Ok(()) }
}
mod clipboard { pub fn request(_: &serde_json::Value) -> anyhow::Result<serde_json::Value> { anyhow::bail!("unexpected clipboard access") } }
mod extension {
    use super::*;
    pub fn encode_path(p: &Path) -> Value { json!(p.to_string_lossy()) }
    pub fn decode_path(v: &Value) -> Result<PathBuf> { Ok(v.as_str().ok_or_else(|| anyhow::anyhow!("invalid path"))?.into()) }
    pub fn oauth_tokens(_: &str, _: &Value, _: &Path) -> Result<Value> { bail!("matrix harness does not grant OAuth") }
    pub fn oauth_token_request(_: &Value, _: bool) -> Result<Value> { bail!("matrix harness does not grant OAuth") }
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let id = &args[2];
    let token = "matrix-acceptance-token-0123456789";
    match args[1].as_str() {
        "install" => { container_runtime::install(id, &args[3], token, args.get(4).map(|p| p.parse()).transpose()?)?; }
        "upgrade" => { container_runtime::upgrade(id, &args[3], token)?; }
        "rollback" => { container_runtime::rollback(id, token)?; }
        "interactive" => {
            let client = remote_extensions::Client::new(&args[3], token)?;
            let extension = client.extensions()?.into_iter().next().unwrap();
            let (send, controls) = mpsc::channel();
            let (events, _receive) = mpsc::channel();
            for kind in ["toast_action", "link", "metadata_link", "pop", "load_more", "dropdown", "focus"] {
                send.send(json!({"type":kind, "value":"matrix", "field_id":"matrix", "toast_id":"matrix", "slot":"primary"}))?;
            }
            remote_extensions::run_interactive(client, extension, "matrix", json!({}), controls, events)?;
        }
        _ => bail!("unknown operation"),
    }
    println!("ok");
    Ok(())
}
