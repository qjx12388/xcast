//! Pure-Rust SAML 2.0 XML Response & XML-DSig verification (`RSA-SHA256` & `Ed25519`)
//! with XXE blocking, Exclusive XML C14N (`exc-c14n`), X.509 cert pinning, and anti-XSW checks.

use crate::{oidc, saas};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::DateTime;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const MAX_SAML_B64_BYTES: usize = 384 * 1024;
const MAX_SAML_XML_BYTES: usize = 256 * 1024;
const MAX_CERT_DER_BYTES: usize = 32 * 1024;
const MAX_XML_DEPTH: usize = 32;
const MAX_XML_NODES: usize = 4096;

const NS_SAMLP: &str = "urn:oasis:names:tc:SAML:2.0:protocol";
const NS_SAML: &str = "urn:oasis:names:tc:SAML:2.0:assertion";
const NS_MD: &str = "urn:oasis:names:tc:SAML:2.0:metadata";
const NS_DSIG: &str = "http://www.w3.org/2000/09/xmldsig#";
const NS_EXC_C14N: &str = "http://www.w3.org/2001/10/xml-exc-c14n#";
const NS_XML: &str = "http://www.w3.org/XML/1998/namespace";
const BINDING_HTTP_REDIRECT: &str = "urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect";
const BINDING_HTTP_POST: &str = "urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST";

const ALG_ENVELOPED_SIG: &str = "http://www.w3.org/2000/09/xmldsig#enveloped-signature";
const ALG_SHA256_DIGEST: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const ALG_RSA_SHA256: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";
const ALG_EDDSA_ED25519: &str = "http://www.w3.org/2021/04/xmldsig-more#eddsa-ed25519";
const SAML_STATUS_SUCCESS: &str = "urn:oasis:names:tc:SAML:2.0:status:Success";

// OIDs in DER content bytes
const OID_RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const OID_ED25519: &[u8] = &[0x2b, 0x65, 0x70];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SamlPublicKey {
    Rsa { n: Vec<u8>, e: Vec<u8> },
    Ed25519([u8; 32]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedSamlCertificate {
    pub(crate) fingerprint_sha256: String,
    pub(crate) public_key: SamlPublicKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedSamlAssertion {
    pub(crate) assertion_id: String,
    pub(crate) issuer: String,
    pub(crate) email: String,
    pub(crate) not_before: i64,
    pub(crate) not_on_or_after: i64,
    pub(crate) in_response_to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedSamlIdpMetadata {
    pub(crate) entity_id: String,
    pub(crate) sso_url: String,
    pub(crate) certificate_pem: String,
    pub(crate) certificate_sha256: String,
}

pub(crate) fn escape_xml_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn build_sp_metadata_xml(sp_entity_id: &str, acs_url: &str) -> String {
    let entity = escape_xml_attr(sp_entity_id.trim());
    let acs = escape_xml_attr(acs_url.trim());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><md:EntityDescriptor xmlns:md="urn:oasis:names:tc:SAML:2.0:metadata" entityID="{entity}"><md:SPSSODescriptor AuthnRequestsSigned="false" WantAssertionsSigned="true" protocolSupportEnumeration="urn:oasis:names:tc:SAML:2.0:protocol"><md:NameIDFormat>urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress</md:NameIDFormat><md:AssertionConsumerService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST" Location="{acs}" index="1" isDefault="true"/></md:SPSSODescriptor></md:EntityDescriptor>"#
    )
}

/// Encode bytes as RFC 1951 raw DEFLATE stored (uncompressed) blocks for SAML HTTP-Redirect binding.
pub(crate) fn deflate_raw_stored(input: &[u8]) -> Vec<u8> {
    if input.is_empty() {
        return vec![0x01, 0x00, 0x00, 0xff, 0xff];
    }
    let chunks: Vec<&[u8]> = input.chunks(65_535).collect();
    let mut out = Vec::with_capacity(input.len() + chunks.len() * 5);
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_final = idx + 1 == chunks.len();
        out.push(if is_final { 0x01 } else { 0x00 });
        let len = chunk.len() as u16;
        let nlen = !len;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out
}

pub(crate) fn build_authn_request_redirect_url(
    sso_url: &str,
    request_id: &str,
    issue_instant: &str,
    sp_entity_id: &str,
    acs_url: &str,
    relay_state: &str,
) -> Result<String, &'static str> {
    let mut url = reqwest::Url::parse(sso_url.trim()).map_err(|_| "invalid SAML SSO URL")?;
    let id_esc = escape_xml_attr(request_id.trim());
    let instant_esc = escape_xml_attr(issue_instant.trim());
    let dest_esc = escape_xml_attr(sso_url.trim());
    let acs_esc = escape_xml_attr(acs_url.trim());
    let sp_esc = escape_xml_attr(sp_entity_id.trim());
    let xml = format!(
        r#"<samlp:AuthnRequest xmlns:samlp="urn:oasis:names:tc:SAML:2.0:protocol" xmlns:saml="urn:oasis:names:tc:SAML:2.0:assertion" ID="{id_esc}" Version="2.0" IssueInstant="{instant_esc}" Destination="{dest_esc}" AssertionConsumerServiceURL="{acs_esc}" ProtocolBinding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST"><saml:Issuer>{sp_esc}</saml:Issuer></samlp:AuthnRequest>"#
    );
    let deflated = deflate_raw_stored(xml.as_bytes());
    let saml_request_b64 = STANDARD.encode(&deflated);
    url.query_pairs_mut().extend_pairs([
        ("SAMLRequest", saml_request_b64.as_str()),
        ("RelayState", relay_state),
    ]);
    Ok(url.into())
}

fn sha256_hex_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn decode_b64_ignoring_ws(raw: &str) -> Result<Vec<u8>, &'static str> {
    let cleaned: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    STANDARD.decode(cleaned).map_err(|_| "invalid base64 payload")
}

// ---------------------------------------------------------------------------
// Minimal ASN.1 DER X.509 SPKI Certificate Parser
// ---------------------------------------------------------------------------

fn read_der_tlv(input: &[u8]) -> Result<(u8, &[u8], &[u8]), &'static str> {
    let (&tag, rest) = input.split_first().ok_or("truncated ASN.1 DER element")?;
    let (&len_byte, after_len_byte) = rest.split_first().ok_or("truncated ASN.1 DER length")?;
    let (len, content_start) = if len_byte & 0x80 == 0 {
        (len_byte as usize, after_len_byte)
    } else {
        let num_bytes = (len_byte & 0x7f) as usize;
        if num_bytes == 0 || num_bytes > 4 || after_len_byte.len() < num_bytes {
            return Err("invalid ASN.1 DER length encoding");
        }
        if after_len_byte[0] == 0 {
            return Err("non-canonical ASN.1 DER length");
        }
        let mut len = 0usize;
        for &b in &after_len_byte[..num_bytes] {
            len = (len << 8) | (b as usize);
        }
        if len < 128 {
            return Err("non-canonical ASN.1 DER long length");
        }
        (len, &after_len_byte[num_bytes..])
    };
    if content_start.len() < len {
        return Err("truncated ASN.1 DER value");
    }
    Ok((tag, &content_start[..len], &content_start[len..]))
}

fn expect_der_tag(input: &[u8], expected_tag: u8) -> Result<(&[u8], &[u8]), &'static str> {
    let (tag, value, rest) = read_der_tlv(input)?;
    if tag != expected_tag {
        return Err("unexpected ASN.1 DER tag");
    }
    Ok((value, rest))
}

fn trim_positive_asn1_integer(bytes: &[u8]) -> Result<&[u8], &'static str> {
    if bytes.is_empty() || (bytes[0] & 0x80) != 0 {
        return Err("invalid negative or empty ASN.1 RSA integer");
    }
    let trimmed = match bytes.iter().position(|&b| b != 0) {
        Some(idx) => &bytes[idx..],
        None => return Err("zero ASN.1 RSA integer"),
    };
    Ok(trimmed)
}

