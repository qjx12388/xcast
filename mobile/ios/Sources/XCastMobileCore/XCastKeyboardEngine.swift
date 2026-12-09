import Foundation

public struct KeyboardContext: Sendable, Codable, Equatable {
    public let isSecureField: Bool
    public let hasFullAccess: Bool
    public let locale: String

    public init(isSecureField: Bool, hasFullAccess: Bool, locale: String = "en-US") {
        self.isSecureField = isSecureField
        self.hasFullAccess = hasFullAccess
        self.locale = locale
    }
}

public struct KeyboardSurfacePolicy: Sendable, Equatable {
    public let allowTyping: Bool
    public let allowSwipe: Bool
    public let allowSuggestions: Bool
    public let allowSnippets: Bool
    public let allowQuicklinks: Bool
    public let allowEmoji: Bool
    public let allowCalculator: Bool
    public let allowAIHandoff: Bool
    public let allowDictationHandoff: Bool
    public let allowGIFSearch: Bool
    public let allowLearning: Bool

    public static func forContext(_ ctx: KeyboardContext) -> KeyboardSurfacePolicy {
        if ctx.isSecureField {
            return KeyboardSurfacePolicy(
                allowTyping: true,
                allowSwipe: false,
                allowSuggestions: false,
                allowSnippets: false,
                allowQuicklinks: false,
                allowEmoji: false,
                allowCalculator: false,
                allowAIHandoff: false,
                allowDictationHandoff: false,
                allowGIFSearch: false,
                allowLearning: false
            )
        }
        if !ctx.hasFullAccess {
            return KeyboardSurfacePolicy(
                allowTyping: true,
                allowSwipe: true,
                allowSuggestions: true,
                allowSnippets: true,
                allowQuicklinks: true,
                allowEmoji: true,
                allowCalculator: true,
                allowAIHandoff: false,
                allowDictationHandoff: false,
                allowGIFSearch: false,
                allowLearning: true
            )
        }
        return KeyboardSurfacePolicy(
            allowTyping: true,
            allowSwipe: true,
            allowSuggestions: true,
            allowSnippets: true,
            allowQuicklinks: true,
            allowEmoji: true,
            allowCalculator: true,
            allowAIHandoff: true,
            allowDictationHandoff: true,
            allowGIFSearch: true,
            allowLearning: true
        )
    }
}

public enum KeyboardCalculatorKey: String, Sendable, Equatable {
    case digit0 = "0"
    case digit1 = "1"
    case digit2 = "2"
    case digit3 = "3"
    case digit4 = "4"
    case digit5 = "5"
    case digit6 = "6"
    case digit7 = "7"
    case digit8 = "8"
    case digit9 = "9"
    case decimal = "."
    case add = "+"
    case subtract = "-"
    case multiply = "*"
    case divide = "/"
    case percent = "%"
    case power = "^"
    case openParen = "("
    case closeParen = ")"
    case sin = "sin("
    case cos = "cos("
    case tan = "tan("
    case sqrt = "sqrt("
    case ln = "ln("
    case log = "log("
    case pi = "pi"
    case euler = "e"
    case backspace
    case clear
    case equals
}

public struct KeyboardCalculatorState: Sendable, Equatable {
    public static let maxExpressionLength = 128

    public private(set) var expression: String = ""
    public var scientificMode: Bool = false
    public private(set) var lastResult: String?
    public private(set) var errorMessage: String?

    public init(expression: String = "", scientificMode: Bool = false) {
        self.expression = String(expression.prefix(Self.maxExpressionLength))
        self.scientificMode = scientificMode
    }

    public mutating func toggleScientificMode() {
        scientificMode.toggle()
    }

    public mutating func resetForSecureField() {
        expression = ""
        scientificMode = false
        lastResult = nil
        errorMessage = nil
    }

    /// Evaluates the current expression strictly offline via `XCastMobileCalculator`.
    public var livePreviewResult: String? {
        guard let normalized = normalizedExpressionForEvaluation() else { return nil }
        return XCastMobileCalculator.evaluate("=\(normalized)")?.result
    }

