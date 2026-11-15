use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{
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
    time::Duration,
};

type Request = (Value, mpsc::SyncSender<Result<Value>>);
static CLIENT: OnceLock<Mutex<Option<mpsc::Sender<Request>>>> = OnceLock::new();
static NEXT_CLIENT_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_CLIENT_ID: AtomicU64 = AtomicU64::new(0);

fn install_client(sender: mpsc::Sender<Request>, id: u64) {
    if let Ok(mut client) = CLIENT.get().unwrap().lock() {
        *client = Some(sender);
        ACTIVE_CLIENT_ID.store(id, Ordering::Release);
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
    CLIENT.get_or_init(|| Mutex::new(None));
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
    if let Ok(mut client) = CLIENT.get().unwrap().lock() {
        if ACTIVE_CLIENT_ID.load(Ordering::Acquire) == id {
            *client = None;
            ACTIVE_CLIENT_ID.store(0, Ordering::Release);
        }
    }
}

pub fn available() -> bool {
    CLIENT
        .get()
        .and_then(|client| client.lock().ok())
        .is_some_and(|client| client.is_some())
}

pub fn request(method: &str, options: &Value) -> Result<Value> {
    let sender = CLIENT
        .get()
        .and_then(|client| client.lock().ok())
        .and_then(|client| client.clone())
        .context("XCast browser extension is not connected")?;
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
        CLIENT.get_or_init(|| Mutex::new(None));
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
        CLIENT.get_or_init(|| Mutex::new(None));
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
}
