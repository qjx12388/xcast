use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{blocking::Client, header::HeaderMap, redirect::Policy, Method, Url};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Read,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

const MAX_BODY: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct Requests(HashMap<String, Arc<State>>);
#[derive(Default)]
struct State {
    cancelled: AtomicBool,
    finished: AtomicBool,
}

pub struct Request {
    payload: Value,
    state: Arc<State>,
}

impl Requests {
    pub fn start(&mut self, payload: &Value) -> Result<Request> {
        self.0
            .retain(|_, state| !state.finished.load(Ordering::Acquire));
        let id = payload["requestId"]
            .as_str()
            .context("HTTP request id required")?;
        if id.is_empty() || id.len() > 128 || self.0.contains_key(id) {
            bail!("invalid HTTP request id");
        }
        if self.0.len() >= 4 {
            bail!("at most four HTTP requests may run per extension session");
        }
        let state = Arc::new(State::default());
        self.0.insert(id.to_owned(), state.clone());
        Ok(Request {
            payload: payload.clone(),
            state,
        })
    }

    pub fn cancel(&mut self, payload: &Value) -> Result<Value> {
        let id = payload["requestId"]
            .as_str()
            .context("HTTP request id required")?;
        if let Some(state) = self.0.get(id) {
            state.cancelled.store(true, Ordering::Release);
        }
        Ok(Value::Null)
    }
}

impl Drop for Requests {
    fn drop(&mut self) {
        for state in self.0.values() {
            state.cancelled.store(true, Ordering::Release);
        }
    }
}

impl Request {
    pub fn run(self) -> Result<Value> {
        let result = self.execute_inner(None);
        self.state.finished.store(true, Ordering::Release);
        result
    }

    /// Execute while forwarding response headers and body chunks to the bridge.
    /// The final value is retained for callers that need a normal host result.
    pub fn run_stream<F>(self, mut callback: F) -> Result<Value>
    where
        F: FnMut(Value) -> Result<()>,
    {
        let result = self.execute_inner(Some(&mut callback));
        self.state.finished.store(true, Ordering::Release);
        result
    }

    fn check_cancelled(&self) -> Result<()> {
        if self.state.cancelled.load(Ordering::Acquire) {
            bail!("HTTP request aborted");
        }
        Ok(())
    }

    fn execute_inner(
        &self,
        mut stream: Option<&mut dyn FnMut(Value) -> Result<()>>,
    ) -> Result<Value> {
        self.check_cancelled()?;
        let payload = &self.payload;
        let raw_url = payload["url"].as_str().context("HTTP URL required")?;
        if raw_url.len() > 16 * 1024 {
            bail!("HTTP URL exceeds 16 KiB");
        }
        let url = Url::parse(raw_url)?;
        if !valid_url(&url) {
            bail!("HTTP(S) URL without credentials required");
        }
        let method = Method::from_bytes(
            payload["method"]
                .as_str()
                .context("HTTP method required")?
                .as_bytes(),
        )?;
        if matches!(method, Method::CONNECT | Method::TRACE) || method.as_str() == "TRACK" {
            bail!("HTTP method is unavailable");
        }
        let values = payload["headers"]
            .as_array()
            .context("HTTP headers required")?;
        if values.len() > 128 || payload["headers"].to_string().len() > 64 * 1024 {
            bail!("HTTP headers exceed limit");
        }
        let mut headers = HeaderMap::new();
        for pair in values {
            let pair = pair
                .as_array()
                .filter(|pair| pair.len() == 2)
                .context("invalid HTTP header")?;
            let name = reqwest::header::HeaderName::from_bytes(
                pair[0]
                    .as_str()
                    .context("invalid HTTP header name")?
                    .as_bytes(),
            )?;
            if matches!(
                name.as_str(),
                "host"
                    | "content-length"
                    | "transfer-encoding"
                    | "connection"
                    | "upgrade"
                    | "proxy-authorization"
                    | "proxy-connection"
            ) {
                bail!("HTTP transport header cannot be overridden");
            }
            headers.append(
                name,
                pair[1]
                    .as_str()
                    .context("invalid HTTP header value")?
                    .parse()?,
            );
        }
        let body = if let Some(body) = payload.get("body") {
            let body = body.as_str().context("invalid HTTP body")?;
            if body.len() > 350_000 {
                bail!("HTTP request body exceeds 256 KiB");
            }
            let bytes = STANDARD.decode(body)?;
            if bytes.len() > 256 * 1024 {
                bail!("HTTP request body exceeds 256 KiB");
            }
            if matches!(method, Method::GET | Method::HEAD) {
                bail!("GET/HEAD requests cannot have a body");
            }
            Some(bytes)
        } else {
            None
        };
        let redirect = match payload["redirect"].as_str() {
            Some("manual") => Policy::none(),
            Some("error") => Policy::custom(|attempt| attempt.error("HTTP redirect is disabled")),
            Some("follow") => Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 || !valid_url(attempt.url()) {
                    attempt.error("HTTP redirect exceeds limit or has an invalid URL")
                } else {
                    attempt.follow()
                }
            }),
            _ => bail!("invalid HTTP redirect mode"),
        };
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(5))
            .redirect(redirect)
            .build()?;
        let mut request = client.request(method, url).headers(headers);
        if let Some(body) = body {
            request = request.body(body);
        }
        let mut response = request.send().context("HTTP request failed")?;
        self.check_cancelled()?;
        if response
            .content_length()
            .is_some_and(|size| size > MAX_BODY as u64)
        {
            bail!("HTTP response exceeds 2 MiB");
        }
        let status = response.status();
        let url = response.url().to_string();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| Ok(json!([name.as_str(), value.to_str()?])))
            .collect::<Result<Vec<Value>>>()?;
        if serde_json::to_vec(&headers)?.len() > 64 * 1024 {
            bail!("HTTP response headers exceed 64 KiB");
        }
        if let Some(callback) = stream.as_mut() {
            callback(json!({"kind":"headers", "status":status.as_u16(),
                "statusText":status.canonical_reason().unwrap_or(""), "url":url,
                "headers":headers}))?;
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            self.check_cancelled()?;
            let count = response.read(&mut chunk)?;
            if count == 0 {
                break;
            }
            if body.len() + count > MAX_BODY {
                bail!("HTTP response exceeds 2 MiB");
            }
            body.extend_from_slice(&chunk[..count]);
            if let Some(callback) = stream.as_mut() {
                callback(json!({"kind":"data", "body":STANDARD.encode(&chunk[..count])}))?;
            }
        }
        self.check_cancelled()?;
        if let Some(callback) = stream.as_mut() {
            callback(json!({"kind":"end"}))?;
        }
        Ok(
            json!({"status":status.as_u16(), "statusText":status.canonical_reason().unwrap_or(""),
            "url":url, "headers":headers, "body":STANDARD.encode(body)}),
        )
    }
}