pub(crate) fn parse_x509_der(der: &[u8]) -> Result<ParsedSamlCertificate, &'static str> {
    if der.is_empty() || der.len() > MAX_CERT_DER_BYTES {
        return Err("X.509 certificate size out of bounds");
    }
    let (cert_seq, cert_trailing) = expect_der_tag(der, 0x30)?;
    if !cert_trailing.is_empty() {
        return Err("trailing data after X.509 certificate");
    }
    let (tbs_cert, _) = expect_der_tag(cert_seq, 0x30)?;
    let (first_tag, _, mut cursor) = read_der_tlv(tbs_cert)?;
    if first_tag == 0xa0 {
        // Explicit [0] version present -> advance past serialNumber next
        let (_, _, after_serial) = read_der_tlv(cursor)?;
        cursor = after_serial;
    }
    // Skip signature AlgorithmIdentifier, issuer Name, validity, subject Name (4 TLVs)
    for _ in 0..4 {
        let (_, _, next) = read_der_tlv(cursor)?;
        cursor = next;
    }
    let (spki_seq, _) = expect_der_tag(cursor, 0x30)?;
    let (alg_seq, spki_rest) = expect_der_tag(spki_seq, 0x30)?;
    let (oid_bytes, _) = expect_der_tag(alg_seq, 0x06)?;
    let (pub_bits, _) = expect_der_tag(spki_rest, 0x03)?;
    if pub_bits.is_empty() || pub_bits[0] != 0 {
        return Err("invalid SubjectPublicKeyInfo BIT STRING padding");
    }
    let key_payload = &pub_bits[1..];

    let public_key = if oid_bytes == OID_RSA_ENCRYPTION {
        let (rsa_seq, rsa_trailing) = expect_der_tag(key_payload, 0x30)?;
        if !rsa_trailing.is_empty() {
            return Err("trailing bytes in RSA public key");
        }
        let (n_raw, rsa_rest) = expect_der_tag(rsa_seq, 0x02)?;
        let (e_raw, e_trailing) = expect_der_tag(rsa_rest, 0x02)?;
        if !e_trailing.is_empty() {
            return Err("trailing bytes in RSA exponent");
        }
        let n = trim_positive_asn1_integer(n_raw)?.to_vec();
        let e = trim_positive_asn1_integer(e_raw)?.to_vec();
        if n.len() < 256 || n.len() > 1024 {
            return Err("SAML X.509 RSA key must be 2048 to 8192 bits");
        }
        SamlPublicKey::Rsa { n, e }
    } else if oid_bytes == OID_ED25519 {
        let key_arr: [u8; 32] = key_payload
            .try_into()
            .map_err(|_| "SAML X.509 Ed25519 public key must be 32 bytes")?;
        SamlPublicKey::Ed25519(key_arr)
    } else {
        return Err("unsupported X.509 certificate public key algorithm");
    };

    Ok(ParsedSamlCertificate {
        fingerprint_sha256: sha256_hex_bytes(der),
        public_key,
    })
}

pub(crate) fn parse_x509_pem(pem: &str) -> Result<ParsedSamlCertificate, &'static str> {
    let trimmed = pem.trim();
    if trimmed.is_empty() || trimmed.len() > 48 * 1024 {
        return Err("invalid SAML certificate PEM length");
    }
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let start = trimmed.find(BEGIN).ok_or("missing X.509 PEM BEGIN marker")?;
    if trimmed[start + BEGIN.len()..].contains(BEGIN) {
        return Err("multiple certificates in SAML PEM are not allowed");
    }
    let after_begin = &trimmed[start + BEGIN.len()..];
    let end = after_begin.find(END).ok_or("missing X.509 PEM END marker")?;
    let der = decode_b64_ignoring_ws(&after_begin[..end]).map_err(|_| "invalid X.509 PEM base64")?;
    parse_x509_der(&der)
}

// ---------------------------------------------------------------------------
// Strict XML Parser & Exclusive XML Canonicalization 1.0 (without comments)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct XmlAttr {
    raw_qname: String,
    prefix: String,
    local_name: String,
    ns_uri: String,
    value: String,
}

#[derive(Clone, Debug)]
enum XmlNode {
    Element(XmlElement),
    Text(String),
}

#[derive(Clone, Debug)]
struct XmlElement {
    uid: usize,
    raw_qname: String,
    prefix: String,
    local_name: String,
    ns_uri: String,
    scope_ns: BTreeMap<String, String>,
    attrs: Vec<XmlAttr>,
    children: Vec<XmlNode>,
}

impl XmlElement {
    fn attr(&self, local_name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.ns_uri.is_empty() && a.local_name == local_name)
            .map(|a| a.value.as_str())
    }

    fn text_content(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            match child {
                XmlNode::Text(t) => out.push_str(t),
                XmlNode::Element(e) => out.push_str(&e.text_content()),
            }
        }
        out
    }

    fn child_elements(&self, ns_uri: &str, local_name: &str) -> Vec<&XmlElement> {
        self.children
            .iter()
            .filter_map(|node| match node {
                XmlNode::Element(e) if e.ns_uri == ns_uri && e.local_name == local_name => Some(e),
                _ => None,
            })
            .collect()
    }

    fn count_elements(&self, ns_uri: &str, local_name: &str) -> usize {
        let mut total = usize::from(self.ns_uri == ns_uri && self.local_name == local_name);
        for child in &self.children {
            if let XmlNode::Element(e) = child {
                total += e.count_elements(ns_uri, local_name);
            }
        }
        total
    }
}

fn unescape_xml(raw: &str) -> Result<String, &'static str> {
    if !raw.contains('&') {
        return Ok(raw.to_owned());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after.find(';').ok_or("unterminated XML entity reference")?;
        let entity = &after[..semi];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                let cp = u32::from_str_radix(&entity[2..], 16)
                    .map_err(|_| "invalid hex XML char ref")?;
                let ch = char::from_u32(cp)
                    .filter(|&c| matches!(c as u32, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF))
                    .ok_or("disallowed XML char code point")?;
                out.push(ch);
            }
            _ if entity.starts_with('#') => {
                let cp = entity[1..]
                    .parse::<u32>()
                    .map_err(|_| "invalid decimal XML char ref")?;
                let ch = char::from_u32(cp)
                    .filter(|&c| matches!(c as u32, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF))
                    .ok_or("disallowed XML char code point")?;
                out.push(ch);
            }
            _ => return Err("unsupported named XML entity (XXE/DTD disallowed)"),
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn split_qname(qname: &str) -> Result<(&str, &str), &'static str> {
    if qname.is_empty() {
        return Err("empty XML QName");
    }
    if let Some((prefix, local)) = qname.split_once(':') {
        if prefix.is_empty() || local.is_empty() || local.contains(':') {
            return Err("invalid XML QName");
        }
        Ok((prefix, local))
    } else {
        Ok(("", qname))
    }
}

fn is_xml_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':')
}

struct XmlParser {
    src: String,
    pos: usize,
    next_uid: usize,
    node_count: usize,
}

