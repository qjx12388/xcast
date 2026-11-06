use anyhow::{bail, Context as _, Result};
use base64::Engine as _;
use reqwest::{blocking::Client, Url};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    net::{IpAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024;

pub fn valid_source(source: &str) -> bool {
    valid_url(source) || source.starts_with("data:image/") && source.len() <= 2_800_000
}

pub fn valid_url(source: &str) -> bool {
    let Ok(url) = Url::parse(source) else {
        return false;
    };
    url.scheme() == "https"
        && source.len() <= 4096
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url
            .host_str()
            .is_some_and(|host| host.parse::<IpAddr>().is_err())
}

pub(crate) fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || a >= 224
                || a == 169 && b == 254
                || a == 172 && (16..=31).contains(&b)
                || a == 192 && (b == 168 || b == 0)
                || a == 100 && (64..=127).contains(&b)
                || a == 192 && b == 0 && (c == 0 || c == 2)
                || a == 198 && (b == 18 || b == 19 || b == 51 && c == 100)
                || a == 203 && b == 0 && c == 113)
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            let first = segments[0];
            !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_unique_local()
                && !ip.is_unicast_link_local()
                && first & 0xe000 == 0x2000
                && !(first == 0x2001 && segments[1] == 0x0db8)
                && ip
                    .to_ipv4_mapped()
                    .is_none_or(|mapped| public_ip(IpAddr::V4(mapped)))
        }
    }
}

fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"\0\0\x01\0") {
        Some("ico")
    } else {
        let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
        let prefix = prefix.trim_start_matches(['\u{feff}', ' ', '\n', '\r', '\t']);
        (prefix.starts_with("<svg") || prefix.starts_with("<?xml") && prefix.contains("<svg"))
            .then_some("svg")
    }
}

pub fn load(source: &str, cache_dir: &Path) -> Result<PathBuf> {
    if source.starts_with("data:") {
        return decode_data_uri(source, cache_dir);
    }
    download(source, cache_dir)
}

fn decode_data_uri(source: &str, cache_dir: &Path) -> Result<PathBuf> {
    if !valid_source(source) {
        bail!("image data URI exceeds size limit");
    }
    let (header, body) = source.split_once(',').context("invalid image data URI")?;
    let (mime, base64) = if let Some(mime) = header.strip_suffix(";base64") {
        (mime, true)
    } else {
        (header, false)
    };
    let expected = match mime {
        "data:image/png" => "png",
        "data:image/jpeg" => "jpg",
        "data:image/gif" => "gif",
        "data:image/webp" => "webp",
        "data:image/x-icon" | "data:image/vnd.microsoft.icon" => "ico",
        "data:image/svg+xml" => "svg",
        _ => bail!("unsupported image data URI type"),
    };
    let bytes = if base64 {
        base64::engine::general_purpose::STANDARD.decode(body)?
    } else {
        percent_encoding::percent_decode_str(body).collect::<Vec<_>>()
    };
    if bytes.len() as u64 > MAX_IMAGE_BYTES || image_extension(&bytes) != Some(expected) {
        bail!("invalid image data URI content");
    }
    save_image(source, cache_dir, expected, bytes)
}

fn save_image(source: &str, cache_dir: &Path, extension: &str, bytes: Vec<u8>) -> Result<PathBuf> {
    fs::create_dir_all(cache_dir)?;
    let digest = Sha256::digest(source.as_bytes());
    let path = cache_dir.join(format!("{digest:x}.{extension}"));
    fs::write(&path, bytes)?;
    Ok(path)
}

fn download(source: &str, cache_dir: &Path) -> Result<PathBuf> {
    if !valid_url(source) {
        bail!("remote image URL must be public HTTPS on port 443");
    }
    let url = Url::parse(source)?;
    let host = url.host_str().context("remote image host missing")?;
    let address = (host, 443)
        .to_socket_addrs()?
        .find(|address| public_ip(address.ip()))
        .context("remote image host has no public address")?;
    let client = Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .resolve(host, address)
        .build()?;
    let mut response = client.get(url).send()?;
    if !response.status().is_success() {
        bail!("remote image returned {}", response.status());
    }
    if response
        .content_length()
        .is_some_and(|size| size > MAX_IMAGE_BYTES)
    {
        bail!("remote image exceeds 2 MiB");
    }
    let mut bytes = Vec::new();
    (&mut response)
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        bail!("remote image exceeds 2 MiB");
    }
    let extension = image_extension(&bytes).context("unsupported remote image format")?;
    save_image(source, cache_dir, extension, bytes)
}

#[cfg(test)]
mod tests {
    use super::{image_extension, load, public_ip, valid_source, valid_url};

    #[test]
    fn remote_urls_require_public_https_without_custom_ports() {
        assert!(valid_url("https://images.example.com/icon.png"));
        assert!(!valid_url("http://images.example.com/icon.png"));
        assert!(!valid_url("https://127.0.0.1/icon.png"));
        assert!(!valid_url("https://user:pass@images.example.com/icon.png"));
        assert!(!valid_url("https://images.example.com:8443/icon.png"));
        assert!(!public_ip("127.0.0.1".parse().unwrap()));
        assert!(!public_ip("192.168.0.1".parse().unwrap()));
        assert!(!public_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(public_ip("1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn accepts_known_image_signatures() {
        assert_eq!(image_extension(b"\x89PNG\r\n\x1a\nabc"), Some("png"));
        assert_eq!(
            image_extension(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
            Some("svg")
        );
        assert_eq!(image_extension(b"<html>not an image</html>"), None);
    }

    #[test]
    fn decodes_limited_image_data_uris() {
        let cache =
            std::env::temp_dir().join(format!("xcast-data-image-test-{}", uuid::Uuid::new_v4()));
        let svg =
            "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%2F%3E";
        let path = load(svg, &cache).unwrap();
        assert_eq!(
            std::fs::read(path).unwrap(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"
        );
        assert!(load("data:image/png;base64,PGh0bWw+", &cache).is_err());
        assert!(!valid_source(&format!(
            "data:image/png;base64,{}",
            "A".repeat(2_800_000)
        )));
        std::fs::remove_dir_all(cache).unwrap();
    }
}
