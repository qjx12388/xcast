import Foundation

public struct MobileMCPTool: Sendable, Equatable, Identifiable {
    public var id: String { name }
    public let name: String
    public let description: String

    public init(name: String, description: String) {
        self.name = name
        self.description = description
    }
}

public enum XCastMobileLiveClientError: Error, Sendable, Equatable, LocalizedError {
    case invalidEndpointURL(String)
    case responseTooLarge
    case protocolError(String)
    case httpError(Int, String)

    public var errorDescription: String? {
        switch self {
        case let .invalidEndpointURL(msg): return msg
        case .responseTooLarge: return "Remote response exceeded 2 MiB safety limit."
        case let .protocolError(msg): return msg
        case let .httpError(status, msg): return "Remote server returned HTTP \(status): \(msg)"
        }
    }
}

private func validateRemoteServiceURL(_ raw: String, label: String) throws -> URL {
    let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty,
          let components = URLComponents(string: trimmed),
          let scheme = components.scheme?.lowercased(),
          let host = components.host?.lowercased(),
          !host.isEmpty else {
        throw XCastMobileLiveClientError.invalidEndpointURL("\(label) URL is invalid")
    }
    let isLoopback = host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "[::1]"
    guard scheme == "https" || (scheme == "http" && isLoopback) else {
        throw XCastMobileLiveClientError.invalidEndpointURL("\(label) requires HTTPS (or loopback HTTP for testing)")
    }
    guard components.user == nil, components.password == nil, components.fragment == nil else {
        throw XCastMobileLiveClientError.invalidEndpointURL("\(label) URL must not contain credentials or fragments")
    }
    guard let url = components.url else {
        throw XCastMobileLiveClientError.invalidEndpointURL("\(label) URL is invalid")
    }
    return url
}

private func parseJSONOrSSEResult(_ data: Data) throws -> [String: Any] {
    if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
        return obj
    }
    let text = String(decoding: data, as: UTF8.self)
    var lastObj: [String: Any]?
    for rawLine in text.split(whereSeparator: \.isNewline) {
        let line = rawLine.trimmingCharacters(in: .whitespaces)
        guard line.hasPrefix("data:") else { continue }
        let payload = line.dropFirst(5).trimmingCharacters(in: .whitespaces)
        if payload == "[DONE]" || payload.isEmpty { continue }
        if let pData = payload.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: pData) as? [String: Any] {
            lastObj = obj
        }
    }
    if let lastObj {
        return lastObj
    }
    throw XCastMobileLiveClientError.protocolError("Expected JSON or SSE JSON payload")
}

private func remoteErrorMessage(_ data: Data) -> String? {
    if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
        if let err = obj["error"] as? String { return err }
        if let errObj = obj["error"] as? [String: Any], let msg = errObj["message"] as? String { return msg }
        if let msg = obj["message"] as? String { return msg }
    }
    return nil
}