    public var displayExpression: String {
        expression.isEmpty ? "0" : expression
            .replacingOccurrences(of: "*", with: "×")
            .replacingOccurrences(of: "/", with: "÷")
            .replacingOccurrences(of: "pi", with: "π")
    }

    public mutating func press(_ key: KeyboardCalculatorKey) {
        errorMessage = nil
        switch key {
        case .clear:
            expression = ""
            lastResult = nil
            errorMessage = nil
            return
        case .backspace:
            removeLastToken()
            return
        case .equals:
            _ = evaluateAndCommit()
            return
        case .digit0, .digit1, .digit2, .digit3, .digit4,
             .digit5, .digit6, .digit7, .digit8, .digit9:
            let prefix = needsImplicitMultiplyBeforeOperand() ? "*" : ""
            appendIfFits("\(prefix)\(key.rawValue)")
        case .decimal:
            guard !currentNumberContainsDecimal() else { return }
            let prefix: String
            if needsImplicitMultiplyBeforeOperand() {
                prefix = "*0"
            } else if expression.isEmpty || endsWithOperatorOrOpenParen() {
                prefix = "0"
            } else {
                prefix = ""
            }
            appendIfFits("\(prefix).")
        case .add, .multiply, .divide, .percent, .power:
            guard !expression.isEmpty, !expression.hasSuffix("(") else { return }
            replaceTrailingBinaryOperatorOrAppend(key.rawValue)
        case .subtract:
            if expression.isEmpty || expression.hasSuffix("(") {
                appendIfFits("-")
            } else if let last = expression.last, "+-".contains(last) {
                if expression.count > 1 || last == "+" {
                    expression.removeLast()
                    appendIfFits("-")
                }
            } else {
                appendIfFits("-")
            }
        case .openParen:
            let prefix = needsImplicitMultiplyBeforeGroupOrFunc() ? "*" : ""
            appendIfFits("\(prefix)(")
        case .closeParen:
            guard unclosedParenCount() > 0, !expression.isEmpty, !endsWithOperatorOrOpenParen() else {
                return
            }
            appendIfFits(")")
        case .sin, .cos, .tan, .sqrt, .ln, .log:
            let prefix = needsImplicitMultiplyBeforeGroupOrFunc() ? "*" : ""
            appendIfFits("\(prefix)\(key.rawValue)")
        case .pi, .euler:
            let prefix = needsImplicitMultiplyBeforeGroupOrFunc() ? "*" : ""
            appendIfFits("\(prefix)\(key.rawValue)")
        }
    }

