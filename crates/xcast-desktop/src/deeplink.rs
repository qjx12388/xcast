use anyhow::{bail, Context, Result};
use reqwest::Url;
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path};
use xcast_core::{Entry, EntryKind, Store};

pub enum Request {
    Extension {
        owner: String,
        extension: String,
        command: String,
        launch: Value,
    },
    Script {
        command: String,
        arguments: Vec<String>,
    },
}

fn segment(value: &str) -> Result<String> {
    let value = percent_encoding::percent_decode_str(value)
        .decode_utf8()?
        .into_owned();
    if value.is_empty() || value == "." || value == ".." || value.contains(['/', '\\', '\0']) {
        bail!("invalid deeplink identity");
    }
    Ok(value)
}

pub fn is_command_url(value: &str) -> bool {
    Url::parse(value).is_ok_and(|url| {
        url.scheme() == "xcast" && matches!(url.host_str(), Some("extensions" | "script-commands"))
    })
}

pub fn parse(value: &str) -> Result<Request> {
    if value.len() > 65_536 {
        bail!("deeplink exceeds 64 KiB");
    }
    let url = Url::parse(value).context("invalid deeplink URL")?;
    if url.scheme() != "xcast"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        bail!("invalid deeplink URL");
    }
    let parts = url
        .path_segments()
        .context("deeplink path required")?
        .map(segment)
        .collect::<Result<Vec<_>>>()?;
    match (url.host_str(), parts.as_slice()) {
        (Some("script-commands"), [command]) => {
            let mut arguments = Vec::new();
            for (key, value) in url.query_pairs() {
                if key != "arguments" || value.len() > 16_384 || value.contains('\0') {
                    bail!("invalid script deeplink arguments");
                }
                arguments.push(value.into_owned());
            }
            if arguments.len() > 3 {
                bail!("too many script arguments");
            }
            Ok(Request::Script {
                command: command.clone(),
                arguments,
            })
        }
        (Some("extensions"), [owner, extension, command]) => {
            if !command
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                bail!("invalid command name");
            }
            let mut options = HashMap::new();
            for (key, value) in url.query_pairs() {
                if !matches!(
                    key.as_ref(),
                    "launchType" | "arguments" | "context" | "fallbackText"
                ) || value.contains('\0')
                    || options
                        .insert(key.into_owned(), value.into_owned())
                        .is_some()
                {
                    bail!("invalid or duplicate deeplink option");
                }
            }
            let launch_type = options
                .get("launchType")
                .map(String::as_str)
                .unwrap_or("userInitiated");
            if !matches!(launch_type, "userInitiated" | "background") {
                bail!("invalid launch type");
            }
            let object = |key| -> Result<Value> {
                let value = match options.get(key) {
                    Some(value) => serde_json::from_str(value)?,
                    None => json!({}),
                };
                if !value.is_object() {
                    bail!("deeplink launch properties must be objects");
                }
                Ok(value)
            };
            let arguments = object("arguments")?;
            if arguments
                .as_object()
                .unwrap()
                .values()
                .any(|v| !v.is_string())
            {
                bail!("extension arguments must be strings");
            }
            let launch = json!({"type":launch_type, "arguments":arguments, "context":object("context")?,
                "fallbackText":options.get("fallbackText")});
            Ok(Request::Extension {
                owner: owner.clone(),
                extension: extension.clone(),
                command: command.clone(),
                launch,
            })
        }
        _ => bail!("unknown deeplink command path"),
    }
}