public actor XCastRemoteMCPClient {
    private static let maxResponseBytes = 2 * 1024 * 1024
    private let transport: any XCastHTTPTransport
    private var nextRequestID = 1

    public init(transport: any XCastHTTPTransport = URLSessionTransport()) {
        self.transport = transport
    }

    public func initialize(serverURL: String, bearerToken: String? = nil) async throws -> String {
        let result = try await rpc(
            serverURL: serverURL,
            method: "initialize",
            params: [
                "protocolVersion": "2025-03-26",
                "capabilities": [String: Any](),
                "clientInfo": ["name": "XCastMobile", "version": "0.1.0"],
            ],
            bearerToken: bearerToken
        )
        let serverInfo = result["serverInfo"] as? [String: Any]
        return (serverInfo?["name"] as? String) ?? "Remote MCP"
    }

    public func listTools(serverURL: String, bearerToken: String? = nil) async throws -> [MobileMCPTool] {
        let result = try await rpc(
            serverURL: serverURL,
            method: "tools/list",
            params: [String: Any](),
            bearerToken: bearerToken
        )
        guard let rawTools = result["tools"] as? [[String: Any]] else {
            return []
        }
        return rawTools.compactMap { item in
            guard let name = item["name"] as? String, !name.isEmpty else { return nil }
            let desc = (item["description"] as? String) ?? ""
            return MobileMCPTool(name: name, description: desc)
        }
    }

    public func callTool(
        serverURL: String,
        name: String,
        arguments: [String: String] = [:],
        bearerToken: String? = nil
    ) async throws -> String {
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanName.isEmpty else {
            throw XCastMobileLiveClientError.protocolError("MCP tool name required")
        }
        let result = try await rpc(
            serverURL: serverURL,
            method: "tools/call",
            params: [
                "name": cleanName,
                "arguments": arguments,
            ],
            bearerToken: bearerToken
        )
        if let content = result["content"] as? [[String: Any]] {
            let texts = content.compactMap { part in
                (part["type"] as? String) == "text" ? (part["text"] as? String) : nil
            }
            if !texts.isEmpty {
                return texts.joined(separator: "\n")
            }
        }
        let raw = try JSONSerialization.data(withJSONObject: result, options: [.sortedKeys])
        return String(decoding: raw, as: UTF8.self)
    }

    private func rpc(
        serverURL: String,
        method: String,
        params: [String: Any],
        bearerToken: String?
    ) async throws -> [String: Any] {
        let url = try validateRemoteServiceURL(serverURL, label: "Remote MCP")
        let reqID = nextRequestID
        nextRequestID += 1
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json, text/event-stream", forHTTPHeaderField: "Accept")
        if let tok = bearerToken?.trimmingCharacters(in: .whitespacesAndNewlines), !tok.isEmpty {
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
        }
        req.httpBody = try JSONSerialization.data(withJSONObject: [
            "jsonrpc": "2.0",
            "id": reqID,
            "method": method,
            "params": params,
        ])
        let (data, http) = try await transport.send(req)
        guard data.count <= Self.maxResponseBytes else {
            throw XCastMobileLiveClientError.responseTooLarge
        }
        guard (200..<300).contains(http.statusCode) else {
            throw XCastMobileLiveClientError.httpError(http.statusCode, remoteErrorMessage(data) ?? "MCP request failed")
        }
        let payload = try parseJSONOrSSEResult(data)
        if let err = payload["error"] as? [String: Any] {
            throw XCastMobileLiveClientError.protocolError((err["message"] as? String) ?? "MCP JSON-RPC error")
        }
        return (payload["result"] as? [String: Any]) ?? [:]
    }
}