    @discardableResult
    public mutating func evaluateAndCommit() -> String? {
        guard !expression.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            lastResult = nil
            errorMessage = nil
            return nil
        }
        guard let result = livePreviewResult else {
            errorMessage = "Invalid expression"
            return nil
        }
        expression = result
        lastResult = result
        errorMessage = nil
        return result
    }

    /// Returns the formatted result safe to insert into the host text document, or `nil`
    /// whenever the active keyboard context disallows calculator insertion (e.g. `isSecureField == true`).
    public func textToInsert(context: KeyboardContext) -> String? {
        guard KeyboardSurfacePolicy.forContext(context).allowCalculator else {
            return nil
        }
        if let preview = livePreviewResult {
            return preview
        }
        if let last = lastResult, !last.isEmpty {
            return last
        }
        return nil
    }

    private mutating func appendIfFits(_ chunk: String) {
        guard expression.count + chunk.count <= Self.maxExpressionLength else { return }
        expression.append(contentsOf: chunk)
    }

    private mutating func removeLastToken() {
        for suffix in ["sqrt(", "sin(", "cos(", "tan(", "log(", "ln(", "pi"] {
            if expression.hasSuffix(suffix) {
                expression.removeLast(suffix.count)
                return
            }
        }
        if !expression.isEmpty {
            expression.removeLast()
        }
    }

    private mutating func replaceTrailingBinaryOperatorOrAppend(_ op: String) {
        while let last = expression.last, "+-*/%^".contains(last) {
            if expression.count == 1 && last == "-" {
                return
            }
            if expression.count >= 2 {
                let prevIdx = expression.index(expression.endIndex, offsetBy: -2)
                if expression[prevIdx] == "(" && last == "-" {
                    return
                }
            }
            expression.removeLast()
        }
        guard !expression.isEmpty, !expression.hasSuffix("(") else { return }
        appendIfFits(op)
    }

    private func endsWithOperatorOrOpenParen() -> Bool {
        guard let last = expression.last else { return false }
        return "+-*/%^(".contains(last)
    }

    private func endsWithConstant() -> Bool {
        expression.hasSuffix("pi") || expression.hasSuffix("e")
    }

    private func needsImplicitMultiplyBeforeOperand() -> Bool {
        expression.hasSuffix(")") || endsWithConstant()
    }

    private func needsImplicitMultiplyBeforeGroupOrFunc() -> Bool {
        guard let last = expression.last else { return false }
        return (last.isASCII && last.isNumber) || last == "." || last == ")" || endsWithConstant()
    }

    private func currentNumberContainsDecimal() -> Bool {
        for ch in expression.reversed() {
            if ch == "." { return true }
            if !(ch.isASCII && ch.isNumber) { return false }
        }
        return false
    }

    private func unclosedParenCount() -> Int {
        var balance = 0
        for ch in expression {
            if ch == "(" { balance += 1 }
            else if ch == ")" { balance = max(0, balance - 1) }
        }
        return balance
    }

    private func normalizedExpressionForEvaluation() -> String? {
        var candidate = expression.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !candidate.isEmpty else { return nil }
        while let last = candidate.last, "+-*/%^".contains(last) {
            candidate.removeLast()
        }
        guard !candidate.isEmpty else { return nil }
        var balance = 0
        for ch in candidate {
            if ch == "(" { balance += 1 }
            else if ch == ")" { balance -= 1 }
            if balance < 0 { return nil }
        }
        if balance > 0 {
            candidate.append(String(repeating: ")", count: balance))
        }
        return candidate
    }
}

public enum HandoffAction: String, Sendable, Codable, Equatable {
    case dictation
    case aiRewrite = "ai_rewrite"
    case openNote = "open_note"
    case insertQuicklink = "insert_quicklink"
}

public struct KeyboardHandoffRequest: Sendable, Equatable {
    public let action: HandoffAction
    public let text: String
    public let returnScheme: String?

    public init(action: HandoffAction, text: String, returnScheme: String? = nil) {
        self.action = action
        self.text = text
        self.returnScheme = returnScheme
    }
}

public enum HandoffError: Error, Sendable, Equatable {
    case blockedInSecureField
    case requiresFullAccess
    case textTooLarge
    case invalidReturnScheme
    case malformedURL
}

public enum KeyboardTextEngine {
    public static let defaultDictionary = [
        "hello", "help", "world", "work", "thanks", "tomorrow", "today",
        "xcast", "quicklink", "snippet", "swift", "notes", "summary",
    ]

    public static func suggestCompletions(
        prefix: String,
        dictionary: [String] = defaultDictionary,
        limit: Int = 5
    ) -> [String] {
        let needle = prefix.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !needle.isEmpty, limit > 0 else { return [] }
        var seen = Set<String>()
        var matches: [String] = []
        for word in dictionary {
            let lower = word.lowercased()
            if lower.hasPrefix(needle) && seen.insert(lower).inserted {
                matches.append(word)
            }
        }
        matches.sort { a, b in
            if a.count != b.count { return a.count < b.count }
            return a < b
        }
        return Array(matches.prefix(limit))
    }

    public static func decodeSwipe(
        keysPath: String,
        dictionary: [String] = defaultDictionary,
        limit: Int = 5
    ) -> [String] {
        let clean = String(keysPath.lowercased().filter { $0.isASCII && $0.isLetter })
        guard !clean.isEmpty, limit > 0 else { return [] }
        let collapsedPath = collapseRepeats(clean)
        guard let first = collapsedPath.first, let last = collapsedPath.last else { return [] }

        var scored: [(Int, String)] = []
        var seen = Set<String>()
        for word in dictionary {
            let lower = word.lowercased()
            guard !lower.isEmpty, seen.insert(lower).inserted else { continue }
            let collapsedWord = collapseRepeats(lower)
            guard collapsedWord.first == first, collapsedWord.last == last else { continue }
            if isOrderedSubsequence(word: collapsedWord, in: collapsedPath) {
                let diff = abs(collapsedPath.count - collapsedWord.count)
                scored.append((diff, word))
            }
        }
        scored.sort { a, b in
            if a.0 != b.0 { return a.0 < b.0 }
            return a.1 < b.1
        }
        return Array(scored.prefix(limit).map(\.1))
    }

