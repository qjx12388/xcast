import Foundation

public struct MobileChecklistItem: Sendable, Equatable, Identifiable {
    public var id: Int { lineIndex }
    public let lineIndex: Int
    public let checked: Bool
    public let text: String

    public init(lineIndex: Int, checked: Bool, text: String) {
        self.lineIndex = lineIndex
        self.checked = checked
        self.text = text
    }
}

public struct MobileNoteStats: Sendable, Equatable {
    public let words: Int
    public let characters: Int
    public let checklistDone: Int
    public let checklistTotal: Int

    public init(words: Int, characters: Int, checklistDone: Int, checklistTotal: Int) {
        self.words = words
        self.characters = characters
        self.checklistDone = checklistDone
        self.checklistTotal = checklistTotal
    }
}

public enum MobileHighlightSegment: Sendable, Equatable {
    case plain(String)
    case highlighted(String)
}

public enum XCastMobileMarkdown {
    public static func insertHighlight(in markdown: String) -> String {
        let snippet = "==highlight=="
        if markdown.isEmpty {
            return snippet
        }
        if let last = markdown.last, last.isWhitespace || last.isNewline {
            return "\(markdown)\(snippet)"
        }
        return "\(markdown) \(snippet)"
    }

    /// Splits inline `==highlight==` spans while skipping inline backtick code spans,
    /// backslash-escaped delimiters, non-pair `=` runs, and whitespace-padded `==` operators.
    public static func splitInlineHighlights(_ input: String) -> [MobileHighlightSegment] {
        guard !input.isEmpty else { return [] }
        let scalars = Array(input.unicodeScalars)
        let spans = parseHighlightSpans(in: scalars)
        guard !spans.isEmpty else { return [.plain(input)] }

        var segments: [MobileHighlightSegment] = []
        segments.reserveCapacity(spans.count * 2 + 1)
        var cursor = 0
        for span in spans {
            if span.rawStart > cursor {
                segments.append(.plain(String(String.UnicodeScalarView(scalars[cursor..<span.rawStart]))))
            }
            segments.append(.highlighted(String(String.UnicodeScalarView(scalars[span.contentStart..<span.contentEnd]))))
            cursor = span.rawEnd
        }
        if cursor < scalars.count {
            segments.append(.plain(String(String.UnicodeScalarView(scalars[cursor..<scalars.count]))))
        }
        return segments
    }

    private struct HighlightSpan {
        let contentStart: Int
        let contentEnd: Int
        let rawStart: Int
        let rawEnd: Int
    }

    private static func isBackslashEscaped(_ scalars: [UnicodeScalar], at index: Int) -> Bool {
        var count = 0
        var i = index
        while i > 0 && scalars[i - 1] == "\\" {
            count += 1
            i -= 1
        }
        return count % 2 == 1
    }

    private static func countScalarRun(_ scalars: [UnicodeScalar], from start: Int, matching target: UnicodeScalar) -> Int {
        var i = start
        while i < scalars.count && scalars[i] == target {
            i += 1
        }
        return i - start
    }

    private static func findMatchingCodeSpanEnd(_ scalars: [UnicodeScalar], from start: Int) -> Int? {
        let tickLen = countScalarRun(scalars, from: start, matching: "`")
        guard tickLen > 0 else { return nil }
        var j = start + tickLen
        while j < scalars.count {
            if scalars[j] == "`" {
                let runLen = countScalarRun(scalars, from: j, matching: "`")
                if runLen == tickLen {
                    return j + runLen
                }
                j += runLen
            } else {
                j += 1
            }
        }
        return nil
    }

    private static func isWhitespaceScalar(_ scalar: UnicodeScalar) -> Bool {
        CharacterSet.whitespacesAndNewlines.contains(scalar)
    }