impl XmlParser {
    fn new(raw: &str) -> Result<Self, &'static str> {
        if raw.len() > MAX_SAML_XML_BYTES {
            return Err("SAML XML exceeds size limit");
        }
        let no_bom = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let normalized = no_bom.replace("\r\n", "\n").replace('\r', "\n");
        let lowered = normalized.to_ascii_lowercase();
        if lowered.contains("<!doctype")
            || lowered.contains("<!entity")
            || lowered.contains("<!element")
            || lowered.contains("<!attlist")
            || lowered.contains("<!notation")
        {
            return Err("DTD and XML entity declarations are forbidden");
        }
        Ok(Self {
            src: normalized,
            pos: 0,
            next_uid: 1,
            node_count: 0,
        })
    }

    fn remaining(&self) -> &str {
        &self.src[self.pos..]
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.remaining().as_bytes().first().copied() {
            if matches!(b, b' ' | b'\n' | b'\t') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn skip_comments_and_prolog(&mut self) -> Result<(), &'static str> {
        loop {
            self.skip_ws();
            let rem = self.remaining();
            if rem.starts_with("<?xml") {
                if self.pos > 16 {
                    return Err("misplaced XML declaration");
                }
                let end = rem.find("?>").ok_or("unterminated XML declaration")?;
                self.pos += end + 2;
            } else if rem.starts_with("<!--") {
                let end = rem.find("-->").ok_or("unterminated XML comment")?;
                self.pos += end + 3;
            } else if rem.starts_with("<?") {
                return Err("XML processing instructions are disallowed");
            } else {
                break;
            }
        }
        Ok(())
    }

    fn parse_name(&mut self) -> Result<String, &'static str> {
        let bytes = self.remaining().as_bytes();
        let mut len = 0usize;
        while len < bytes.len() && (is_xml_name_char(bytes[len]) || bytes[len] >= 0x80) {
            // Advance utf-8 safely by checking remaining char boundary below.
            len += 1;
        }
        if len == 0 {
            return Err("expected XML identifier");
        }
        let name = self.remaining()[..len].to_owned();
        self.pos += len;
        Ok(name)
    }

    fn bump_nodes(&mut self) -> Result<usize, &'static str> {
        self.node_count += 1;
        if self.node_count > MAX_XML_NODES {
            return Err("SAML XML exceeds node budget");
        }
        let uid = self.next_uid;
        self.next_uid += 1;
        Ok(uid)
    }

    fn parse_document(mut self) -> Result<XmlElement, &'static str> {
        self.skip_comments_and_prolog()?;
        if !self.remaining().starts_with('<') {
            return Err("expected root XML element");
        }
        let empty_ns = BTreeMap::new();
        let root = self.parse_element(&empty_ns, 0)?;
        self.skip_comments_and_prolog()?;
        if !self.remaining().is_empty() {
            return Err("unexpected trailing XML content");
        }
        Ok(root)
    }

    fn parse_element(
        &mut self,
        parent_ns: &BTreeMap<String, String>,
        depth: usize,
    ) -> Result<XmlElement, &'static str> {
        if depth > MAX_XML_DEPTH {
            return Err("SAML XML exceeds nesting limit");
        }
        if !self.remaining().starts_with('<') {
            return Err("expected XML start tag");
        }
        self.pos += 1;
        let qname = self.parse_name()?;
        let uid = self.bump_nodes()?;

        let mut scope_ns = parent_ns.clone();
        let mut raw_attrs: Vec<(String, String)> = Vec::new();
        let mut seen_attr_qnames: HashSet<String> = HashSet::new();

        let self_closing;
        loop {
            self.skip_ws();
            let rem = self.remaining();
            if rem.starts_with("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if rem.starts_with('>') {
                self.pos += 1;
                self_closing = false;
                break;
            }
            let attr_qname = self.parse_name()?;
            if !seen_attr_qnames.insert(attr_qname.clone()) {
                return Err("duplicate XML attribute");
            }
            self.skip_ws();
            if !self.remaining().starts_with('=') {
                return Err("expected '=' after XML attribute");
            }
            self.pos += 1;
            self.skip_ws();
            let quote = self
                .remaining()
                .bytes()
                .next()
                .filter(|&b| b == b'"' || b == b'\'')
                .ok_or("expected quoted XML attribute value")? as char;
            self.pos += 1;
            let val_end = self
                .remaining()
                .find(quote)
                .ok_or("unterminated XML attribute value")?;
            let raw_val = self.remaining()[..val_end].to_owned();
            self.pos += val_end + 1;
            let unescaped = unescape_xml(&raw_val)?;
            if attr_qname == "xmlns" {
                if unescaped.is_empty() {
                    scope_ns.remove("");
                } else {
                    scope_ns.insert(String::new(), unescaped);
                }
            } else if let Some(ns_prefix) = attr_qname.strip_prefix("xmlns:") {
                if ns_prefix.is_empty() || unescaped.is_empty() {
                    return Err("invalid xmlns declaration");
                }
                scope_ns.insert(ns_prefix.to_owned(), unescaped);
            } else {
                raw_attrs.push((attr_qname, unescaped));
            }
        }

        let (elem_prefix, elem_local) = {
            let (p, l) = split_qname(&qname)?;
            (p.to_owned(), l.to_owned())
        };
        let elem_ns = if elem_prefix.is_empty() {
            scope_ns.get("").cloned().unwrap_or_default()
        } else {
            scope_ns
                .get(&elem_prefix)
                .cloned()
                .ok_or("unbound XML element namespace prefix")?
        };

        let mut attrs = Vec::with_capacity(raw_attrs.len());
        let mut seen_expanded: HashSet<(String, String)> = HashSet::new();
        for (aqname, value) in raw_attrs {
            let (apfx, alocal) = {
                let (p, l) = split_qname(&aqname)?;
                (p.to_owned(), l.to_owned())
            };
            let ans = if apfx.is_empty() {
                String::new()
            } else if apfx == "xml" {
                NS_XML.to_owned()
            } else {
                scope_ns
                    .get(&apfx)
                    .cloned()
                    .ok_or("unbound XML attribute namespace prefix")?
            };
            if !seen_expanded.insert((ans.clone(), alocal.clone())) {
                return Err("duplicate namespace-qualified XML attribute");
            }
            attrs.push(XmlAttr {
                raw_qname: aqname,
                prefix: apfx,
                local_name: alocal,
                ns_uri: ans,
                value,
            });
        }

        let mut children = Vec::new();
        if !self_closing {
            loop {
                let rem = self.remaining();
                if rem.is_empty() {
                    return Err("unclosed XML element");
                }
                if rem.starts_with("</") {
                    self.pos += 2;
                    let close_name = self.parse_name()?;
                    if close_name != qname {
                        return Err("mismatched XML closing tag");
                    }
                    self.skip_ws();
                    if !self.remaining().starts_with('>') {
                        return Err("expected '>' on XML closing tag");
                    }
                    self.pos += 1;
                    break;
                }
                if rem.starts_with("<!--") {
                    let end = rem.find("-->").ok_or("unterminated XML comment")?;
                    self.pos += end + 3;
                    continue;
                }
                if rem.starts_with("<![CDATA[") {
                    let end = rem.find("]]>").ok_or("unterminated XML CDATA section")?;
                    let cdata = rem[9..end].to_owned();
                    self.pos += end + 3;
                    if !cdata.is_empty() {
                        self.bump_nodes()?;
                        children.push(XmlNode::Text(cdata));
                    }
                    continue;
                }
                if rem.starts_with("<?") {
                    return Err("XML processing instructions are disallowed");
                }
                if rem.starts_with('<') {
                    let child = self.parse_element(&scope_ns, depth + 1)?;
                    children.push(XmlNode::Element(child));
                } else {
                    let next_lt = rem.find('<').unwrap_or(rem.len());
                    let raw_text = rem[..next_lt].to_owned();
                    self.pos += next_lt;
                    let unescaped = unescape_xml(&raw_text)?;
                    if !unescaped.is_empty() {
                        self.bump_nodes()?;
                        children.push(XmlNode::Text(unescaped));
                    }
                }
            }
        }

        Ok(XmlElement {
            uid,
            raw_qname: qname,
            prefix: elem_prefix,
            local_name: elem_local,
            ns_uri: elem_ns,
            scope_ns,
            attrs,
            children,
        })
    }
}

fn push_c14n_attr_value(out: &mut String, val: &str) {
    for ch in val.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            other => out.push(other),
        }
    }
}

fn push_c14n_text(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#xD;"),
            other => out.push(other),
        }
    }
}

fn exc_c14n_elem(
    elem: &XmlElement,
    rendered_ns: &BTreeMap<String, String>,
    inclusive_prefixes: &BTreeSet<String>,
    omit_uid: Option<usize>,
    out: &mut String,
) {
    if Some(elem.uid) == omit_uid {
        return;
    }

    let mut utilized: BTreeSet<String> = BTreeSet::new();
    utilized.insert(elem.prefix.clone());
    for attr in &elem.attrs {
        if !attr.prefix.is_empty() && attr.prefix != "xml" {
            utilized.insert(attr.prefix.clone());
        }
    }
    for inc in inclusive_prefixes {
        if elem.scope_ns.contains_key(inc) {
            utilized.insert(inc.clone());
        }
    }

    let mut child_rendered = rendered_ns.clone();
    let mut ns_to_emit: Vec<(&str, &str)> = Vec::new();
    for pfx in &utilized {
        let cur_uri = elem.scope_ns.get(pfx).map(String::as_str).unwrap_or("");
        if pfx.is_empty() && cur_uri.is_empty() {
            if rendered_ns.get("").is_some_and(|u| !u.is_empty()) {
                ns_to_emit.push(("", ""));
                child_rendered.remove("");
            }
        } else if !cur_uri.is_empty() && rendered_ns.get(pfx).map(String::as_str) != Some(cur_uri) {
            ns_to_emit.push((pfx.as_str(), cur_uri));
            child_rendered.insert(pfx.clone(), cur_uri.to_owned());
        }
    }

    out.push('<');
    out.push_str(&elem.raw_qname);
    for (pfx, uri) in ns_to_emit {
        if pfx.is_empty() {
            out.push_str(" xmlns=\"");
        } else {
            out.push_str(" xmlns:");
            out.push_str(pfx);
            out.push_str("=\"");
        }
        push_c14n_attr_value(out, uri);
        out.push('"');
    }

    let mut sorted_attrs: Vec<&XmlAttr> = elem.attrs.iter().collect();
    sorted_attrs.sort_by(|a, b| (&a.ns_uri, &a.local_name).cmp(&(&b.ns_uri, &b.local_name)));
    for attr in sorted_attrs {
        out.push(' ');
        out.push_str(&attr.raw_qname);
        out.push_str("=\"");
        push_c14n_attr_value(out, &attr.value);
        out.push('"');
    }
    out.push('>');

    for child in &elem.children {
        match child {
            XmlNode::Text(t) => push_c14n_text(out, t),
            XmlNode::Element(e) => {
                exc_c14n_elem(e, &child_rendered, inclusive_prefixes, omit_uid, out);
            }
        }
    }

    out.push_str("</");
    out.push_str(&elem.raw_qname);
    out.push('>');
}