fn valid_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    fn payload(url: &str) -> Value {
        json!({"url":url,"requestId":"test","method":"GET","headers":[],"redirect":"follow"})
    }

    #[test]
    fn validates_requests_before_network_and_bounds_concurrency() {
        let mut requests = Requests::default();
        for url in [
            "file:///etc/passwd",
            "ftp://example.com",
            "http://user:pass@example.com",
        ] {
            assert!(requests.start(&payload(url)).unwrap().run().is_err());
        }
        let mut value = payload("http://127.0.0.1:1");
        value["headers"] = json!([["Host", "example.com"]]);
        assert!(requests
            .start(&value)
            .unwrap()
            .run()
            .unwrap_err()
            .to_string()
            .contains("transport header"));
        let mut jobs = Vec::new();
        for id in 0..4 {
            value["requestId"] = json!(id.to_string());
            jobs.push(requests.start(&value).unwrap());
        }
        value["requestId"] = json!("overflow");
        assert!(requests.start(&value).is_err());
        requests.cancel(&json!({"requestId":"0"})).unwrap();
        assert!(jobs
            .remove(0)
            .run()
            .unwrap_err()
            .to_string()
            .contains("aborted"));
        assert!(requests.start(&value).is_ok());
    }

    #[test]
    fn returns_http_errors_and_binary_responses_and_limits_response_size() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for response in [
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 3\r\nContent-Type: application/octet-stream\r\n\r\n\0\x01\xff".as_slice(),
                b"HTTP/1.1 200 OK\r\nContent-Length: 2097153\r\n\r\n".as_slice(),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop { let mut line = String::new(); reader.read_line(&mut line).unwrap(); if line == "\r\n" { break; } }
                stream.write_all(response).unwrap();
            }
        });
        let mut requests = Requests::default();
        let value = payload(&format!("http://{address}/test"));
        let result = requests.start(&value).unwrap().run().unwrap();
        assert_eq!(result["status"], 503);
        assert_eq!(result["body"], STANDARD.encode([0, 1, 255]));
        assert!(requests
            .start(&value)
            .unwrap()
            .run()
            .unwrap_err()
            .to_string()
            .contains("2 MiB"));
        server.join().unwrap();
    }

    #[test]
    fn stream_forwards_headers_before_response_eof() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (data_seen_tx, data_seen_rx) = std::sync::mpsc::channel::<()>();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
                .unwrap();
            stream.flush().unwrap();
            stream.write_all(b"1\r\nx\r\n").unwrap();
            stream.flush().unwrap();
            data_seen_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("host forwarded data before EOF");
            stream.write_all(b"0\r\n\r\n").unwrap();
        });
        let mut requests = Requests::default();
        let request = requests
            .start(&payload(&format!("http://{address}/stream")))
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (result_tx, result_rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let result = request.run_stream(|chunk| {
                tx.send(chunk).unwrap();
                Ok(())
            });
            result_tx.send(result).unwrap();
        });
        let first = rx
            .recv_timeout(Duration::from_millis(100))
            .unwrap_or_else(|error| {
                panic!(
                    "headers before body EOF: {error}; worker={:?}",
                    result_rx.try_recv()
                )
            });
        assert_eq!(first["kind"], "headers");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap()["kind"],
            "data"
        );
        data_seen_tx.send(()).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap()["kind"],
            "end"
        );
        assert!(result_rx
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .is_ok());
        worker.join().unwrap();
        server.join().unwrap();
    }
}