    private static func parseHighlightSpans(in scalars: [UnicodeScalar]) -> [HighlightSpan] {
        var spans: [HighlightSpan] = []
        var i = 0
        while i < scalars.count {
            if scalars[i] == "`" && !isBackslashEscaped(scalars, at: i) {
                if let codeEnd = findMatchingCodeSpanEnd(scalars, from: i) {
                    i = codeEnd
                } else {
                    i += countScalarRun(scalars, from: i, matching: "`")
                }
                continue
            }
            if scalars[i] == "=" && !isBackslashEscaped(scalars, at: i) {
                let runLen = countScalarRun(scalars, from: i, matching: "=")
                if runLen != 2 {
                    i += runLen
                    continue
                }
                let contentStart = i + 2
                guard contentStart < scalars.count,
                      !isWhitespaceScalar(scalars[contentStart]),
                      scalars[contentStart] != "=" else {
                    i += 2
                    continue
                }
                var j = contentStart
                var closedAt: Int?
                while j < scalars.count {
                    if scalars[j] == "\n" || scalars[j] == "\r" {
                        break
                    }
                    if scalars[j] == "`" && !isBackslashEscaped(scalars, at: j) {
                        if let codeEnd = findMatchingCodeSpanEnd(scalars, from: j) {
                            if scalars[j..<codeEnd].contains(where: { $0 == "\n" || $0 == "\r" }) {
                                break
                            }
                            j = codeEnd
                        } else {
                            j += countScalarRun(scalars, from: j, matching: "`")
                        }
                        continue
                    }
                    if scalars[j] == "=" && !isBackslashEscaped(scalars, at: j) {
                        let closeLen = countScalarRun(scalars, from: j, matching: "=")
                        if closeLen == 2 && j > contentStart {
                            let prev = scalars[j - 1]
                            if !isWhitespaceScalar(prev) && prev != "=" {
                                closedAt = j
                                break
                            }
                        }
                        j += closeLen
                        continue
                    }
                    j += 1
                }
                if let contentEnd = closedAt {
                    spans.append(HighlightSpan(
                        contentStart: contentStart,
                        contentEnd: contentEnd,
                        rawStart: i,
                        rawEnd: contentEnd + 2
                    ))
                    i = contentEnd + 2
                } else {
                    i += 2
                }
                continue
            }
            i += 1
        }
        return spans
    }
    public static func parseChecklist(_ markdown: String) -> [MobileChecklistItem] {
        let lines = markdown.components(separatedBy: "\n")
        var items: [MobileChecklistItem] = []
        for (idx, line) in lines.enumerated() {
            if let parsed = parseChecklistLine(line) {
                items.append(MobileChecklistItem(lineIndex: idx, checked: parsed.checked, text: parsed.text))
            }
        }
        return items
    }

    public static func toggleChecklistItem(in markdown: String, lineIndex: Int) -> String {
        var lines = markdown.components(separatedBy: "\n")
        guard lineIndex >= 0, lineIndex < lines.count else { return markdown }
        let original = lines[lineIndex]
        guard let parsed = parseChecklistLine(original) else { return markdown }
        let nextMark = parsed.checked ? " " : "x"
        let trailingCR = original.hasSuffix("\r") ? "\r" : ""
        lines[lineIndex] = "\(parsed.prefix)\(nextMark)\(parsed.suffix)\(trailingCR)"
        return lines.joined(separator: "\n")
    }

    public static func stats(for markdown: String) -> MobileNoteStats {
        let words = markdown.split(whereSeparator: { $0.isWhitespace || $0.isNewline }).count
        let items = parseChecklist(markdown)
        let done = items.filter(\.checked).count
        return MobileNoteStats(
            words: words,
            characters: markdown.count,
            checklistDone: done,
            checklistTotal: items.count
        )
    }

    public static func previewSummary(for markdown: String) -> String {
        let firstLine = markdown
            .split(whereSeparator: \.isNewline)
            .map { String($0).trimmingCharacters(in: .whitespacesAndNewlines) }
            .first(where: { !$0.isEmpty }) ?? ""
        return String(firstLine.prefix(120))
    }

    private struct ParsedChecklistLine {
        let prefix: String
        let checked: Bool
        let suffix: String
        let text: String
    }

    private static func parseChecklistLine(_ rawLine: String) -> ParsedChecklistLine? {
        let line = rawLine.hasSuffix("\r") ? String(rawLine.dropLast()) : rawLine
        let indent = String(line.prefix(while: { $0 == " " || $0 == "\t" }))
        let rest = String(line.dropFirst(indent.count))
        guard let bullet = rest.first, bullet == "-" || bullet == "*" else { return nil }
        let afterBullet = String(rest.dropFirst())
        guard let boxEnd = [" [ ] ", " [x] ", " [X] "].first(where: { afterBullet.hasPrefix($0) })
            ?? (afterBullet == " [ ]" ? " [ ]" : nil)
            ?? (afterBullet == " [x]" ? " [x]" : nil)
            ?? (afterBullet == " [X]" ? " [X]" : nil) else {
            return nil
        }
        let checked = boxEnd.contains("x") || boxEnd.contains("X")
        let text = String(afterBullet.dropFirst(boxEnd.count))
        let closeOffset = afterBullet.count >= 5 ? "]\(String(afterBullet.dropFirst(4)))" : "]"
        return ParsedChecklistLine(
            prefix: "\(indent)\(bullet) [",
            checked: checked,
            suffix: closeOffset,
            text: text
        )
    }
}