pub fn resolve(store: &Store, request: &Request) -> Result<Entry> {
    let mut matches = Vec::new();
    for entry in store.list()? {
        let matched = match request {
            Request::Script { command, .. } => {
                entry.kind == EntryKind::ScriptCommand
                    && Path::new(&entry.target)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        == Some(command)
            }
            Request::Extension {
                owner,
                extension,
                command,
                ..
            } if entry.kind == EntryKind::Extension => {
                let target: crate::extension::ExtensionTarget =
                    serde_json::from_str(&entry.target)?;
                if target.command != *command {
                    continue;
                }
                // Only installed entries are considered. A URL never supplies a filesystem path.
                let Ok(bytes) = std::fs::read(target.directory.join("package.json")) else {
                    continue;
                };
                let manifest: Value = serde_json::from_slice(&bytes)?;
                let author = manifest["author"]
                    .as_str()
                    .or_else(|| manifest["author"]["name"].as_str());
                let actual_owner = manifest["owner"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .or(author)
                    .filter(|v| !v.is_empty())
                    .unwrap_or("local");
                manifest["name"] == *extension
                    && actual_owner == owner
                    && manifest["commands"].as_array().is_some_and(|commands| {
                        commands.iter().any(|c| {
                            c["name"] == *command
                                && matches!(
                                    c["mode"].as_str(),
                                    Some("view" | "no-view" | "menu-bar")
                                )
                        })
                    })
                    && target
                        .directory
                        .join("dist")
                        .join(format!("{command}.js"))
                        .is_file()
            }
            _ => false,
        };
        if matched {
            matches.push(entry);
        }
    }
    if matches.len() != 1 {
        bail!("deeplink requires exactly one registered command match");
    }
    Ok(matches.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_launch_properties_and_literal_script_arguments() -> Result<()> {
        let Request::Extension { owner, launch, .. } = parse(
            "xcast://extensions/A%20B/notes/show?arguments=%7B%22q%22%3A%22a%2Bb%22%7D&context=%7B%22n%22%3A2%7D&fallbackText=hi%20there&launchType=background",
        )?
        else {
            panic!()
        };
        assert_eq!(owner, "A B");
        assert_eq!(launch["type"], "background");
        assert_eq!(launch["arguments"]["q"], "a+b");
        assert_eq!(launch["context"]["n"], 2);
        assert_eq!(launch["fallbackText"], "hi there");
        let Request::Script { arguments, .. } =
            parse("xcast://script-commands/hello?arguments=%24%28touch%20no%29&arguments=a%26b")?
        else {
            panic!()
        };
        assert_eq!(arguments, vec!["$(touch no)", "a&b"]);
        Ok(())
    }
    #[test]
    fn rejects_ambiguous_or_malformed_external_input() {
        for url in [
            "raycast://extensions/a/b/c",
            "xcast://a@extensions/a/b/c",
            "xcast://extensions/a/b/c#token",
            "xcast://extensions/a/b/c?launchType=x",
            "xcast://extensions/a/b/c?context=[]",
            "xcast://extensions/a/b/c?arguments=%7B%22x%22%3A1%7D",
            "xcast://extensions/a/b/c?context=%7B%7D&context=%7B%7D",
            "xcast://extensions/a/b/%2Fetc",
            "xcast://extensions/a/b/c?path=/tmp/code",
            "xcast://script-commands/run?context=x",
            "xcast://script-commands/run?arguments=%00",
        ] {
            assert!(parse(url).is_err(), "{url}");
        }
    }
    #[test]
    fn resolves_only_registered_unique_manifest_identity() -> Result<()> {
        let root = std::env::temp_dir().join(format!("xcast-deeplink-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root)?;
        let store = Store::open(&root.join("db.sqlite"))?;
        let request = parse("xcast://extensions/test/notes/show")?;
        assert!(resolve(&store, &request).is_err());
        for index in 0..2 {
            let directory = root.join(format!("extension{index}"));
            std::fs::create_dir_all(directory.join("dist"))?;
            std::fs::write(directory.join("dist/show.js"), "export default()=>{}")?;
            std::fs::write(
                directory.join("package.json"),
                r#"{"name":"notes","author":"test","commands":[{"name":"show","mode":"view"}]}"#,
            )?;
            crate::extension::register(&store, &directory)?;
            if index == 0 {
                assert_eq!(resolve(&store, &request)?.title, "show");
            } else {
                assert!(resolve(&store, &request).is_err());
            }
        }
        assert!(resolve(&store, &parse("xcast://extensions/other/notes/show")?).is_err());
        drop(store);
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}