public actor XCastMobileAIClient {
    private static let maxResponseBytes = 2 * 1024 * 1024
    private let transport: any XCastHTTPTransport

    public init(transport: any XCastHTTPTransport = URLSessionTransport()) {
        self.transport = transport
    }

    public func sendBYOKChat(
        endpointURL: String,
        apiKey: String?,
        model: String,
        prompt: String,
        systemPrompt: String? = nil,
        history: [MobileAIMessage] = []
    ) async throws -> String {
        let baseURL = try validateRemoteServiceURL(endpointURL, label: "AI Endpoint")
        let trimmedPath = baseURL.path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let targetURL: URL
        if trimmedPath.hasSuffix("chat/completions") {
            targetURL = baseURL
        } else if trimmedPath.isEmpty {
            targetURL = baseURL.appendingPathComponent("v1/chat/completions")
        } else if trimmedPath == "v1" {
            targetURL = baseURL.appendingPathComponent("chat/completions")
        } else {
            targetURL = baseURL.appendingPathComponent("v1/chat/completions")
        }

        let cleanModel = model.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanPrompt = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanModel.isEmpty, !cleanPrompt.isEmpty else {
            throw XCastMobileLiveClientError.protocolError("Model and prompt are required")
        }

        var messages: [[String: String]] = []
        if let sys = systemPrompt?.trimmingCharacters(in: .whitespacesAndNewlines), !sys.isEmpty {
            messages.append(["role": "system", "content": sys])
        }
        for prior in history.suffix(XCastMobileConstants.maxMessagesPerAIConversation) {
            let trimmed = prior.content.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { continue }
            messages.append(["role": prior.role.rawValue, "content": trimmed])
        }
        messages.append(["role": "user", "content": cleanPrompt])

        var req = URLRequest(url: targetURL)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        if let key = apiKey?.trimmingCharacters(in: .whitespacesAndNewlines), !key.isEmpty {
            req.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization")
        }
        req.httpBody = try JSONSerialization.data(withJSONObject: [
            "model": cleanModel,
            "messages": messages,
            "stream": false,
        ])
        let (data, http) = try await transport.send(req)
        guard data.count <= Self.maxResponseBytes else {
            throw XCastMobileLiveClientError.responseTooLarge
        }
        guard (200..<300).contains(http.statusCode) else {
            throw XCastMobileLiveClientError.httpError(http.statusCode, remoteErrorMessage(data) ?? "AI request failed")
        }
        return try extractChatCompletionText(data)
    }

    public func sendHostedTeamChat(
        serverOrigin: String,
        sessionToken: String,
        teamID: String,
        model: String? = nil,
        prompt: String,
        history: [MobileAIMessage] = []
    ) async throws -> String {
        let origin = try XCastSyncClient.validateOriginURL(serverOrigin)
        guard let teamUUID = UUID(uuidString: teamID.trimmingCharacters(in: .whitespacesAndNewlines)) else {
            throw XCastMobileLiveClientError.protocolError("Team ID must be a valid UUID")
        }
        let cleanPrompt = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanPrompt.isEmpty else {
            throw XCastMobileLiveClientError.protocolError("Prompt is required")
        }
        let url = origin.appendingPathComponent("v1/teams/\(teamUUID.uuidString.lowercased())/ai/chat")
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("Bearer \(sessionToken)", forHTTPHeaderField: "Authorization")
        req.setValue(UUID().uuidString.lowercased(), forHTTPHeaderField: "Idempotency-Key")
        var messages: [[String: String]] = []
        for prior in history.suffix(XCastMobileConstants.maxMessagesPerAIConversation) {
            let trimmed = prior.content.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { continue }
            messages.append(["role": prior.role.rawValue, "content": trimmed])
        }
        messages.append(["role": "user", "content": cleanPrompt])
        var payload: [String: Any] = [
            "messages": messages,
            "stream": true,
        ]
        if let m = model?.trimmingCharacters(in: .whitespacesAndNewlines), !m.isEmpty {
            payload["model"] = m
        }
        req.httpBody = try JSONSerialization.data(withJSONObject: payload)
        let (data, http) = try await transport.send(req)
        guard data.count <= Self.maxResponseBytes else {
            throw XCastMobileLiveClientError.responseTooLarge
        }
        guard (200..<300).contains(http.statusCode) else {
            throw XCastMobileLiveClientError.httpError(http.statusCode, remoteErrorMessage(data) ?? "Hosted AI request failed")
        }
        return try extractChatCompletionText(data)
    }

    private func extractChatCompletionText(_ data: Data) throws -> String {
        if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            if let choices = obj["choices"] as? [[String: Any]], let first = choices.first {
                if let msg = first["message"] as? [String: Any], let content = msg["content"] as? String {
                    return content
                }
                if let delta = first["delta"] as? [String: Any], let content = delta["content"] as? String {
                    return content
                }
            }
        }
        let raw = String(decoding: data, as: UTF8.self)
        var assembled = ""
        for rawLine in raw.split(whereSeparator: \.isNewline) {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            guard line.hasPrefix("data:") else { continue }
            let payload = line.dropFirst(5).trimmingCharacters(in: .whitespaces)
            if payload == "[DONE]" || payload.isEmpty { continue }
            guard let pData = payload.data(using: .utf8),
                  let obj = try? JSONSerialization.jsonObject(with: pData) as? [String: Any],
                  let choices = obj["choices"] as? [[String: Any]],
                  let first = choices.first else {
                continue
            }
            if let delta = first["delta"] as? [String: Any], let chunk = delta["content"] as? String {
                assembled += chunk
            } else if let msg = first["message"] as? [String: Any], let content = msg["content"] as? String {
                assembled += content
            }
        }
        guard !assembled.isEmpty else {
            throw XCastMobileLiveClientError.protocolError("AI server returned empty completion")
        }
        return assembled
    }
}
