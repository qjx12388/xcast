#!/bin/bash
# Create or verify a local self-signed Code Signing identity so local rebuilds preserve TCC permissions.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/setup-local-codesign.sh [--name <NAME>] [--check] [--help]

Create or verify a local self-signed Code Signing certificate in the macOS
login keychain so local rebuilds of XCast.app preserve TCC permissions.

Options:
  --name <NAME>  Certificate common name (default: XCast Local Dev)
  --check        Check keychain status without modifying anything
  -h, --help     Show this help message
EOF
}

identity_name="${XCAST_LOCAL_CODESIGN_IDENTITY:-XCast Local Dev}"
check_only=false

while [[ $# -gt 0 ]]; do
  case "$1" in
    --name)
      if [[ $# -lt 2 ]]; then
        echo 'Missing value for --name' >&2
        usage >&2
        exit 2
      fi
      identity_name="$2"
      shift 2
      ;;
    --check)
      check_only=true
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ "$(uname -s)" != Darwin ]]; then
  echo 'Local code-signing setup requires macOS.' >&2
  exit 1
fi

if [[ -z "$identity_name" || "$identity_name" == "-" ]]; then
  echo 'Code-signing identity name must not be empty or "-".' >&2
  exit 1
fi

if [[ "$identity_name" == *\"* || "$identity_name" == *#* || "$identity_name" =~ [[:cntrl:]] ]]; then
  echo 'Code-signing identity name must not contain quotes, "#", or control characters.' >&2
  exit 1
fi

if [[ "$identity_name" =~ ^[[:space:]] || "$identity_name" =~ [[:space:]]$ ]]; then
  echo 'Code-signing identity name must not have leading or trailing whitespace.' >&2
  exit 1
fi

lower_name="$(printf '%s' "$identity_name" | /usr/bin/tr '[:upper:]' '[:lower:]')"
case "$lower_name" in
  'developer id application:'*|'apple distribution:'*|'apple development:'*)
    echo "Refusing reserved Apple identity prefix in local identity name: $identity_name" >&2
    exit 1
    ;;
esac

login_keychain="$(/usr/bin/security default-keychain -d user | /usr/bin/tr -d '"' | /usr/bin/sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"
if [[ -z "$login_keychain" || ! -f "$login_keychain" ]]; then
  echo "Could not locate user login keychain: ${login_keychain:-<empty>}" >&2
  exit 1
fi

match_codesign_hashes() {
  local target="$1"
  MATCH_SUFFIX=" \"$target\"" /usr/bin/awk '
    BEGIN { s = ENVIRON["MATCH_SUFFIX"]; slen = length(s) }
    toupper($2) ~ /^[0-9A-F]+$/ && length($2) == 40 && length($0) >= slen && substr($0, length($0) - slen + 1) == s { print $2 }
  '
}

count_nonempty_lines() {
  /usr/bin/awk 'NF { c++ } END { print c + 0 }'
}

identities="$(/usr/bin/security find-identity -v -p codesigning 2>/dev/null || true)"
matched_hashes="$(printf '%s\n' "$identities" | match_codesign_hashes "$identity_name")"
match_count="$(printf '%s\n' "$matched_hashes" | count_nonempty_lines)"

if [[ "$match_count" -eq 1 ]]; then
  printf 'Valid local code-signing identity already present: %s (%s)\n' "$identity_name" "$matched_hashes"
  exit 0
elif [[ "$match_count" -gt 1 ]]; then
  echo "Multiple valid code-signing identities match \"$identity_name\"; remove duplicates in Keychain Access." >&2
  exit 1
fi

cert_exists=false
if /usr/bin/security find-certificate -c "$identity_name" "$login_keychain" >/dev/null 2>&1; then
  cert_exists=true
fi

if $check_only; then
  if $cert_exists; then
    printf 'Code-signing certificate "%s" exists in %s, but is not yet trusted for Code Signing.\n' "$identity_name" "$login_keychain" >&2
  else
    printf 'Local code-signing identity "%s" not found in keychain.\n' "$identity_name" >&2
  fi
  exit 1
fi

umask 077
tmp_dir="$(mktemp -d "${TMPDIR:-/tmp}/xcast-codesign.XXXXXX")"
trap 'rm -rf "$tmp_dir"' EXIT

if $cert_exists; then
  echo "Found existing certificate for \"$identity_name\" in $login_keychain; exporting for trust configuration..."
  /usr/bin/security find-certificate -c "$identity_name" -p "$login_keychain" > "$tmp_dir/cert.pem"
else
  cat > "$tmp_dir/openssl.cnf" <<EOF
[req]
distinguished_name = dn
x509_extensions = v3_codesign
prompt = no

[dn]
CN = $identity_name

[v3_codesign]
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
subjectKeyIdentifier = hash
EOF

  /usr/bin/openssl req -x509 -newkey rsa:3072 -nodes -sha256 -days 3650 \
    -config "$tmp_dir/openssl.cnf" -keyout "$tmp_dir/key.pem" -out "$tmp_dir/cert.pem" 2>/dev/null

  p12_pass="$(/usr/bin/openssl rand -hex 24)"
  printf '%s\n' "$p12_pass" > "$tmp_dir/pass.txt"
  /usr/bin/openssl pkcs12 -export \
    -inkey "$tmp_dir/key.pem" -in "$tmp_dir/cert.pem" \
    -out "$tmp_dir/identity.p12" -name "$identity_name" -passout "file:$tmp_dir/pass.txt"

  /usr/bin/security import "$tmp_dir/identity.p12" -k "$login_keychain" -P "$p12_pass" \
    -T /usr/bin/codesign -T /usr/bin/security
fi

if ! /usr/bin/security add-trusted-cert -p codeSign -k "$login_keychain" "$tmp_dir/cert.pem"; then
  cat >&2 <<EOF
Could not automatically trust "$identity_name" for Code Signing in $login_keychain.
To finish setup manually:
  1. Open Keychain Access -> login keychain -> My Certificates
  2. Double-click "$identity_name" -> expand Trust
  3. Set Code Signing to Always Trust and close the window to save
EOF
  exit 1
fi

identities="$(/usr/bin/security find-identity -v -p codesigning 2>/dev/null || true)"
matched_hashes="$(printf '%s\n' "$identities" | match_codesign_hashes "$identity_name")"
match_count="$(printf '%s\n' "$matched_hashes" | count_nonempty_lines)"

if [[ "$match_count" -ne 1 ]]; then
  echo "Certificate exists in $login_keychain, but is not yet listed as a unique valid code-signing identity for \"$identity_name\"." >&2
  exit 1
fi

printf 'Local code-signing identity ready: %s (%s)\n' "$identity_name" "$matched_hashes"
printf 'Next: scripts/bundle-macos.sh --release --standalone --runtime-shaders\n'
