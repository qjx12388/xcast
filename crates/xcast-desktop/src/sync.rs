use anyhow::{bail, Context, Result};
use reqwest::{blocking::Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use uuid::Uuid;
use xcast_core::{Entry, EntryKind, Store};

#[derive(Deserialize)]
struct Changes {
    items: Vec<RemoteItem>,
    next_cursor: i64,
}

#[derive(Deserialize)]
struct RemoteItem {
    item_id: String,
    payload: Option<Entry>,
    deleted: bool,
    revision: i64,
}

#[derive(Serialize)]
struct PutItem<'a> {
    payload: Option<&'a Entry>,
    deleted: bool,
    expected_revision: Option<i64>,
}

fn endpoint(base: &Url, collection: &str, item: Option<&str>) -> Result<Url> {
    let mut url = base.clone();
    url.set_query(None);
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| anyhow::anyhow!("invalid sync URL"))?;
        path.pop_if_empty().extend(["v1", "sync", collection]);
        if let Some(item) = item {
            path.push(item);
        }
    }
    Ok(url)
}

pub fn run(store: &Store) -> Result<()> {
    let base = Url::parse(&std::env::var("XCAST_SYNC_URL").context("XCAST_SYNC_URL is required")?)?;
    let host = base.host_str().unwrap_or_default();
    if base.scheme() != "https"
        && !(base.scheme() == "http" && matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]"))
    {
        bail!("sync URL must use HTTPS, or HTTP on localhost");
    }
    let token = std::env::var("XCAST_SYNC_TOKEN").context("XCAST_SYNC_TOKEN is required")?;
    if !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
    {
        bail!("sync URL must not contain credentials, query or fragment");
    }
    let fingerprint = format!(
        "{:x}",
        Sha256::digest(format!("{base}\n{token}").as_bytes())
    );
    store.check_sync_binding(&fingerprint)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    for (collection, kind) in [
        ("quicklinks", EntryKind::Quicklink),
        ("snippets", EntryKind::Snippet),
        ("notes", EntryKind::Note),
    ] {
        let mut cursor = store.cursor(collection)?;
        loop {
            let response = client
                .get(endpoint(&base, collection, None)?)
                .query(&[("after", cursor)])
                .bearer_auth(&token)
                .send()?
                .error_for_status()?;
            store.bind_sync(&fingerprint)?;
            let changes: Changes = response.json()?;
            let count = changes.items.len();
            for item in changes.items {
                if item.revision <= cursor {
                    bail!("server returned a non-increasing revision");
                }
                let pending_delete =
                    store.is_pending(&item.item_id)? && store.get(&item.item_id)?.is_none();
                if store.is_pending(&item.item_id)?
                    && store.revision(&item.item_id)? != Some(item.revision)
                {
                    if let Some(local) = store.get(&item.item_id)? {
                        let mut copy = local;
                        copy.id = format!("conflict:{}", Uuid::new_v4());
                        copy.title.push_str(" (conflict copy)");
                        store.upsert(&copy)?;
                    } else if !item.deleted {
                        // Preserve a remote update before replaying a local deletion.
                        let mut copy = item.payload.clone().context("remote payload missing")?;
                        copy.id = format!("conflict:{}", Uuid::new_v4());
                        copy.title.push_str(" (conflict copy)");
                        store.upsert(&copy)?;
                    }
                } else if store.is_pending(&item.item_id)? {
                    cursor = item.revision;
                    store.set_cursor(collection, cursor)?;
                    continue;
                }
                if item.deleted {
                    store.apply_remote(&item.item_id, kind, None, item.revision)?;
                } else {
                    let entry = item.payload.as_ref().context("remote payload missing")?;
                    store.apply_remote(&item.item_id, kind, Some(entry), item.revision)?;
                }
                if pending_delete && !item.deleted {
                    store.delete(&item.item_id)?;
                }
                cursor = item.revision;
                store.set_cursor(collection, cursor)?;
            }
            if count < 500 {
                break;
            }
            if changes.next_cursor != cursor {
                bail!("server cursor mismatch");
            }
        }
        for change in store.pending(kind)? {
            let response = client
                .put(endpoint(&base, collection, Some(&change.id))?)
                .bearer_auth(&token)
                .json(&PutItem {
                    payload: change.entry.as_ref(),
                    deleted: change.entry.is_none(),
                    expected_revision: change.expected_revision,
                })
                .send()?
                .error_for_status()
                .with_context(|| format!("upload {} failed; local data is retained", change.id))?;
            let uploaded: RemoteItem = response.json()?;
            store.mark_uploaded(&change.id, uploaded.revision, change.local_version)?;
        }
        println!("{collection}: synchronized");
    }
    Ok(())
}