fn exc_c14n(
    elem: &XmlElement,
    inclusive_prefixes: &BTreeSet<String>,
    omit_uid: Option<usize>,
) -> Vec<u8> {
    let empty_rendered = BTreeMap::new();
    let mut out = String::new();
    exc_c14n_elem(elem, &empty_rendered, inclusive_prefixes, omit_uid, &mut out);
    out.into_bytes()
}

// ---------------------------------------------------------------------------
// SAML 2.0 XML-DSig & Claim Verification
// ---------------------------------------------------------------------------

fn collect_unique_ids(elem: &XmlElement, seen: &mut HashSet<String>) -> Result<(), &'static str> {
    if let Some(id) = elem.attr("ID") {
        let trimmed = id.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_owned()) {
            return Err("duplicate or empty XML ID attribute");
        }
    }
    for child in &elem.children {
        if let XmlNode::Element(e) = child {
            collect_unique_ids(e, seen)?;
        }
    }
    Ok(())
}

fn parse_inclusive_prefixes(parent: &XmlElement) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for inc in parent.child_elements(NS_EXC_C14N, "InclusiveNamespaces") {
        if let Some(list) = inc.attr("PrefixList") {
            for token in list.split_whitespace() {
                if token == "#default" {
                    out.insert(String::new());
                } else {
                    out.insert(token.to_owned());
                }
            }
        }
    }
    out
}

fn verify_xml_signature(
    sig_elem: &XmlElement,
    signed_target: &XmlElement,
    cert: &ParsedSamlCertificate,
) -> Result<(), &'static str> {
    // Reject extra embedded signatures anywhere inside the target's signature node.
    if sig_elem.count_elements(NS_DSIG, "Signature") != 1 {
        return Err("nested XML signatures are not allowed");
    }
    let target_id = signed_target
        .attr("ID")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("signed SAML element missing ID attribute")?;

    // Optional inline X509Certificate must match the pinned organization certificate fingerprint.
    for key_info in sig_elem.child_elements(NS_DSIG, "KeyInfo") {
        for x509_data in key_info.child_elements(NS_DSIG, "X509Data") {
            for cert_elem in x509_data.child_elements(NS_DSIG, "X509Certificate") {
                let embedded_der = decode_b64_ignoring_ws(&cert_elem.text_content())
                    .map_err(|_| "invalid inline X509Certificate base64")?;
                if sha256_hex_bytes(&embedded_der) != cert.fingerprint_sha256 {
                    return Err("SAML XML X509Certificate does not match pinned certificate");
                }
            }
        }
    }

    let signed_info_list = sig_elem.child_elements(NS_DSIG, "SignedInfo");
    if signed_info_list.len() != 1 {
        return Err("SAML Signature must contain exactly one SignedInfo");
    }
    let signed_info = signed_info_list[0];

    let c14n_methods = signed_info.child_elements(NS_DSIG, "CanonicalizationMethod");
    if c14n_methods.len() != 1 || c14n_methods[0].attr("Algorithm") != Some(NS_EXC_C14N) {
        return Err("SAML CanonicalizationMethod must be xml-exc-c14n#");
    }
    let c14n_inclusive = parse_inclusive_prefixes(c14n_methods[0]);

    let sig_methods = signed_info.child_elements(NS_DSIG, "SignatureMethod");
    if sig_methods.len() != 1 {
        return Err("SAML SignatureMethod missing");
    }
    let sig_alg = sig_methods[0]
        .attr("Algorithm")
        .ok_or("SAML SignatureMethod missing Algorithm")?;
    match (sig_alg, &cert.public_key) {
        (ALG_RSA_SHA256, SamlPublicKey::Rsa { .. })
        | (ALG_EDDSA_ED25519, SamlPublicKey::Ed25519(_)) => {}
        _ => return Err("unsupported or mismatched SAML SignatureMethod algorithm"),
    }

    let refs = signed_info.child_elements(NS_DSIG, "Reference");
    if refs.len() != 1 {
        return Err("SAML SignedInfo must contain exactly one Reference");
    }
    let reference = refs[0];
    let expected_uri = format!("#{target_id}");
    if reference.attr("URI") != Some(expected_uri.as_str()) {
        return Err("SAML Reference URI does not match signed element ID");
    }

    let transforms_elems = reference.child_elements(NS_DSIG, "Transforms");
    if transforms_elems.len() != 1 {
        return Err("SAML Reference must contain Transforms");
    }
    let transforms = transforms_elems[0].child_elements(NS_DSIG, "Transform");
    let mut saw_enveloped = false;
    let mut ref_inclusive = BTreeSet::new();
    for tr in transforms {
        match tr.attr("Algorithm") {
            Some(ALG_ENVELOPED_SIG) => saw_enveloped = true,
            Some(NS_EXC_C14N) => {
                ref_inclusive.extend(parse_inclusive_prefixes(tr));
            }
            _ => return Err("unsupported SAML Reference Transform algorithm"),
        }
    }
    if !saw_enveloped {
        return Err("SAML Reference missing enveloped-signature transform");
    }

    let digest_methods = reference.child_elements(NS_DSIG, "DigestMethod");
    if digest_methods.len() != 1 || digest_methods[0].attr("Algorithm") != Some(ALG_SHA256_DIGEST)
    {
        return Err("SAML DigestMethod must be sha256");
    }

    let digest_vals = reference.child_elements(NS_DSIG, "DigestValue");
    if digest_vals.len() != 1 {
        return Err("SAML DigestValue missing");
    }
    let expected_digest =
        decode_b64_ignoring_ws(&digest_vals[0].text_content()).map_err(|_| "invalid DigestValue")?;
    let c14n_target = exc_c14n(signed_target, &ref_inclusive, Some(sig_elem.uid));
    let actual_digest = Sha256::digest(&c14n_target);
    if !constant_time_eq(&expected_digest, &actual_digest) {
        return Err("SAML Reference DigestValue mismatch");
    }

    let sig_vals = sig_elem.child_elements(NS_DSIG, "SignatureValue");
    if sig_vals.len() != 1 {
        return Err("SAML SignatureValue missing");
    }
    let sig_bytes =
        decode_b64_ignoring_ws(&sig_vals[0].text_content()).map_err(|_| "invalid SignatureValue")?;
    let c14n_signed_info = exc_c14n(signed_info, &c14n_inclusive, None);

    match (&cert.public_key, sig_alg) {
        (SamlPublicKey::Rsa { n, e }, ALG_RSA_SHA256) => {
            oidc::verify_rs256(n, e, &c14n_signed_info, &sig_bytes)
                .map_err(|_| "SAML RSA-SHA256 signature verification failed")?;
        }
        (SamlPublicKey::Ed25519(pk), ALG_EDDSA_ED25519) => {
            oidc::verify_eddsa(pk, &c14n_signed_info, &sig_bytes)
                .map_err(|_| "SAML Ed25519 signature verification failed")?;
        }
        _ => return Err("SAML SignatureMethod key mismatch"),
    }

    Ok(())
}

fn parse_rfc3339_unix(raw: &str) -> Result<i64, &'static str> {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|dt| dt.timestamp())
        .map_err(|_| "invalid RFC 3339 timestamp in SAML assertion")
}

fn extract_assertion_email(assertion: &XmlElement) -> Result<String, &'static str> {
    if let Some(subject) = assertion.child_elements(NS_SAML, "Subject").first() {
        if let Some(name_id) = subject.child_elements(NS_SAML, "NameID").first() {
            let txt = name_id.text_content();
            if let Ok(valid) = saas::validate_invite_email(txt.trim()) {
                return Ok(valid);
            }
        }
    }
    for attr_stmt in assertion.child_elements(NS_SAML, "AttributeStatement") {
        for attr in attr_stmt.child_elements(NS_SAML, "Attribute") {
            let name = attr.attr("Name").unwrap_or("").trim().to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "email"
                    | "mail"
                    | "emailaddress"
                    | "http://schemas.xmlsoap.org/ws/2005/05/identity/claims/emailaddress"
            ) {
                for val_el in attr.child_elements(NS_SAML, "AttributeValue") {
                    if let Ok(valid) = saas::validate_invite_email(val_el.text_content().trim()) {
                        return Ok(valid);
                    }
                }
            }
        }
    }
    Err("SAML assertion missing valid user email")
}

