import CryptoKit
import Foundation

public struct XCastSyncEnvelope: Sendable, Codable, Equatable {
    public let v: Int
    public let keyID: String
    public let nonce: String
    public let ciphertext: String

    enum CodingKeys: String, CodingKey {
        case v
        case keyID = "key_id"
        case nonce
        case ciphertext
    }

    public init(v: Int, keyID: String, nonce: String, ciphertext: String) {
        self.v = v
        self.keyID = keyID
        self.nonce = nonce
        self.ciphertext = ciphertext
    }
}

public enum XCastSyncCryptoError: Error, Sendable, Equatable {
    case invalidKeyLength
    case invalidBase64
    case envelopeMismatch
    case authenticationFailed
    case invalidVerifier
}

/// Byte-for-byte interoperable implementation of `crates/xcast-desktop/src/crypto.rs`.
public struct XCastSyncKey: Sendable, Equatable {
    public let rawKey: Data

    public init(rawKey: Data) throws {
        guard rawKey.count == 32 else {
            throw XCastSyncCryptoError.invalidKeyLength
        }
        self.rawKey = rawKey
    }

    public static func generate() throws -> XCastSyncKey {
        var bytes = [UInt8](repeating: 0, count: 32)
        for idx in bytes.indices {
            bytes[idx] = UInt8.random(in: UInt8.min ... UInt8.max)
        }
        return try XCastSyncKey(rawKey: Data(bytes))
    }

    public static func parse(base64Encoded: String) throws -> XCastSyncKey {
        guard let decoded = Data(base64Encoded: base64Encoded.trimmingCharacters(in: .whitespacesAndNewlines)) else {
            throw XCastSyncCryptoError.invalidBase64
        }
        return try XCastSyncKey(rawKey: decoded)
    }

    public func exportBase64() -> String {
        rawKey.base64EncodedString()
    }

    public var keyID: String {
        Self.hexLowercase(Data(SHA256.hash(data: rawKey)))
    }

    public func remoteID(account: String, collection: String, localID: String) throws -> String {
        let secret = derivedKey(domain: "xcast-sync-id-v1")
        let context = Self.encodeJSONStringArray([account, collection, localID])
        let mac = HMAC<SHA256>.authenticationCode(for: context, using: secret)
        return "enc:\(Self.hexLowercase(Data(mac)))"
    }

    public func seal(
        account: String,
        collection: String,
        itemID: String,
        deleted: Bool,
        plaintext: Data
    ) throws -> XCastSyncEnvelope {
        let contentKey = derivedKey(domain: "xcast-sync-content-v1")
        let aad = Self.encodeSyncAAD(account: account, collection: collection, itemID: itemID, deleted: deleted)
        let nonce = ChaChaPoly.Nonce()
        let sealed = try ChaChaPoly.seal(plaintext, using: contentKey, nonce: nonce, authenticating: aad)
        let combinedCiphertextAndTag = sealed.ciphertext + sealed.tag
        return XCastSyncEnvelope(
            v: 1,
            keyID: keyID,
            nonce: Data(nonce).base64EncodedString(),
            ciphertext: combinedCiphertextAndTag.base64EncodedString()
        )
    }

    public func open(
        account: String,
        collection: String,
        itemID: String,
        deleted: Bool,
        envelope: XCastSyncEnvelope
    ) throws -> Data {
        guard envelope.v == 1, envelope.keyID == keyID else {
            throw XCastSyncCryptoError.envelopeMismatch
        }
        guard let nonceBytes = Data(base64Encoded: envelope.nonce),
              nonceBytes.count == 12,
              let cipherWithTag = Data(base64Encoded: envelope.ciphertext),
              cipherWithTag.count >= 16 else {
            throw XCastSyncCryptoError.authenticationFailed
        }
        let nonce = try ChaChaPoly.Nonce(data: nonceBytes)
        let splitIndex = cipherWithTag.count - 16
        let ciphertext = cipherWithTag.prefix(splitIndex)
        let tag = cipherWithTag.suffix(16)
        let box = try ChaChaPoly.SealedBox(nonce: nonce, ciphertext: ciphertext, tag: tag)
        let contentKey = derivedKey(domain: "xcast-sync-content-v1")
        let aad = Self.encodeSyncAAD(account: account, collection: collection, itemID: itemID, deleted: deleted)
        do {
            return try ChaChaPoly.open(box, using: contentKey, authenticating: aad)
        } catch {
            throw XCastSyncCryptoError.authenticationFailed
        }
    }

    public func makeVerifier(account: String) throws -> XCastSyncEnvelope {
        let marker = Data("\"xcast-private-sync-key-v1\"".utf8)
        return try seal(account: account, collection: "key-check", itemID: "check", deleted: false, plaintext: marker)
    }

    public func verify(account: String, verifier: XCastSyncEnvelope) throws {
        let opened = try open(account: account, collection: "key-check", itemID: "check", deleted: false, envelope: verifier)
        guard String(data: opened, encoding: .utf8) == "\"xcast-private-sync-key-v1\"" else {
            throw XCastSyncCryptoError.invalidVerifier
        }
    }

    private func derivedKey(domain: String) -> SymmetricKey {
        let root = SymmetricKey(data: rawKey)
        let derived = HMAC<SHA256>.authenticationCode(for: Data(domain.utf8), using: root)
        return SymmetricKey(data: Data(derived))
    }

    private static func hexLowercase(_ data: Data) -> String {
        data.map { String(format: "%02x", $0) }.joined()
    }

    private static func escapeJSONString(_ value: String) -> String {
        var out = "\""
        for scalar in value.unicodeScalars {
            switch scalar.value {
            case 0x22: out.append("\\\"")
            case 0x5C: out.append("\\\\")
            case 0x08: out.append("\\b")
            case 0x0C: out.append("\\f")
            case 0x0A: out.append("\\n")
            case 0x0D: out.append("\\r")
            case 0x09: out.append("\\t")
            case 0x00 ... 0x1F:
                out.append(String(format: "\\u%04x", scalar.value))
            default:
                out.unicodeScalars.append(scalar)
            }
        }
        out.append("\"")
        return out
    }

    private static func encodeJSONStringArray(_ values: [String]) -> Data {
        let joined = values.map(escapeJSONString).joined(separator: ",")
        return Data("[\(joined)]".utf8)
    }

    private static func encodeSyncAAD(
        account: String,
        collection: String,
        itemID: String,
        deleted: Bool
    ) -> Data {
        let raw = "[\(escapeJSONString("xcast-sync-v1")),\(escapeJSONString(account)),\(escapeJSONString(collection)),\(escapeJSONString(itemID)),\(deleted ? "true" : "false")]"
        return Data(raw.utf8)
    }
}
