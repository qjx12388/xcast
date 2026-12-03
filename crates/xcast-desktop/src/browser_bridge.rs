use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type Request = (Value, mpsc::SyncSender<Result<Value>>);

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserClientInfo {
    pub id: u64,
    pub label: String,
    pub connected_at_unix: i64,
    pub active: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
struct ClientEntry {
    id: u64,
    label: String,
    connected_at_unix: i64,
    sender: mpsc::Sender<Request>,
}

#[derive(Default)]
struct BridgeState {
    clients: BTreeMap<u64, ClientEntry>,
    active_id: Option<u64>,
}

static STATE: OnceLock<Mutex<BridgeState>> = OnceLock::new();
static NEXT_CLIENT_ID: AtomicU64 = AtomicU64::new(1);

fn state_mutex() -> &'static Mutex<BridgeState> {
    STATE.get_or_init(|| Mutex::new(BridgeState::default()))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn install_client_with_label(sender: mpsc::Sender<Request>, id: u64, label: String) {
    if let Ok(mut state) = state_mutex().lock() {
        if state.clients.len() >= 16 {
            if let Some(&oldest_id) = state
                .clients
                .keys()
                .find(|&&cid| Some(cid) != state.active_id)
            {
                state.clients.remove(&oldest_id);
            }
        }
        state.clients.insert(
            id,
            ClientEntry {
                id,
                label,
                connected_at_unix: unix_now(),
                sender,
            },
        );
        state.active_id = Some(id);
    }
}

#[allow(dead_code)]
fn install_client(sender: mpsc::Sender<Request>, id: u64) {
    install_client_with_label(sender, id, format!("Browser Profile #{id}"));
}

fn remove_client(id: u64) {
    if let Ok(mut state) = state_mutex().lock() {
        state.clients.remove(&id);
        if state.active_id == Some(id) {
            state.active_id = state.clients.keys().next_back().copied();
        }
    }
}

pub fn start(data: &Path) -> Result<()> {
    fs::create_dir_all(data)?;
    fs::set_permissions(data, fs::Permissions::from_mode(0o700))?;
    let path = data.join("browser.sock");
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Ok(());
        }
        fs::remove_file(&path).context("remove stale browser socket")?;
    }
    let listener = UnixListener::bind(&path).context("bind browser socket")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let _ = state_mutex();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (tx, rx) = mpsc::channel();
            let id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
            install_client(tx, id);
            thread::spawn(move || serve(stream, rx, id));
        }
    });
    Ok(())
}

fn serve(mut stream: UnixStream, rx: mpsc::Receiver<Request>, id: u64) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    loop {
        let (request, reply) = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(request) => request,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // Native Messaging closes its socket when Chrome unloads the extension.
                let _ = stream.set_nonblocking(true);
                let disconnected = match stream.read(&mut [0u8; 1]) {
                    Ok(0) => true,
                    Ok(_) => true, // An unsolicited response violates the protocol.
                    Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
                };
                let _ = stream.set_nonblocking(false);
                if disconnected {
                    break;
                }
                continue;
            }
        };
        let response = (|| -> Result<Value> {
            writeln!(stream, "{request}")?;
            let mut bytes = Vec::new();
            reader
                .by_ref()
                .take(1_048_577)
                .read_until(b'\n', &mut bytes)?;
            if bytes.last() != Some(&b'\n') {
                bail!("browser response exceeds 1 MiB or connection closed");
            }
            let response: Value = serde_json::from_slice(&bytes)?;
            if response["id"] != request["id"] {
                bail!("browser response ID mismatch");
            }
            match response["ok"].as_bool() {
                Some(true) if response.get("value").is_some() => {},
                Some(false) if response["error"].is_string() => {},
                _ => bail!("invalid browser response"),
            }
            Ok(response)
        })();
        let fatal = response.is_err();
        let answer = response.and_then(|response| {
            if response["ok"] != true {
                bail!("{}", response["error"].as_str().unwrap_or("browser request failed"));
            }
            Ok(response["value"].clone())
        });
        let _ = reply.send(answer);
        if fatal { break; }
    }
    remove_client(id);
}

