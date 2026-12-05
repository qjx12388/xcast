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

public enum XCastMobileMarkdown {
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