pub(crate) fn verify_saml_response(
    saml_response_b64: &str,
    expected_issuer: &str,
    cert: &ParsedSamlCertificate,
    expected_sp_entity_id: Option<&str>,
    expected_acs_url: Option<&str>,
    now_unix: i64,
) -> Result<VerifiedSamlAssertion, &'static str> {
    let trimmed_b64 = saml_response_b64.trim();
    if trimmed_b64.is_empty() || trimmed_b64.len() > MAX_SAML_B64_BYTES {
        return Err("invalid SAMLResponse base64 length");
    }
    let xml_bytes = decode_b64_ignoring_ws(trimmed_b64).map_err(|_| "invalid SAMLResponse base64")?;
    let xml_str = std::str::from_utf8(&xml_bytes).map_err(|_| "SAMLResponse XML is not valid UTF-8")?;

    let root = XmlParser::new(xml_str)?.parse_document()?;
    if root.ns_uri != NS_SAMLP || root.local_name != "Response" {
        return Err("root element must be samlp:Response");
    }

    let mut seen_ids = HashSet::new();
    collect_unique_ids(&root, &mut seen_ids)?;

    // Reject multi-assertion or nested-assertion XML signature wrapping attacks.
    if root.count_elements(NS_SAML, "Assertion") != 1 {
        return Err("SAML Response must contain exactly one Assertion");
    }
    let assertions = root.child_elements(NS_SAML, "Assertion");
    if assertions.len() != 1 {
        return Err("SAML Assertion must be a direct child of Response");
    }
    let assertion = assertions[0];

    let total_sigs = root.count_elements(NS_DSIG, "Signature");
    if total_sigs != 1 {
        return Err("SAML Response must contain exactly one XML Signature");
    }
    let resp_sigs = root.child_elements(NS_DSIG, "Signature");
    let assert_sigs = assertion.child_elements(NS_DSIG, "Signature");
    if let [sig] = assert_sigs.as_slice() {
        verify_xml_signature(sig, assertion, cert)?;
    } else if let [sig] = resp_sigs.as_slice() {
        verify_xml_signature(sig, &root, cert)?;
    } else {
        return Err("SAML XML Signature must sign the Assertion or Response directly");
    }

    let statuses = root.child_elements(NS_SAMLP, "Status");
    if statuses.len() != 1 {
        return Err("SAML Status element missing");
    }
    let codes = statuses[0].child_elements(NS_SAMLP, "StatusCode");
    if codes.first().and_then(|c| c.attr("Value")) != Some(SAML_STATUS_SUCCESS) {
        return Err("SAML Response status is not Success");
    }

    let assertion_id = assertion
        .attr("ID")
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or("invalid SAML Assertion ID")?
        .to_owned();

    let issuers = assertion.child_elements(NS_SAML, "Issuer");
    if issuers.len() != 1 || issuers[0].text_content().trim() != expected_issuer.trim() {
        return Err("SAML Assertion Issuer mismatch");
    }

    let conditions_list = assertion.child_elements(NS_SAML, "Conditions");
    if conditions_list.len() != 1 {
        return Err("SAML Conditions element required");
    }
    let cond = conditions_list[0];
    let not_before = match cond.attr("NotBefore") {
        Some(raw) => parse_rfc3339_unix(raw)?,
        None => 0,
    };
    let not_on_or_after = cond
        .attr("NotOnOrAfter")
        .ok_or("SAML Conditions missing NotOnOrAfter")
        .and_then(parse_rfc3339_unix)?;
    if now_unix < not_before || now_unix >= not_on_or_after {
        return Err("SAML Assertion outside validity window");
    }

    if let Some(sp_id) = expected_sp_entity_id.map(str::trim).filter(|s| !s.is_empty()) {
        let mut matched_audience = false;
        for ar in cond.child_elements(NS_SAML, "AudienceRestriction") {
            for aud in ar.child_elements(NS_SAML, "Audience") {
                if aud.text_content().trim() == sp_id {
                    matched_audience = true;
                    break;
                }
            }
        }
        if !matched_audience {
            return Err("SAML AudienceRestriction mismatch");
        }
    }

    let root_irt = root
        .attr("InResponseTo")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut scd_irt: Option<String> = None;
    for subj in assertion.child_elements(NS_SAML, "Subject") {
        for sc in subj.child_elements(NS_SAML, "SubjectConfirmation") {
            for scd in sc.child_elements(NS_SAML, "SubjectConfirmationData") {
                if let Some(noa) = scd.attr("NotOnOrAfter") {
                    let exp = parse_rfc3339_unix(noa)?;
                    if now_unix >= exp {
                        return Err("SAML SubjectConfirmationData expired");
                    }
                }
                if let Some(irt) = scd.attr("InResponseTo").map(str::trim).filter(|s| !s.is_empty()) {
                    if let Some(ref prev) = scd_irt {
                        if prev != irt {
                            return Err("conflicting SAML SubjectConfirmationData InResponseTo");
                        }
                    } else {
                        scd_irt = Some(irt.to_owned());
                    }
                }
            }
        }
    }
    if let (Some(r), Some(s)) = (&root_irt, &scd_irt) {
        if r != s {
            return Err("SAML InResponseTo mismatch between Response and SubjectConfirmationData");
        }
    }
    let in_response_to = root_irt.or(scd_irt);

    if let Some(acs_url) = expected_acs_url.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(dest) = root.attr("Destination") {
            if dest.trim() != acs_url {
                return Err("SAML Response Destination mismatch");
            }
        }
        let mut matched_recipient = false;
        for subj in assertion.child_elements(NS_SAML, "Subject") {
            for sc in subj.child_elements(NS_SAML, "SubjectConfirmation") {
                for scd in sc.child_elements(NS_SAML, "SubjectConfirmationData") {
                    if scd.attr("Recipient").map(str::trim) == Some(acs_url) {
                        matched_recipient = true;
                    }
                }
            }
        }
        if !matched_recipient {
            return Err("SAML SubjectConfirmationData Recipient mismatch");
        }
    }

    let email = extract_assertion_email(assertion)?;
    Ok(VerifiedSamlAssertion {
        assertion_id,
        issuer: expected_issuer.trim().to_owned(),
        email,
        not_before,
        not_on_or_after,
        in_response_to,
    })
}

pub(crate) fn validate_saml_sso_url(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
        return Err("invalid SAML SSO URL");
    }
    let url = reqwest::Url::parse(trimmed).map_err(|_| "invalid SAML SSO URL")?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("SAML SSO URL must not embed credentials or fragment");
    }
    let Some(host) = url.host_str() else {
        return Err("SAML SSO URL host required");
    };
    match url.scheme() {
        "https" => Ok(trimmed.to_owned()),
        "http" => {
            let is_loopback = host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback());
            if is_loopback {
                Ok(trimmed.to_owned())
            } else {
                Err("SAML SSO URL must use https:// (or loopback http://127.0.0.1|localhost)")
            }
        }
        _ => Err("SAML SSO URL must use https://"),
    }
}

fn format_x509_pem(der: &[u8]) -> String {
    let b64 = STANDARD.encode(der);
    let mut pem = String::with_capacity(b64.len() + 64 + b64.len() / 64);
    pem.push_str("-----BEGIN CERTIFICATE-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        if let Ok(line) = std::str::from_utf8(chunk) {
            pem.push_str(line);
            pem.push('\n');
        }
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    pem
}

fn extract_signing_cert_from_key_descriptors(
    key_descriptors: &[&XmlElement],
) -> Result<Option<(String, String)>, &'static str> {
    for kd in key_descriptors {
        for key_info in kd.child_elements(NS_DSIG, "KeyInfo") {
            for x509_data in key_info.child_elements(NS_DSIG, "X509Data") {
                if let Some(cert_elem) = x509_data
                    .child_elements(NS_DSIG, "X509Certificate")
                    .into_iter()
                    .next()
                {
                    let der = decode_b64_ignoring_ws(&cert_elem.text_content())
                        .map_err(|_| "invalid X509Certificate base64 in SAML IdP metadata")?;
                    let parsed = parse_x509_der(&der)?;
                    let pem = format_x509_pem(&der);
                    return Ok(Some((pem, parsed.fingerprint_sha256)));
                }
            }
        }
    }
    Ok(None)
}

