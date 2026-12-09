use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use crate::ai::{Document, ImageAttachment};
use flate2::read::ZlibDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};

const TEXT_EXTENSIONS: &[&str] = &["txt", "md", "csv", "json", "log", "rs", "js", "ts", "py"];
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];
const HEIC_EXTENSIONS: &[&str] = &["heic", "heif"];
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_ATTACHMENT_NAME_BYTES: usize = 180;
pub const MAX_PDF_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_PDF_DECOMPRESSED_STREAM_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_PDF_TOTAL_DECOMPRESSED_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_EXTRACTED_PDF_TEXT_BYTES: usize = 256 * 1024;

fn clean_attachment_name(path: &Path) -> String {
    let cleaned: String = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .filter(|character| !character.is_control())
        .take(180)
        .collect();
    if cleaned.is_empty() {
        "attachment".into()
    } else {
        cleaned
    }
}

pub fn documents(paths: &[PathBuf]) -> Result<Vec<Document>> {
    let (docs, images) = read_attachments(paths)?;
    ensure!(images.is_empty(), "Expected text or PDF documents; received image files");
    Ok(docs)
}

pub fn read_attachments(paths: &[PathBuf]) -> Result<(Vec<Document>, Vec<ImageAttachment>)> {
    ensure!(paths.len() <= 12, "Choose at most 12 attachments");
    let mut total_text = 0usize;
    let mut docs = Vec::new();
    let mut images = Vec::new();
    for path in paths {
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            ensure!(images.len() < 4, "Choose at most 4 image attachments");
            images.push(read_image_attachment(path)?);
        } else if ext == "pdf" {
            ensure!(docs.len() < 8, "Choose at most 8 text or PDF documents");
            let doc = read_pdf_document(path)?;
            total_text += doc.text.len();
            ensure!(total_text <= 1024 * 1024, "Attachments exceed 1 MiB text total");
            docs.push(doc);
        } else {
            ensure!(docs.len() < 8, "Choose at most 8 text or PDF documents");
            let doc = read_granted_file(path)?;
            total_text += doc.text.len();
            ensure!(total_text <= 1024 * 1024, "Attachments exceed 1 MiB text total");
            docs.push(doc);
        }
    }
    crate::ai::validate_documents(&docs)?;
    crate::ai::validate_images(&images)?;
    Ok((docs, images))
}

pub fn read_granted_file(path: &Path) -> Result<Document> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(
        TEXT_EXTENSIONS.contains(&extension.as_str()),
        "Choose UTF-8 text, Markdown, CSV, JSON, logs, source, PDF, or image files"
    );
    let bytes = read_verified_bounded(path, 256 * 1024)?;
    ensure!(!bytes.contains(&0), "Binary attachments are unsupported");
    let text = String::from_utf8(bytes).context("Attachment must be UTF-8 text")?;
    Ok(Document {
        name: clean_attachment_name(path),
        text,
    })
}

pub fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

fn clean_display_name(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| raw.to_owned());
    let mut cleaned = String::new();
    for ch in base.chars() {
        if ch.is_control() || matches!(ch, '/' | '\\') {
            continue;
        }
        if cleaned.len() + ch.len_utf8() > MAX_ATTACHMENT_NAME_BYTES {
            break;
        }
        cleaned.push(ch);
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "attachment".into()
    } else {
        trimmed.to_owned()
    }
}