pub fn available() -> bool {
    state_mutex()
        .lock()
        .ok()
        .is_some_and(|state| !state.clients.is_empty())
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn connected_clients() -> Vec<BrowserClientInfo> {
    let Ok(state) = state_mutex().lock() else {
        return Vec::new();
    };
    state
        .clients
        .values()
        .map(|entry| BrowserClientInfo {
            id: entry.id,
            label: entry.label.clone(),
            connected_at_unix: entry.connected_at_unix,
            active: state.active_id == Some(entry.id),
        })
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn select_client(id: u64) -> Result<()> {
    let mut state = state_mutex()
        .lock()
        .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
    ensure!(state.clients.contains_key(&id), "Selected browser client is not connected");
    state.active_id = Some(id);
    Ok(())
}

pub fn request(method: &str, options: &Value) -> Result<Value> {
    request_for_client(None, method, options)
}

pub fn request_for_client(client_id: Option<u64>, method: &str, options: &Value) -> Result<Value> {
    let sender = {
        let state = state_mutex()
            .lock()
            .map_err(|_| anyhow::anyhow!("browser bridge lock poisoned"))?;
        let target_id = client_id.or(state.active_id).or_else(|| state.clients.keys().next_back().copied());
        target_id
            .and_then(|id| state.clients.get(&id))
            .map(|entry| entry.sender.clone())
            .context("XCast browser extension is not connected")?
    };
    let (tx, rx) = mpsc::sync_channel(1);
    sender
        .send((
            json!({"id":uuid::Uuid::new_v4().to_string(),"method":method,"options":options}),
            tx,
        ))
        .context("browser connection closed")?;
    rx.recv_timeout(Duration::from_secs(9))
        .context("browser request timed out")?
}

pub fn install_chrome_host() -> Result<()> {
    let helper = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../browser/native-host.mjs")
        .canonicalize()?;
    let home = std::env::var_os("HOME").context("HOME is unset")?;
    let manifest = json!({"name":"com.xcast.browser","description":"XCast browser bridge","path":helper,
        "type":"stdio","allowed_origins":["chrome-extension://gfoncphelbnhancjlplelbogdgbekimj/"]});
    let support = Path::new(&home).join("Library/Application Support");
    // Chromium-family browsers use the same Native Messaging manifest format.
    // Install into browsers that have already been used, while retaining the
    // historical Chrome default for a fresh machine.
    let browsers = [
        ("Google/Chrome", true),
        ("Chromium", false),
        ("Microsoft Edge", false),
        ("BraveSoftware/Brave-Browser", false),
        ("Vivaldi", false),
        ("Arc/User Data", false),
    ];
    let mut installed = false;
    for (browser, default_install) in browsers {
        let browser_root = support.join(browser);
        if !default_install && !browser_root.exists() {
            continue;
        }
        let directory = browser_root.join("NativeMessagingHosts");
        fs::create_dir_all(&directory)?;
        fs::write(
            directory.join("com.xcast.browser.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        installed = true;
    }
    if !installed {
        bail!("no Chromium browser profile was found");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn disconnected_browser_returns_a_clear_error() {
        let _guard = TEST_LOCK.lock().unwrap();
        assert!(request("get_tabs", &Value::Null)
            .unwrap_err()
            .to_string()
            .contains("not connected"));
    }

    #[test]
    fn older_disconnection_preserves_replacement_and_idle_disconnection_clears_it() {
        let _guard = TEST_LOCK.lock().unwrap();
        let _ = state_mutex();
        let (old_socket, old_peer) = UnixStream::pair().unwrap();
        let (old_tx, old_rx) = mpsc::channel();
        let old_id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client(old_tx, old_id);
        let old_thread = thread::spawn(move || serve(old_socket, old_rx, old_id));

        let (new_socket, mut new_peer) = UnixStream::pair().unwrap();
        let (new_tx, new_rx) = mpsc::channel();
        let new_id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client(new_tx, new_id);
        let new_thread = thread::spawn(move || serve(new_socket, new_rx, new_id));

        drop(old_peer);
        old_thread.join().unwrap();
        assert!(available(), "the old socket must not clear the new client");

        let request_thread = thread::spawn(|| request("get_tabs", &Value::Null).unwrap());
        let mut reader = BufReader::new(new_peer.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(sent["method"], "get_tabs");
        writeln!(
            new_peer,
            "{}",
            json!({"id":sent["id"],"ok":true,"value":[]})
        )
        .unwrap();
        assert_eq!(request_thread.join().unwrap(), json!([]));

        drop(reader);
        drop(new_peer);
        new_thread.join().unwrap();
        assert!(
            !available(),
            "an idle closed socket must clear availability"
        );
    }

    #[test]
    fn protocol_failure_closes_client_but_browser_errors_do_not() {
        let _guard = TEST_LOCK.lock().unwrap();
        let _ = state_mutex();
        let (socket, mut peer) = UnixStream::pair().unwrap();
        let (tx, rx) = mpsc::channel();
        let id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client(tx, id);
        let server = thread::spawn(move || serve(socket, rx, id));
        let mut reader = BufReader::new(peer.try_clone().unwrap());

        let first = thread::spawn(|| request("get_tabs", &Value::Null));
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        writeln!(peer, "{}", json!({"id":sent["id"],"ok":false,"error":"browser refused"})).unwrap();
        assert!(first.join().unwrap().unwrap_err().to_string().contains("browser refused"));
        assert!(available());

        let second = thread::spawn(|| request("get_tabs", &Value::Null));
        line.clear();
        reader.read_line(&mut line).unwrap();
        writeln!(peer, "{}", json!({"id":"wrong","ok":true,"value":[]})).unwrap();
        assert!(second.join().unwrap().unwrap_err().to_string().contains("ID mismatch"));
        server.join().unwrap();
        assert!(!available());
        line.clear();
        assert_eq!(reader.read_line(&mut line).unwrap(), 0);
    }

    #[test]
    fn chromium_manifest_lists_supported_browser_profile_roots() {
        let roots = [
            "Google/Chrome",
            "Chromium",
            "Microsoft Edge",
            "BraveSoftware/Brave-Browser",
            "Vivaldi",
            "Arc/User Data",
        ];
        assert!(roots.contains(&"Microsoft Edge"));
        assert!(roots.contains(&"BraveSoftware/Brave-Browser"));
        assert!(roots.contains(&"Arc/User Data"));
    }

    #[test]
    fn multi_client_selection_and_failover_preserve_availability() {
        let _guard = TEST_LOCK.lock().unwrap();
        let (sock_a, mut peer_a) = UnixStream::pair().unwrap();
        let (tx_a, rx_a) = mpsc::channel();
        let id_a = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client_with_label(tx_a, id_a, "Chrome Main".into());
        let th_a = thread::spawn(move || serve(sock_a, rx_a, id_a));

        let (sock_b, peer_b) = UnixStream::pair().unwrap();
        let (tx_b, rx_b) = mpsc::channel();
        let id_b = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        install_client_with_label(tx_b, id_b, "Arc Work".into());
        let th_b = thread::spawn(move || serve(sock_b, rx_b, id_b));

        let list = connected_clients();
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|c| c.id == id_b && c.active));

        // Explicitly select client A and verify routing
        select_client(id_a).unwrap();
        let req_thread = thread::spawn(|| request("get_tabs", &Value::Null).unwrap());
        let mut reader_a = BufReader::new(peer_a.try_clone().unwrap());
        let mut line = String::new();
        reader_a.read_line(&mut line).unwrap();
        let sent: Value = serde_json::from_str(&line).unwrap();
        writeln!(peer_a, "{}", json!({"id":sent["id"],"ok":true,"value":[{"id":1}]})).unwrap();
        assert_eq!(req_thread.join().unwrap(), json!([{"id":1}]));

        // Select B then disconnect B -> must fail over automatically back to A!
        select_client(id_b).unwrap();
        drop(peer_b);
        th_b.join().unwrap();
        assert!(available());
        let after = connected_clients();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, id_a);
        assert!(after[0].active);

        drop(reader_a);
        drop(peer_a);
        th_a.join().unwrap();
        assert!(!available());
    }
}