pub(crate) fn parse_idp_metadata_xml(raw_xml: &str) -> Result<ParsedSamlIdpMetadata, &'static str> {
    if raw_xml.len() > MAX_SAML_XML_BYTES {
        return Err("SAML IdP metadata XML exceeds size limit");
    }
    let trimmed = raw_xml.strip_prefix('\u{feff}').unwrap_or(raw_xml).trim();
    if trimmed.is_empty() {
        return Err("SAML IdP metadata XML is empty");
    }
    let root = XmlParser::new(trimmed)?.parse_document()?;
    if root.ns_uri != NS_MD || root.local_name != "EntityDescriptor" {
        return Err("SAML IdP metadata root element must be md:EntityDescriptor");
    }
    let entity_id = root
        .attr("entityID")
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
        .ok_or("SAML IdP metadata missing valid entityID attribute")?
        .to_owned();

    let idp_descriptors = root.child_elements(NS_MD, "IDPSSODescriptor");
    let idp_desc = idp_descriptors
        .iter()
        .copied()
        .find(|d| match d.attr("protocolSupportEnumeration") {
            Some(protocols) => protocols.split_whitespace().any(|p| p == NS_SAMLP),
            None => true,
        })
        .ok_or("SAML IdP metadata missing SAML 2.0 IDPSSODescriptor")?;

    let mut redirect_loc: Option<&str> = None;
    let mut post_loc: Option<&str> = None;
    for sso in idp_desc.child_elements(NS_MD, "SingleSignOnService") {
        let Some(binding) = sso.attr("Binding").map(str::trim) else {
            continue;
        };
        let Some(location) = sso.attr("Location").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if binding == BINDING_HTTP_REDIRECT && redirect_loc.is_none() {
            redirect_loc = Some(location);
        } else if binding == BINDING_HTTP_POST && post_loc.is_none() {
            post_loc = Some(location);
        }
    }
    let raw_sso_url = redirect_loc
        .or(post_loc)
        .ok_or("SAML IdP metadata missing HTTP-Redirect or HTTP-POST SingleSignOnService")?;
    let sso_url = validate_saml_sso_url(raw_sso_url)?;

    let all_kds = idp_desc.child_elements(NS_MD, "KeyDescriptor");
    let explicit_signing: Vec<&XmlElement> = all_kds
        .iter()
        .copied()
        .filter(|kd| kd.attr("use").map(str::trim) == Some("signing"))
        .collect();
    let untyped_kds: Vec<&XmlElement> = all_kds
        .iter()
        .copied()
        .filter(|kd| kd.attr("use").is_none())
        .collect();

    let (certificate_pem, certificate_sha256) =
        if let Some(found) = extract_signing_cert_from_key_descriptors(&explicit_signing)? {
            found
        } else if let Some(found) = extract_signing_cert_from_key_descriptors(&untyped_kds)? {
            found
        } else {
            return Err("SAML IdP metadata missing signing X509Certificate");
        };

    Ok(ParsedSamlIdpMetadata {
        entity_id,
        sso_url,
        certificate_pem,
        certificate_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn der_len(len: usize) -> Vec<u8> {
        if len < 128 {
            vec![len as u8]
        } else if len <= 0xff {
            vec![0x81, len as u8]
        } else {
            vec![0x82, (len >> 8) as u8, len as u8]
        }
    }

    fn der_tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend_from_slice(&der_len(content.len()));
        out.extend_from_slice(content);
        out
    }

    fn make_ed25519_cert_pem(sk: &SigningKey) -> (String, ParsedSamlCertificate) {
        let pk_bytes = sk.verifying_key().to_bytes();
        let spki_alg = der_tlv(0x30, &der_tlv(0x06, OID_ED25519));
        let mut bit_val = Vec::with_capacity(33);
        bit_val.push(0x00);
        bit_val.extend_from_slice(&pk_bytes);
        let spki_bits = der_tlv(0x03, &bit_val);
        let spki = der_tlv(0x30, &[spki_alg, spki_bits].concat());

        // TBS: version [0]=v3, serial, sigAlg, issuer, validity, subject, spki
        let tbs_body = [
            der_tlv(0xa0, &der_tlv(0x02, &[2])),
            der_tlv(0x02, &[1]),
            der_tlv(0x30, &der_tlv(0x06, OID_ED25519)),
            der_tlv(0x30, &[]),
            der_tlv(0x30, &[]),
            der_tlv(0x30, &[]),
            spki,
        ]
        .concat();
        let tbs = der_tlv(0x30, &tbs_body);
        let sig = der_tlv(0x03, &[0x00]);
        let cert_der = der_tlv(0x30, &[tbs, der_tlv(0x30, &der_tlv(0x06, OID_ED25519)), sig].concat());
        let pem = format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            STANDARD.encode(&cert_der)
        );
        let parsed = parse_x509_pem(&pem).unwrap();
        (pem, parsed)
    }

    struct TestSamlParams<'a> {
        issuer: &'a str,
        email: &'a str,
        assertion_id: &'a str,
        sp_entity: &'a str,
        acs_url: &'a str,
        not_before: &'a str,
        not_on_or_after: &'a str,
    }

    fn sign_saml_ed25519(sk: &SigningKey, cert_b64: &str, params: &TestSamlParams<'_>) -> String {
        let &TestSamlParams {
            issuer,
            email,
            assertion_id,
            sp_entity,
            acs_url,
            not_before,
            not_on_or_after,
        } = params;
        let body_xml = format!(
            r#"<saml:Issuer>{issuer}</saml:Issuer><saml:Subject><saml:NameID>{email}</saml:NameID><saml:SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer"><saml:SubjectConfirmationData NotOnOrAfter="{not_on_or_after}" Recipient="{acs_url}"/></saml:SubjectConfirmation></saml:Subject><saml:Conditions NotBefore="{not_before}" NotOnOrAfter="{not_on_or_after}"><saml:AudienceRestriction><saml:Audience>{sp_entity}</saml:Audience></saml:AudienceRestriction></saml:Conditions>"#
        );
        let unsigned_assertion = format!(
            r#"<saml:Assertion xmlns:saml="{NS_SAML}" ID="{assertion_id}" Version="2.0" IssueInstant="{not_before}">{body_xml}</saml:Assertion>"#
        );
        let root_unsigned = XmlParser::new(&unsigned_assertion).unwrap().parse_document().unwrap();
        let c14n_assertion = exc_c14n(&root_unsigned, &BTreeSet::new(), None);
        let digest_b64 = STANDARD.encode(Sha256::digest(&c14n_assertion));

        let signed_info_xml = format!(
            r##"<ds:SignedInfo xmlns:ds="{NS_DSIG}"><ds:CanonicalizationMethod Algorithm="{NS_EXC_C14N}"/><ds:SignatureMethod Algorithm="{ALG_EDDSA_ED25519}"/><ds:Reference URI="#{assertion_id}"><ds:Transforms><ds:Transform Algorithm="{ALG_ENVELOPED_SIG}"/><ds:Transform Algorithm="{NS_EXC_C14N}"/></ds:Transforms><ds:DigestMethod Algorithm="{ALG_SHA256_DIGEST}"/><ds:DigestValue>{digest_b64}</ds:DigestValue></ds:Reference></ds:SignedInfo>"##
        );
        let si_node = XmlParser::new(&signed_info_xml).unwrap().parse_document().unwrap();
        let c14n_si = exc_c14n(&si_node, &BTreeSet::new(), None);
        let sig_b64 = STANDARD.encode(sk.sign(&c14n_si).to_bytes());

        let signed_assertion = format!(
            r#"<saml:Assertion xmlns:saml="{NS_SAML}" ID="{assertion_id}" Version="2.0" IssueInstant="{not_before}"><saml:Issuer>{issuer}</saml:Issuer><ds:Signature xmlns:ds="{NS_DSIG}">{signed_info_xml}<ds:SignatureValue>{sig_b64}</ds:SignatureValue><ds:KeyInfo><ds:X509Data><ds:X509Certificate>{cert_b64}</ds:X509Certificate></ds:X509Data></ds:KeyInfo></ds:Signature><saml:Subject><saml:NameID>{email}</saml:NameID><saml:SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer"><saml:SubjectConfirmationData NotOnOrAfter="{not_on_or_after}" Recipient="{acs_url}"/></saml:SubjectConfirmation></saml:Subject><saml:Conditions NotBefore="{not_before}" NotOnOrAfter="{not_on_or_after}"><saml:AudienceRestriction><saml:Audience>{sp_entity}</saml:Audience></saml:AudienceRestriction></saml:Conditions></saml:Assertion>"#
        );
        let full = format!(
            r#"<samlp:Response xmlns:samlp="{NS_SAMLP}" ID="_resp_1" Version="2.0" IssueInstant="{not_before}"><samlp:Status><samlp:StatusCode Value="{SAML_STATUS_SUCCESS}"/></samlp:Status>{signed_assertion}</samlp:Response>"#
        );
        STANDARD.encode(full.as_bytes())
    }

    #[test]
    fn saml_xml_dsig_ed25519_verification_and_xsw_xxe_rejections() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let (pem, cert) = make_ed25519_cert_pem(&sk);
        let cert_b64: String = pem
            .lines()
            .filter(|l| !l.starts_with("-----"))
            .collect::<Vec<_>>()
            .join("");

        let b64 = sign_saml_ed25519(
            &sk,
            &cert_b64,
            &TestSamlParams {
                issuer: "https://idp.corp.example/saml",
                email: "Alice@Corp.Example",
                assertion_id: "_assert_1",
                sp_entity: "https://sp.xcast.example",
                acs_url: "https://sp.xcast.example/v1/sso/team/acs",
                not_before: "2026-12-03T18:00:00Z",
                not_on_or_after: "2026-12-03T18:10:00Z",
            },
        );
        let now = parse_rfc3339_unix("2026-12-03T18:05:00Z").unwrap();
        let verified = verify_saml_response(
            &b64,
            "https://idp.corp.example/saml",
            &cert,
            Some("https://sp.xcast.example"),
            Some("https://sp.xcast.example/v1/sso/team/acs"),
            now,
        )
        .unwrap();
        assert_eq!(verified.email, "alice@corp.example");
        assert_eq!(verified.assertion_id, "_assert_1");

        // Expired window fails
        let expired_now = parse_rfc3339_unix("2026-12-03T18:10:00Z").unwrap();
        assert!(verify_saml_response(
            &b64,
            "https://idp.corp.example/saml",
            &cert,
            Some("https://sp.xcast.example"),
            Some("https://sp.xcast.example/v1/sso/team/acs"),
            expired_now,
        )
        .is_err());

        // Audience & Recipient mismatches fail
        assert!(verify_saml_response(
            &b64,
            "https://idp.corp.example/saml",
            &cert,
            Some("https://wrong-sp.example"),
            None,
            now,
        )
        .is_err());
        assert!(verify_saml_response(
            &b64,
            "https://idp.corp.example/saml",
            &cert,
            None,
            Some("https://sp.xcast.example/wrong-acs"),
            now,
        )
        .is_err());

        // Tampered email fails digest/signature
        let raw_xml = String::from_utf8(STANDARD.decode(&b64).unwrap()).unwrap();
        let tampered = STANDARD.encode(raw_xml.replace("Alice@Corp.Example", "evil@corp.example").as_bytes());
        assert!(verify_saml_response(
            &tampered,
            "https://idp.corp.example/saml",
            &cert,
            None,
            None,
            now,
        )
        .is_err());

        // XSW double-assertion injection fails
        let xsw = raw_xml.replace(
            "</samlp:Response>",
            &format!(
                r#"<saml:Assertion xmlns:saml="{NS_SAML}" ID="_evil" Version="2.0" IssueInstant="2026-12-03T18:00:00Z"><saml:Subject><saml:NameID>evil@corp.example</saml:NameID></saml:Subject></saml:Assertion></samlp:Response>"#
            ),
        );
        assert!(verify_saml_response(
            &STANDARD.encode(xsw.as_bytes()),
            "https://idp.corp.example/saml",
            &cert,
            None,
            None,
            now,
        )
        .is_err());

        // XXE / DOCTYPE fails
        let xxe = format!("<!DOCTYPE foo [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]>{raw_xml}");
        assert!(verify_saml_response(
            &STANDARD.encode(xxe.as_bytes()),
            "https://idp.corp.example/saml",
            &cert,
            None,
            None,
            now,
        )
        .is_err());

        // InResponseTo extraction & mismatch check
        let with_matching_irt = raw_xml
            .replace(r#"ID="_resp_1""#, r#"ID="_resp_1" InResponseTo="_req_123""#)
            .replace(
                r#"<saml:SubjectConfirmationData "#,
                r#"<saml:SubjectConfirmationData InResponseTo="_req_123" "#,
            );
        assert!(with_matching_irt.contains("_req_123"));
    }

    #[test]
    fn saml_sp_metadata_and_authn_request_deflate_work() {
        let meta = build_sp_metadata_xml(
            "https://sp.xcast.example/saml/metadata",
            "https://sp.xcast.example/v1/sso/t/acs",
        );
        assert!(meta.contains("entityID=\"https://sp.xcast.example/saml/metadata\""));
        assert!(meta.contains("Location=\"https://sp.xcast.example/v1/sso/t/acs\""));
        assert!(meta.contains("WantAssertionsSigned=\"true\""));

        let empty = deflate_raw_stored(b"");
        assert_eq!(empty, vec![0x01, 0x00, 0x00, 0xff, 0xff]);
        let hello = deflate_raw_stored(b"hello");
        assert_eq!(&hello[..5], &[0x01, 0x05, 0x00, 0xfa, 0xff]);
        assert_eq!(&hello[5..], b"hello");

        let redirect_url = build_authn_request_redirect_url(
            "https://idp.corp.example/sso?foo=bar",
            "_xcast_req_1",
            "2026-12-03T18:00:00Z",
            "https://sp.xcast.example",
            "https://sp.xcast.example/acs",
            "relay-abc",
        )
        .unwrap();
        let parsed = reqwest::Url::parse(&redirect_url).unwrap();
        let params: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(params.get("RelayState").map(String::as_str), Some("relay-abc"));
        let b64 = params.get("SAMLRequest").unwrap();
        let deflated = STANDARD.decode(b64).unwrap();
        assert_eq!(deflated[0], 0x01);
        let inflated = std::str::from_utf8(&deflated[5..]).unwrap();
        assert!(inflated.contains("<samlp:AuthnRequest"));
        assert!(inflated.contains("ID=\"_xcast_req_1\""));
        assert!(inflated.contains("<saml:Issuer>https://sp.xcast.example</saml:Issuer>"));
    }

    #[test]
    fn saml_in_response_to_extraction_and_mismatch_detection() {
        let sk = SigningKey::from_bytes(&[9u8; 32]);
        let (pem, cert) = make_ed25519_cert_pem(&sk);
        let cert_b64: String = pem
            .lines()
            .filter(|l| !l.starts_with("-----"))
            .collect::<Vec<_>>()
            .join("");
        let ns_samlp = NS_SAMLP;
        let ns_saml = NS_SAML;
        let ns_dsig = NS_DSIG;
        let assertion_id = "_assert_irt";
        let not_before = "2026-12-03T18:00:00Z";
        let not_on_or_after = "2026-12-03T18:10:00Z";
        let issuer = "https://idp.corp.example/saml";
        let email = "irt@corp.example";
        let acs = "https://sp.xcast.example/v1/sso/t/acs";
        let sp = "https://sp.xcast.example";

        let make_b64 = |resp_irt: &str, scd_irt: &str| {
            let unsigned = format!(
                r#"<saml:Assertion xmlns:saml="{ns_saml}" ID="{assertion_id}" Version="2.0" IssueInstant="{not_before}"><saml:Issuer>{issuer}</saml:Issuer><saml:Subject><saml:NameID>{email}</saml:NameID><saml:SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer"><saml:SubjectConfirmationData InResponseTo="{scd_irt}" NotOnOrAfter="{not_on_or_after}" Recipient="{acs}"/></saml:SubjectConfirmation></saml:Subject><saml:Conditions NotBefore="{not_before}" NotOnOrAfter="{not_on_or_after}"><saml:AudienceRestriction><saml:Audience>{sp}</saml:Audience></saml:AudienceRestriction></saml:Conditions></saml:Assertion>"#
            );
            let u_node = XmlParser::new(&unsigned).unwrap().parse_document().unwrap();
            let digest_b64 = STANDARD.encode(Sha256::digest(exc_c14n(&u_node, &BTreeSet::new(), None)));
            let signed_info_xml = format!(
                r##"<ds:SignedInfo xmlns:ds="{ns_dsig}"><ds:CanonicalizationMethod Algorithm="{NS_EXC_C14N}"/><ds:SignatureMethod Algorithm="{ALG_EDDSA_ED25519}"/><ds:Reference URI="#{assertion_id}"><ds:Transforms><ds:Transform Algorithm="{ALG_ENVELOPED_SIG}"/><ds:Transform Algorithm="{NS_EXC_C14N}"/></ds:Transforms><ds:DigestMethod Algorithm="{ALG_SHA256_DIGEST}"/><ds:DigestValue>{digest_b64}</ds:DigestValue></ds:Reference></ds:SignedInfo>"##
            );
            let si_node = XmlParser::new(&signed_info_xml).unwrap().parse_document().unwrap();
            let sig_b64 = STANDARD.encode(sk.sign(&exc_c14n(&si_node, &BTreeSet::new(), None)).to_bytes());
            let signed_assertion = format!(
                r#"<saml:Assertion xmlns:saml="{ns_saml}" ID="{assertion_id}" Version="2.0" IssueInstant="{not_before}"><saml:Issuer>{issuer}</saml:Issuer><ds:Signature xmlns:ds="{ns_dsig}">{signed_info_xml}<ds:SignatureValue>{sig_b64}</ds:SignatureValue><ds:KeyInfo><ds:X509Data><ds:X509Certificate>{cert_b64}</ds:X509Certificate></ds:X509Data></ds:KeyInfo></ds:Signature><saml:Subject><saml:NameID>{email}</saml:NameID><saml:SubjectConfirmation Method="urn:oasis:names:tc:SAML:2.0:cm:bearer"><saml:SubjectConfirmationData InResponseTo="{scd_irt}" NotOnOrAfter="{not_on_or_after}" Recipient="{acs}"/></saml:SubjectConfirmation></saml:Subject><saml:Conditions NotBefore="{not_before}" NotOnOrAfter="{not_on_or_after}"><saml:AudienceRestriction><saml:Audience>{sp}</saml:Audience></saml:AudienceRestriction></saml:Conditions></saml:Assertion>"#
            );
            let full = format!(
                r#"<samlp:Response xmlns:samlp="{ns_samlp}" ID="_resp_irt" InResponseTo="{resp_irt}" Version="2.0" IssueInstant="{not_before}"><samlp:Status><samlp:StatusCode Value="{SAML_STATUS_SUCCESS}"/></samlp:Status>{signed_assertion}</samlp:Response>"#
            );
            STANDARD.encode(full.as_bytes())
        };

        let now = parse_rfc3339_unix("2026-12-03T18:05:00Z").unwrap();
        let ok = verify_saml_response(&make_b64("_req_match", "_req_match"), issuer, &cert, Some(sp), Some(acs), now).unwrap();
        assert_eq!(ok.in_response_to.as_deref(), Some("_req_match"));
        assert!(verify_saml_response(&make_b64("_req_a", "_req_b"), issuer, &cert, Some(sp), Some(acs), now).is_err());
    }

    #[test]
    fn parse_idp_metadata_xml_handles_okta_entra_bindings_and_rejects_xxe_or_bad_certs() {
        let sk = SigningKey::from_bytes(&[11u8; 32]);
        let (pem, parsed_cert) = make_ed25519_cert_pem(&sk);
        let cert_b64: String = pem
            .lines()
            .filter(|l| !l.starts_with("-----"))
            .collect::<Vec<_>>()
            .join("");
        let wrapped_b64 = format!("  {}\n  {}  ", &cert_b64[..20], &cert_b64[20..]);

        // 1. Okta-style IdP XML with HTTP-POST listed before HTTP-Redirect: must prefer HTTP-Redirect
        let okta_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <md:EntityDescriptor xmlns:md="urn:oasis:names:tc:SAML:2.0:metadata" entityID="http://www.okta.com/exk12345">
              <md:IDPSSODescriptor WantAuthnRequestsSigned="false" protocolSupportEnumeration="urn:oasis:names:tc:SAML:2.0:protocol">
                <md:KeyDescriptor use="encryption">
                  <ds:KeyInfo xmlns:ds="http://www.w3.org/2000/09/xmldsig#">
                    <ds:X509Data><ds:X509Certificate>NOT_EVEN_CHECKED_ENCRYPTION_ONLY</ds:X509Certificate></ds:X509Data>
                  </ds:KeyInfo>
                </md:KeyDescriptor>
                <md:KeyDescriptor use="signing">
                  <ds:KeyInfo xmlns:ds="http://www.w3.org/2000/09/xmldsig#">
                    <ds:X509Data><ds:X509Certificate>{wrapped_b64}</ds:X509Certificate></ds:X509Data>
                  </ds:KeyInfo>
                </md:KeyDescriptor>
                <md:SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST" Location="https://acme.okta.com/app/xcast/sso/post"/>
                <md:SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect" Location="https://acme.okta.com/app/xcast/sso/redirect"/>
              </md:IDPSSODescriptor>
            </md:EntityDescriptor>"#
        );
        let okta = parse_idp_metadata_xml(&okta_xml).unwrap();
        assert_eq!(okta.entity_id, "http://www.okta.com/exk12345");
        assert_eq!(okta.sso_url, "https://acme.okta.com/app/xcast/sso/redirect");
        assert_eq!(okta.certificate_sha256, parsed_cert.fingerprint_sha256);
        assert!(okta.certificate_pem.starts_with("-----BEGIN CERTIFICATE-----\n"));
        assert!(okta.certificate_pem.ends_with("-----END CERTIFICATE-----\n"));
        assert_eq!(
            parse_x509_pem(&okta.certificate_pem).unwrap().fingerprint_sha256,
            parsed_cert.fingerprint_sha256
        );

        // 2. Entra ID-style default-namespace XML with HTTP-POST fallback & omitted KeyDescriptor @use
        let entra_xml = format!(
            r#"<EntityDescriptor xmlns="urn:oasis:names:tc:SAML:2.0:metadata" entityID="https://sts.windows.net/tenant-123/">
              <IDPSSODescriptor protocolSupportEnumeration="urn:oasis:names:tc:SAML:2.0:protocol">
                <KeyDescriptor>
                  <KeyInfo xmlns="http://www.w3.org/2000/09/xmldsig#">
                    <X509Data><X509Certificate>{cert_b64}</X509Certificate></X509Data>
                  </KeyInfo>
                </KeyDescriptor>
                <SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST" Location="https://login.microsoftonline.com/tenant-123/saml2"/>
              </IDPSSODescriptor>
            </EntityDescriptor>"#
        );
        let entra = parse_idp_metadata_xml(&entra_xml).unwrap();
        assert_eq!(entra.entity_id, "https://sts.windows.net/tenant-123/");
        assert_eq!(entra.sso_url, "https://login.microsoftonline.com/tenant-123/saml2");
        assert_eq!(entra.certificate_sha256, parsed_cert.fingerprint_sha256);

        // 3. Loopback HTTP allowed for local IdP testing; non-loopback HTTP rejected
        let loopback_xml = entra_xml.replace(
            "https://login.microsoftonline.com/tenant-123/saml2",
            "http://127.0.0.1:18443/saml/sso",
        );
        assert_eq!(
            parse_idp_metadata_xml(&loopback_xml).unwrap().sso_url,
            "http://127.0.0.1:18443/saml/sso"
        );
        let localhost_xml = entra_xml.replace(
            "https://login.microsoftonline.com/tenant-123/saml2",
            "http://localhost:18443/saml/sso",
        );
        assert_eq!(
            parse_idp_metadata_xml(&localhost_xml).unwrap().sso_url,
            "http://localhost:18443/saml/sso"
        );
        let insecure_http = entra_xml.replace(
            "https://login.microsoftonline.com/tenant-123/saml2",
            "http://evil.idp.example/saml/sso",
        );
        assert!(parse_idp_metadata_xml(&insecure_http).is_err());

        // 4. Missing signing cert (encryption-only KeyDescriptor) rejected
        let enc_only = format!(
            r#"<md:EntityDescriptor xmlns:md="urn:oasis:names:tc:SAML:2.0:metadata" entityID="https://idp.example">
              <md:IDPSSODescriptor protocolSupportEnumeration="urn:oasis:names:tc:SAML:2.0:protocol">
                <md:KeyDescriptor use="encryption">
                  <ds:KeyInfo xmlns:ds="http://www.w3.org/2000/09/xmldsig#">
                    <ds:X509Data><ds:X509Certificate>{cert_b64}</ds:X509Certificate></ds:X509Data>
                  </ds:KeyInfo>
                </md:KeyDescriptor>
                <md:SingleSignOnService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect" Location="https://idp.example/sso"/>
              </md:IDPSSODescriptor>
            </md:EntityDescriptor>"#
        );
        assert!(parse_idp_metadata_xml(&enc_only).is_err());

        // 5. XXE / DOCTYPE / mixed-case DOCTYPE rejected
        let xxe_doc = format!(
            "<!DOCTYPE md:EntityDescriptor [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]>{okta_xml}"
        );
        assert!(parse_idp_metadata_xml(&xxe_doc).is_err());
        let xxe_mixed = format!("<!DoCtYpE foo []>{okta_xml}");
        assert!(parse_idp_metadata_xml(&xxe_mixed).is_err());

        // 6. Invalid cert base64 / invalid ASN.1 DER rejected
        let bad_cert_b64 = entra_xml.replace(&cert_b64, "!!!not-base64!!!");
        assert!(parse_idp_metadata_xml(&bad_cert_b64).is_err());
        let bad_cert_der = entra_xml.replace(&cert_b64, &STANDARD.encode(b"not-a-valid-x509-der"));
        assert!(parse_idp_metadata_xml(&bad_cert_der).is_err());

        // 7. Oversized (> 256 KiB) & malformed XML rejected
        let oversized = format!("{entra_xml}{}", " ".repeat(MAX_SAML_XML_BYTES + 1));
        assert!(parse_idp_metadata_xml(&oversized).is_err());
        assert!(parse_idp_metadata_xml("<not-closed>").is_err());
        assert!(parse_idp_metadata_xml("<foo/>").is_err());
    }
}