/// Returns `true` if `path` has a `.heic` or `.heif` extension (case-insensitive).
pub fn is_heic_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|ext| {
            HEIC_EXTENSIONS
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

/// Validates and encodes transcoded PNG or JPEG image bytes (e.g., from macOS HEIC/HEIF
/// transcoding) into an `ImageAttachment`, enforcing size and magic-byte bounds.
pub fn attach_transcoded_image_bytes(
    display_name: &str,
    png_or_jpeg_bytes: &[u8],
    mime: &str,
) -> Result<ImageAttachment> {
    ensure!(!png_or_jpeg_bytes.is_empty(), "Transcoded image payload is empty");
    ensure!(
        png_or_jpeg_bytes.len() <= MAX_IMAGE_BYTES,
        "Transcoded image exceeds {} bytes limit",
        MAX_IMAGE_BYTES
    );
    let expected_mime = mime.trim().to_ascii_lowercase();
    ensure!(
        matches!(expected_mime.as_str(), "image/png" | "image/jpeg"),
        "Transcoded image MIME type must be image/png or image/jpeg"
    );
    let detected = detect_image_mime(png_or_jpeg_bytes)
        .context("Transcoded image bytes did not match a valid PNG or JPEG signature")?;
    ensure!(
        matches!(detected, "image/png" | "image/jpeg"),
        "Transcoded image bytes must be PNG or JPEG"
    );
    ensure!(
        detected == expected_mime,
        "Transcoded image MIME type does not match image header"
    );
    let attachment = ImageAttachment {
        name: clean_display_name(display_name),
        mime_type: detected.to_owned(),
        data_base64: STANDARD.encode(png_or_jpeg_bytes),
    };
    crate::ai::validate_images(std::slice::from_ref(&attachment))?;
    Ok(attachment)
}

pub fn read_image_attachment(path: &Path) -> Result<ImageAttachment> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(
        IMAGE_EXTENSIONS.contains(&extension.as_str()),
        "Choose PNG, JPEG, WebP, or GIF images"
    );
    let bytes = read_verified_bounded(path, MAX_IMAGE_BYTES)?;
    let mime = detect_image_mime(&bytes)
        .context("Image file contents did not match a valid PNG, JPEG, WebP, or GIF signature")?;
    let matches_ext = match extension.as_str() {
        "png" => mime == "image/png",
        "jpg" | "jpeg" => mime == "image/jpeg",
        "webp" => mime == "image/webp",
        "gif" => mime == "image/gif",
        _ => false,
    };
    ensure!(matches_ext, "Image file extension does not match image header");
    Ok(ImageAttachment {
        name: clean_attachment_name(path),
        mime_type: mime.to_owned(),
        data_base64: STANDARD.encode(&bytes),
    })
}

pub fn read_pdf_document(path: &Path) -> Result<Document> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(extension == "pdf", "Expected a .pdf file");
    let bytes = read_verified_bounded(path, MAX_PDF_BYTES)?;
    let text = extract_pdf_text_bytes(&bytes)?;
    Ok(Document {
        name: clean_attachment_name(path),
        text,
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from + needle.len() > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|rel| from + rel)
}

fn decode_pdf_literal_bytes(raw: &[u8]) -> String {
    if raw.starts_with(&[0xFE, 0xFF]) {
        let mut units = Vec::with_capacity(raw.len() / 2);
        for chunk in raw[2..].as_chunks::<2>().0 {
            units.push(u16::from_be_bytes([chunk[0], chunk[1]]));
        }
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_owned(),
        Err(_) => raw.iter().map(|&b| b as char).collect(),
    }
}