    public static func expandSnippet(template: String, clipboardText: String = "") -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withFullDate]
        let today = formatter.string(from: Date())
        return template
            .replacingOccurrences(of: "{date}", with: today)
            .replacingOccurrences(of: "{uuid}", with: UUID().uuidString.lowercased())
            .replacingOccurrences(of: "{clipboard}", with: clipboardText)
    }

    public static func buildHandoffURL(context: KeyboardContext, request: KeyboardHandoffRequest) throws -> URL {
        let policy = KeyboardSurfacePolicy.forContext(context)
        if context.isSecureField {
            throw HandoffError.blockedInSecureField
        }
        switch request.action {
        case .dictation:
            guard policy.allowDictationHandoff else { throw HandoffError.requiresFullAccess }
        case .aiRewrite:
            guard policy.allowAIHandoff else { throw HandoffError.requiresFullAccess }
        case .openNote, .insertQuicklink:
            break
        }
        guard request.text.utf8.count <= 8_192, !request.text.contains("\0") else {
            throw HandoffError.textTooLarge
        }
        var items = [
            URLQueryItem(name: "action", value: request.action.rawValue),
            URLQueryItem(name: "text", value: request.text),
        ]
        if let scheme = request.returnScheme {
            let validated = try validateReturnScheme(scheme)
            items.append(URLQueryItem(name: "return_scheme", value: validated))
        }
        var components = URLComponents()
        components.scheme = XCastMobileConstants.handoffScheme
        components.host = "handoff"
        components.queryItems = items
        guard let url = components.url else {
            throw HandoffError.malformedURL
        }
        return url
    }

    public static func parseHandoffURL(_ url: URL) throws -> KeyboardHandoffRequest {
        guard url.scheme == XCastMobileConstants.handoffScheme,
              url.host == "handoff",
              let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let items = components.queryItems else {
            throw HandoffError.malformedURL
        }
        var action: HandoffAction?
        var text = ""
        var returnScheme: String?
        for item in items {
            switch item.name {
            case "action":
                guard let parsed = HandoffAction(rawValue: item.value ?? "") else {
                    throw HandoffError.malformedURL
                }
                action = parsed
            case "text":
                let val = item.value ?? ""
                guard val.utf8.count <= 8_192, !val.contains("\0") else {
                    throw HandoffError.textTooLarge
                }
                text = val
            case "return_scheme":
                returnScheme = try validateReturnScheme(item.value ?? "")
            default:
                throw HandoffError.malformedURL
            }
        }
        guard let resolvedAction = action else {
            throw HandoffError.malformedURL
        }
        return KeyboardHandoffRequest(action: resolvedAction, text: text, returnScheme: returnScheme)
    }

    private static func validateReturnScheme(_ raw: String) throws -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed.count <= 64 else {
            throw HandoffError.invalidReturnScheme
        }
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-.+"))
        guard trimmed.unicodeScalars.allSatisfy({ allowed.contains($0) }) else {
            throw HandoffError.invalidReturnScheme
        }
        let lower = trimmed.lowercased()
        guard !["javascript", "data", "file", "vbscript"].contains(lower) else {
            throw HandoffError.invalidReturnScheme
        }
        return trimmed
    }

    private static func collapseRepeats(_ value: String) -> String {
        var out = ""
        for ch in value where out.last != ch {
            out.append(ch)
        }
        return out
    }

    private static func isOrderedSubsequence(word: String, in path: String) -> Bool {
        var idx = path.startIndex
        for ch in word {
            guard let found = path[idx...].firstIndex(of: ch) else { return false }
            idx = path.index(after: found)
        }
        return true
    }
}