fn read_pdf_literal_string(data: &[u8], start_after_open_paren: usize) -> (String, usize) {
    let mut out = Vec::new();
    let mut depth = 1usize;
    let mut i = start_after_open_paren;
    while i < data.len() {
        let b = data[i];
        if b == b'\\' {
            i += 1;
            if i >= data.len() {
                break;
            }
            match data[i] {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'b' => out.push(0x08),
                b'f' => out.push(0x0C),
                b'(' | b')' | b'\\' => out.push(data[i]),
                b'\r' => {
                    if data.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                }
                b'\n' => {}
                c if (b'0'..=b'7').contains(&c) => {
                    let mut val = c - b'0';
                    for _ in 0..2 {
                        if let Some(&next) = data.get(i + 1) {
                            if (b'0'..=b'7').contains(&next) {
                                val = val.wrapping_mul(8).wrapping_add(next - b'0');
                                i += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    out.push(val);
                }
                other => out.push(other),
            }
            i += 1;
        } else if b == b'(' {
            depth += 1;
            out.push(b);
            i += 1;
        } else if b == b')' {
            depth -= 1;
            i += 1;
            if depth == 0 {
                break;
            }
            out.push(b);
        } else {
            out.push(b);
            i += 1;
        }
    }
    (decode_pdf_literal_bytes(&out), i)
}

fn read_pdf_hex_string(data: &[u8], start_after_open_angle: usize) -> (String, usize) {
    let mut hex = Vec::new();
    let mut i = start_after_open_angle;
    while i < data.len() && data[i] != b'>' {
        if !data[i].is_ascii_whitespace() {
            hex.push(data[i]);
        }
        i += 1;
    }
    if i < data.len() && data[i] == b'>' {
        i += 1;
    }
    if hex.len() % 2 == 1 {
        hex.push(b'0');
    }
    let mut raw = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_chunks::<2>().0 {
        if let Ok(text) = std::str::from_utf8(pair) {
            if let Ok(byte) = u8::from_str_radix(text, 16) {
                raw.push(byte);
            }
        }
    }
    (decode_pdf_literal_bytes(&raw), i)
}

fn push_pdf_text(out: &mut String, snippet: &str) {
    for ch in snippet.chars() {
        if out.len() >= MAX_EXTRACTED_PDF_TEXT_BYTES {
            return;
        }
        if ch == '\0' {
            continue;
        }
        if ch == '\r' {
            if !out.ends_with('\n') {
                out.push('\n');
            }
        } else if !ch.is_control() || matches!(ch, '\n' | '\t') {
            out.push(ch);
        }
    }
}

fn parse_pdf_content_stream(stream: &[u8], out: &mut String) {
    let mut last_string: Option<String> = None;
    let mut last_array: Option<String> = None;
    let mut in_array = false;
    let mut array_buf = String::new();
    let mut num_buf = String::new();
    let mut i = 0usize;

    while i < stream.len() && out.len() < MAX_EXTRACTED_PDF_TEXT_BYTES {
        let b = stream[i];
        if b == b'%' {
            while i < stream.len() && stream[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b.is_ascii_whitespace() {
            if in_array && !num_buf.is_empty() {
                if let Ok(kern) = num_buf.parse::<f64>() {
                    if kern <= -120.0 && !array_buf.ends_with(' ') && !array_buf.is_empty() {
                        array_buf.push(' ');
                    }
                }
                num_buf.clear();
            }
            i += 1;
            continue;
        }
        if b == b'(' {
            let (s, next) = read_pdf_literal_string(stream, i + 1);
            if in_array {
                array_buf.push_str(&s);
                num_buf.clear();
            } else {
                last_string = Some(s);
            }
            i = next;
            continue;
        }
        if b == b'<' && stream.get(i + 1) != Some(&b'<') {
            let (s, next) = read_pdf_hex_string(stream, i + 1);
            if in_array {
                array_buf.push_str(&s);
                num_buf.clear();
            } else {
                last_string = Some(s);
            }
            i = next;
            continue;
        }
        if b == b'[' {
            in_array = true;
            array_buf.clear();
            num_buf.clear();
            i += 1;
            continue;
        }
        if b == b']' && in_array {
            in_array = false;
            num_buf.clear();
            last_array = Some(std::mem::take(&mut array_buf));
            i += 1;
            continue;
        }
        if in_array && (b.is_ascii_digit() || b == b'-' || b == b'+' || b == b'.') {
            num_buf.push(b as char);
            i += 1;
            continue;
        }

        // Token / operator
        let start = i;
        while i < stream.len()
            && !stream[i].is_ascii_whitespace()
            && !matches!(stream[i], b'(' | b')' | b'[' | b']' | b'<' | b'>' | b'%')
        {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let op = &stream[start..i];
        match op {
            b"Tj" => {
                if let Some(s) = last_string.take() {
                    push_pdf_text(out, &s);
                }
            }
            b"'" | b"\"" => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                if let Some(s) = last_string.take() {
                    push_pdf_text(out, &s);
                }
            }
            b"TJ" => {
                if let Some(s) = last_array.take() {
                    push_pdf_text(out, &s);
                }
            }
            b"Td" | b"TD" | b"T*" | b"ET"
                if !out.is_empty() && !out.ends_with('\n') => {
                    out.push('\n');
                }
            _ => {}
        }
    }
}

pub fn extract_pdf_text_bytes(bytes: &[u8]) -> Result<String> {
    let head = &bytes[..bytes.len().min(1024)];
    ensure!(find_subslice(head, b"%PDF-", 0).is_some(), "Invalid PDF header");

    let mut extracted = String::new();
    let mut pos = 0usize;
    let mut stream_count = 0usize;
    let mut total_decompressed = 0usize;

    while let Some(stream_pos) = find_subslice(bytes, b"stream", pos) {
        let prev_ok = stream_pos == 0
            || bytes[stream_pos - 1].is_ascii_whitespace()
            || bytes[stream_pos - 1] == b'>';
        if !prev_ok {
            pos = stream_pos + 6;
            continue;
        }
        let after = stream_pos + 6;
        let data_start = if bytes.get(after..after + 2) == Some(b"\r\n") {
            after + 2
        } else if matches!(bytes.get(after), Some(b'\n' | b'\r')) {
            after + 1
        } else {
            pos = after;
            continue;
        };
        let Some(end_pos) = find_subslice(bytes, b"endstream", data_start) else {
            break;
        };
        stream_count += 1;
        ensure!(stream_count <= 512, "PDF contains too many streams");

        let dict_start = stream_pos.saturating_sub(512);
        let dict = &bytes[dict_start..stream_pos];
        let is_image_or_font = find_subslice(dict, b"/DCTDecode", 0).is_some()
            || find_subslice(dict, b"/JPXDecode", 0).is_some()
            || find_subslice(dict, b"/JBIG2Decode", 0).is_some()
            || find_subslice(dict, b"/CCITTFaxDecode", 0).is_some();

        if !is_image_or_font {
            let mut raw_stream = &bytes[data_start..end_pos];
            while raw_stream.ends_with(b"\r") || raw_stream.ends_with(b"\n") {
                raw_stream = &raw_stream[..raw_stream.len() - 1];
            }
            if find_subslice(dict, b"/FlateDecode", 0).is_some() {
                let mut decoder = ZlibDecoder::new(raw_stream);
                let mut inflated = Vec::new();
                if (&mut decoder)
                    .take((MAX_PDF_DECOMPRESSED_STREAM_BYTES + 1) as u64)
                    .read_to_end(&mut inflated)
                    .is_ok()
                {
                    ensure!(
                        inflated.len() <= MAX_PDF_DECOMPRESSED_STREAM_BYTES,
                        "PDF stream exceeds decompressed 2 MiB safety limit"
                    );
                    total_decompressed += inflated.len();
                    ensure!(
                        total_decompressed <= MAX_PDF_TOTAL_DECOMPRESSED_BYTES,
                        "PDF exceeds total decompressed 16 MiB safety limit"
                    );
                    parse_pdf_content_stream(&inflated, &mut extracted);
                }
            } else {
                parse_pdf_content_stream(raw_stream, &mut extracted);
            }
        }
        pos = end_pos + 9;
        if extracted.len() >= MAX_EXTRACTED_PDF_TEXT_BYTES {
            break;
        }
    }

    if extracted.trim().is_empty() {
        parse_pdf_content_stream(bytes, &mut extracted);
    }

    let cleaned = extracted
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    ensure!(
        !cleaned.is_empty(),
        "PDF contains no selectable text; capture a screen image or OCR it instead"
    );
    let mut final_text = cleaned;
    if final_text.len() > MAX_EXTRACTED_PDF_TEXT_BYTES {
        let mut end = MAX_EXTRACTED_PDF_TEXT_BYTES;
        while !final_text.is_char_boundary(end) {
            end -= 1;
        }
        final_text.truncate(end);
    }
    Ok(final_text)
}

#[cfg(unix)]
fn read_verified_bounded(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    let before = file.metadata()?;
    ensure!(before.is_file(), "Attachment must be a regular file");
    ensure!(
        before.len() <= max_bytes as u64,
        "Attachment exceeds {} bytes limit",
        max_bytes
    );
    let mut bytes = Vec::new();
    (&file).take((max_bytes + 1) as u64).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    ensure!(
        before.dev() == after.dev() && before.ino() == after.ino(),
        "Attachment changed while reading"
    );
    ensure!(bytes.len() <= max_bytes, "Attachment exceeds size limit");
    Ok(bytes)
}

#[cfg(windows)]
fn read_verified_bounded(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use windows_sys::Win32::Foundation::{GetLastError, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    let wide = path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    ensure!(raw != INVALID_HANDLE_VALUE, "Cannot open attachment ({})", unsafe {
        GetLastError()
    });
    let file = unsafe { std::fs::File::from_raw_handle(raw) };
    let mut before = BY_HANDLE_FILE_INFORMATION::default();
    let result = unsafe { GetFileInformationByHandle(raw, &mut before) };
    ensure!(result != 0, "Cannot verify attachment identity");
    ensure!(
        before.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "Attachment cannot be a reparse point"
    );
    ensure!(
        before.dwFileAttributes & 0x10 == 0,
        "Attachment must be a regular file"
    );
    let mut bytes = Vec::new();
    (&file).take((max_bytes + 1) as u64).read_to_end(&mut bytes)?;
    let mut after = BY_HANDLE_FILE_INFORMATION::default();
    let result = unsafe { GetFileInformationByHandle(raw, &mut after) };
    ensure!(result != 0, "Cannot recheck attachment identity");
    ensure!(
        before.dwVolumeSerialNumber == after.dwVolumeSerialNumber
            && before.nFileIndexHigh == after.nFileIndexHigh
            && before.nFileIndexLow == after.nFileIndexLow,
        "Attachment changed while reading"
    );
    ensure!(bytes.len() <= max_bytes, "Attachment exceeds size limit");
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_are_text_limited_and_identity_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        std::fs::write(&path, "explicit text").unwrap();
        assert_eq!(documents(std::slice::from_ref(&path)).unwrap()[0].text, "explicit text");
        let binary = dir.path().join("secret.bin");
        std::fs::write(&binary, b"binary").unwrap();
        assert!(documents(&[binary]).is_err());
        let nul = dir.path().join("nul.txt");
        std::fs::write(&nul, b"a\0b").unwrap();
        assert!(documents(&[nul]).is_err());
        let large = dir.path().join("large.txt");
        std::fs::write(&large, vec![b'x'; 256 * 1024 + 1]).unwrap();
        assert!(documents(&[large]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_not_a_picker_grant() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.txt");
        std::fs::write(&target, "private").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(target, &link).unwrap();
        assert!(documents(&[link]).is_err());
    }

    #[test]
    fn multimodal_images_and_flatedecode_pdf_with_zip_bomb_guard() {
        use flate2::{write::ZlibEncoder, Compression};
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let png_path = dir.path().join("shot.png");
        let mut png_bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        png_bytes.extend_from_slice(b"IHDRpayload");
        std::fs::write(&png_path, &png_bytes).unwrap();

        let spoofed_jpg = dir.path().join("fake.jpg");
        std::fs::write(&spoofed_jpg, &png_bytes).unwrap();
        assert!(read_image_attachment(&spoofed_jpg).is_err());

        // FlateDecode PDF fixture
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(b"BT /F1 12 Tf 72 720 Td (Hello ) Tj [(XCast) -200 (PDF)] TJ ET")
            .unwrap();
        let compressed = enc.finish().unwrap();
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n1 0 obj << /Length ");
        pdf.extend_from_slice(compressed.len().to_string().as_bytes());
        pdf.extend_from_slice(b" /Filter /FlateDecode >>\nstream\n");
        pdf.extend_from_slice(&compressed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n%%EOF\n");
        let pdf_path = dir.path().join("spec.pdf");
        std::fs::write(&pdf_path, &pdf).unwrap();

        let (docs, imgs) = read_attachments(&[png_path, pdf_path]).unwrap();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].mime_type, "image/png");
        assert_eq!(docs.len(), 1);
        assert!(docs[0].text.contains("Hello XCast PDF"));

        // Zip bomb guard (>2 MiB inflated single stream must fail loudly)
        let mut bomb_enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        let big = vec![b'A'; MAX_PDF_DECOMPRESSED_STREAM_BYTES + 1024];
        bomb_enc.write_all(&big).unwrap();
        let bomb_compressed = bomb_enc.finish().unwrap();
        let mut bomb_pdf = b"%PDF-1.4\n1 0 obj << /Filter /FlateDecode >>\nstream\n".to_vec();
        bomb_pdf.extend_from_slice(&bomb_compressed);
        bomb_pdf.extend_from_slice(b"\nendstream\nendobj\n");
        assert!(extract_pdf_text_bytes(&bomb_pdf).is_err());
    }

    #[test]
    fn heic_extension_detection_and_transcoded_image_bytes_validation() {
        assert!(is_heic_extension(Path::new("IMG_0001.heic")));
        assert!(is_heic_extension(Path::new("/Users/test/Photo.HEIC")));
        assert!(is_heic_extension(Path::new("frame.heif")));
        assert!(is_heic_extension(Path::new("frame.HEIF")));
        assert!(!is_heic_extension(Path::new("shot.png")));
        assert!(!is_heic_extension(Path::new("shot.jpg")));
        assert!(!is_heic_extension(Path::new("heic")));
        assert!(!is_heic_extension(Path::new("note.heic.txt")));

        let mut png_bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        png_bytes.extend_from_slice(b"IHDR_transcoded_payload");
        let attached_png =
            attach_transcoded_image_bytes("IMG_1234.HEIC", &png_bytes, "image/png").unwrap();
        assert_eq!(attached_png.name, "IMG_1234.HEIC");
        assert_eq!(attached_png.mime_type, "image/png");
        assert_eq!(
            STANDARD.decode(attached_png.data_base64.as_bytes()).unwrap(),
            png_bytes
        );

        let mut jpeg_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpeg_bytes.extend_from_slice(b"JFIF_payload");
        let attached_jpg =
            attach_transcoded_image_bytes("../dir/photo\x00\n.heif", &jpeg_bytes, "IMAGE/JPEG")
                .unwrap();
        assert_eq!(attached_jpg.name, "photo.heif");
        assert_eq!(attached_jpg.mime_type, "image/jpeg");

        // Multi-byte UTF-8 name exceeding 180 bytes must truncate cleanly on char boundary.
        let long_cjk_name = format!("{}.heic", "照".repeat(100));
        let attached_cjk =
            attach_transcoded_image_bytes(&long_cjk_name, &png_bytes, "image/png").unwrap();
        assert!(attached_cjk.name.len() <= MAX_ATTACHMENT_NAME_BYTES);
        assert!(crate::ai::validate_images(&[attached_cjk]).is_ok());

        // Reject empty payload, oversized payload, MIME mismatch, unsupported GIF, and bogus bytes.
        assert!(attach_transcoded_image_bytes("a.heic", &[], "image/png").is_err());
        let mut oversized = b"\x89PNG\r\n\x1a\n".to_vec();
        oversized.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(attach_transcoded_image_bytes("big.heic", &oversized, "image/png").is_err());
        assert!(attach_transcoded_image_bytes("mismatch.heic", &png_bytes, "image/jpeg").is_err());
        assert!(attach_transcoded_image_bytes("gif.heic", b"GIF89a1234", "image/gif").is_err());
        assert!(attach_transcoded_image_bytes("bad.heic", b"not-an-image", "image/png").is_err());
    }
}
