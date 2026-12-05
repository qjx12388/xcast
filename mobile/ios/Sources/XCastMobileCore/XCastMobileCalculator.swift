import Foundation

public struct MobileCalculationResult: Sendable, Equatable {
    public let expression: String
    public let result: String
    public let category: String

    public init(expression: String, result: String, category: String) {
        self.expression = expression
        self.result = result
        self.category = category
    }
}

public enum XCastMobileCalculator {
    public static func evaluate(
        _ query: String,
        now: Date = Date(),
        timeZone: TimeZone = .current
    ) -> MobileCalculationResult? {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }

        let explicit = trimmed.hasPrefix("=")
        let expr = (explicit ? String(trimmed.dropFirst()) : trimmed)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !expr.isEmpty else { return nil }

        if let color = evaluateColor(expr) {
            return MobileCalculationResult(expression: expr, result: color, category: "Color")
        }
        if let date = evaluateDate(expr, now: now, timeZone: timeZone) {
            return MobileCalculationResult(expression: expr, result: date, category: "Date")
        }
        if let unit = evaluateUnitConversion(expr) {
            return MobileCalculationResult(expression: expr, result: unit, category: "Unit")
        }
        if let math = evaluateMath(expr, explicit: explicit) {
            return MobileCalculationResult(expression: expr, result: math, category: "Math")
        }
        return nil
    }

    // MARK: - Colors

    private enum ColorFormat {
        case hex
        case rgb
        case hsl
    }

    private struct ColorValue {
        let r: Int
        let g: Int
        let b: Int
        let alpha: Double?
        let source: ColorFormat
    }

    private static func evaluateColor(_ input: String) -> String? {
        let (lhs, explicitTarget) = splitColorTarget(input)
        guard let color = parseColor(lhs) else { return nil }
        let target: ColorFormat = explicitTarget ?? {
            switch color.source {
            case .hex: return .rgb
            case .rgb, .hsl: return .hex
            }
        }()
        return formatColor(color, as: target)
    }

    private static func splitColorTarget(_ input: String) -> (String, ColorFormat?) {
        let lower = input.lowercased()
        for sep in [" to ", " in ", " as "] {
            if let range = lower.range(of: sep, options: .backwards) {
                let lhs = String(input[..<range.lowerBound]).trimmingCharacters(in: .whitespacesAndNewlines)
                let rhs = String(lower[range.upperBound...]).trimmingCharacters(in: .whitespacesAndNewlines)
                let fmt: ColorFormat?
                switch rhs {
                case "hex": fmt = .hex
                case "rgb", "rgba": fmt = .rgb
                case "hsl", "hsla": fmt = .hsl
                default: fmt = nil
                }
                if let fmt, !lhs.isEmpty {
                    return (lhs, fmt)
                }
            }
        }
        return (input, nil)
    }

    private static func parseColor(_ raw: String) -> ColorValue? {
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.hasPrefix("#") {
            return parseHex(String(s.dropFirst()))
        }
        let lower = s.lowercased()
        if let inner = stripCall(lower, name: "rgb") {
            return parseRGBInner(inner, requireAlpha: false)
        }
        if let inner = stripCall(lower, name: "rgba") {
            return parseRGBInner(inner, requireAlpha: true)
        }
        if let inner = stripCall(lower, name: "hsl") {
            return parseHSLInner(inner, requireAlpha: false)
        }
        if let inner = stripCall(lower, name: "hsla") {
            return parseHSLInner(inner, requireAlpha: true)
        }
        return nil
    }

    private static func stripCall(_ lower: String, name: String) -> String? {
        guard lower.hasPrefix(name) else { return nil }
        let afterName = lower.dropFirst(name.count).drop(while: { $0.isWhitespace })
        guard afterName.hasPrefix("("), afterName.hasSuffix(")") else { return nil }
        return String(afterName.dropFirst().dropLast()).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func parseHex(_ hex: String) -> ColorValue? {
        let bytes = Array(hex.utf8)
        guard bytes.allSatisfy({
            ($0 >= 48 && $0 <= 57) || ($0 >= 65 && $0 <= 70) || ($0 >= 97 && $0 <= 102)
        }) else {
            return nil
        }
        switch hex.count {
        case 3:
            let chars = Array(hex)
            guard let r = Int(String([chars[0], chars[0]]), radix: 16),
                  let g = Int(String([chars[1], chars[1]]), radix: 16),
                  let b = Int(String([chars[2], chars[2]]), radix: 16) else { return nil }
            return ColorValue(r: r, g: g, b: b, alpha: nil, source: .hex)
        case 6:
            let chars = Array(hex)
            guard let r = Int(String(chars[0...1]), radix: 16),
                  let g = Int(String(chars[2...3]), radix: 16),
                  let b = Int(String(chars[4...5]), radix: 16) else { return nil }
            return ColorValue(r: r, g: g, b: b, alpha: nil, source: .hex)
        case 8:
            let chars = Array(hex)
            guard let r = Int(String(chars[0...1]), radix: 16),
                  let g = Int(String(chars[2...3]), radix: 16),
                  let b = Int(String(chars[4...5]), radix: 16),
                  let a = Int(String(chars[6...7]), radix: 16) else { return nil }
            let alpha = a < 255 ? Double(a) / 255.0 : nil
            return ColorValue(r: r, g: g, b: b, alpha: alpha, source: .hex)
        default:
            return nil
        }
    }

    private static func splitColorChannels(_ inner: String) -> ([String], String?)? {
        let parts = inner.split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false)
        let head = String(parts[0]).trimmingCharacters(in: .whitespacesAndNewlines)
        let slashAlpha = parts.count == 2 ? String(parts[1]).trimmingCharacters(in: .whitespacesAndNewlines) : nil
        let items: [String] = head.contains(",")
            ? head.split(separator: ",", omittingEmptySubsequences: false)
                .map { String($0).trimmingCharacters(in: .whitespacesAndNewlines) }
            : head.split(whereSeparator: { $0.isWhitespace }).map(String.init)
        if let slashAlpha {
            guard items.count == 3, !slashAlpha.isEmpty else { return nil }
            return (items, slashAlpha)
        }
        if items.count == 4 {
            return (Array(items[0..<3]), items[3])
        }
        if items.count == 3 {
            return (items, nil)
        }
        return nil
    }

    private static func parseRGBChannel(_ raw: String) -> Int? {
        if raw.hasSuffix("%") {
            let numStr = String(raw.dropLast()).trimmingCharacters(in: .whitespacesAndNewlines)
            guard let pct = Double(numStr), pct.isFinite, (0.0...100.0).contains(pct) else { return nil }
            return Int((pct * 2.55).rounded())
        }
        guard let val = Double(raw), val.isFinite, (0.0...255.0).contains(val) else { return nil }
        return Int(val.rounded())
    }

    private static func parseRGBInner(_ inner: String, requireAlpha: Bool) -> ColorValue? {
        guard let (channels, alphaStr) = splitColorChannels(inner) else { return nil }
        if requireAlpha && alphaStr == nil { return nil }
        guard let r = parseRGBChannel(channels[0]),
              let g = parseRGBChannel(channels[1]),
              let b = parseRGBChannel(channels[2]) else { return nil }
        let alpha: Double?
        if let alphaStr {
            guard let parsed = parseAlphaCheck(alphaStr) else { return nil }
            alpha = parsed.value
        } else {
            alpha = nil
        }
        return ColorValue(r: r, g: g, b: b, alpha: alpha, source: .rgb)
    }

    private static func parseAlphaCheck(_ raw: String) -> (value: Double?, valid: Bool)? {
        let val: Double?
        if raw.hasSuffix("%") {
            let s = String(raw.dropLast()).trimmingCharacters(in: .whitespacesAndNewlines)
            val = Double(s).map { $0 / 100.0 }
        } else {
            val = Double(raw)
        }
        guard let val, val.isFinite, (0.0...1.0).contains(val) else { return nil }
        return (val < 0.9999 ? val : nil, true)
    }

    private static func parseHSLInner(_ inner: String, requireAlpha: Bool) -> ColorValue? {
        guard let (channels, alphaStr) = splitColorChannels(inner) else { return nil }
        if requireAlpha && alphaStr == nil { return nil }
        let hStr = channels[0].hasSuffix("deg") ? String(channels[0].dropLast(3)).trimmingCharacters(in: .whitespacesAndNewlines) : channels[0]
        let sStr = channels[1].hasSuffix("%") ? String(channels[1].dropLast()).trimmingCharacters(in: .whitespacesAndNewlines) : channels[1]
        let lStr = channels[2].hasSuffix("%") ? String(channels[2].dropLast()).trimmingCharacters(in: .whitespacesAndNewlines) : channels[2]
        guard let h = Double(hStr), h.isFinite, (-360.0...360.0).contains(h),
              let s = Double(sStr), s.isFinite, (0.0...100.0).contains(s),
              let l = Double(lStr), l.isFinite, (0.0...100.0).contains(l) else { return nil }
        let alpha: Double?
        if let alphaStr {
            guard let parsed = parseAlphaCheck(alphaStr) else { return nil }
            alpha = parsed.value
        } else {
            alpha = nil
        }
        let (r, g, b) = hslToRGB(h: h, sPct: s, lPct: l)
        return ColorValue(r: r, g: g, b: b, alpha: alpha, source: .hsl)
    }

    private static func hslToRGB(h: Double, sPct: Double, lPct: Double) -> (Int, Int, Int) {
        let hue = ((h.truncatingRemainder(dividingBy: 360.0)) + 360.0).truncatingRemainder(dividingBy: 360.0)
        let s = sPct / 100.0
        let l = lPct / 100.0
        let c = (1.0 - abs(2.0 * l - 1.0)) * s
        let hp = hue / 60.0
        let x = c * (1.0 - abs(hp.truncatingRemainder(dividingBy: 2.0) - 1.0))
        let (r1, g1, b1): (Double, Double, Double)
        if hp < 1.0 { (r1, g1, b1) = (c, x, 0) }
        else if hp < 2.0 { (r1, g1, b1) = (x, c, 0) }
        else if hp < 3.0 { (r1, g1, b1) = (0, c, x) }
        else if hp < 4.0 { (r1, g1, b1) = (0, x, c) }
        else if hp < 5.0 { (r1, g1, b1) = (x, 0, c) }
        else { (r1, g1, b1) = (c, 0, x) }
        let m = l - c / 2.0
        return (
            max(0, min(255, Int(((r1 + m) * 255.0).rounded()))),
            max(0, min(255, Int(((g1 + m) * 255.0).rounded()))),
            max(0, min(255, Int(((b1 + m) * 255.0).rounded())))
        )
    }

    private static func rgbToHSL(r: Int, g: Int, b: Int) -> (Int, Int, Int) {
        let rf = Double(r) / 255.0
        let gf = Double(g) / 255.0
        let bf = Double(b) / 255.0
        let maxC = max(rf, gf, bf)
        let minC = min(rf, gf, bf)
        let d = maxC - minC
        let l = (maxC + minC) / 2.0
        if d == 0.0 {
            return (0, 0, Int((l * 100.0).rounded()))
        }
        let s = l > 0.5 ? d / (2.0 - maxC - minC) : d / (maxC + minC)
        let hRaw: Double
        if abs(rf - maxC) < 1e-12 {
            hRaw = (gf - bf) / d + (gf < bf ? 6.0 : 0.0)
        } else if abs(gf - maxC) < 1e-12 {
            hRaw = (bf - rf) / d + 2.0
        } else {
            hRaw = (rf - gf) / d + 4.0
        }
        let hDeg = Int((hRaw * 60.0).rounded()) % 360
        return (hDeg < 0 ? hDeg + 360 : hDeg, Int((s * 100.0).rounded()), Int((l * 100.0).rounded()))
    }

    private static func formatAlpha(_ alpha: Double) -> String {
        var s = String(format: "%.2f", alpha)
        while s.contains(".") && (s.hasSuffix("0") || s.hasSuffix(".")) {
            s.removeLast()
        }
        return s
    }

    private static func formatColor(_ color: ColorValue, as target: ColorFormat) -> String {
        switch target {
        case .hex:
            if let a = color.alpha {
                let aByte = max(0, min(255, Int((a * 255.0).rounded())))
                return String(format: "#%02x%02x%02x%02x", color.r, color.g, color.b, aByte)
            }
            return String(format: "#%02x%02x%02x", color.r, color.g, color.b)
        case .rgb:
            if let a = color.alpha {
                return "rgba(\(color.r), \(color.g), \(color.b), \(formatAlpha(a)))"
            }
            return "rgb(\(color.r), \(color.g), \(color.b))"
        case .hsl:
            let (h, s, l) = rgbToHSL(r: color.r, g: color.g, b: color.b)
            if let a = color.alpha {
                return "hsla(\(h), \(s)%, \(l)%, \(formatAlpha(a)))"
            }
            return "hsl(\(h), \(s)%, \(l)%)"
        }
    }

    // MARK: - Dates

    private static func evaluateDate(_ input: String, now: Date, timeZone: TimeZone) -> String? {
        let lower = input
            .split(whereSeparator: { $0.isWhitespace })
            .joined(separator: " ")
            .lowercased()

        if lower == "unix timestamp" || lower == "now unix" {
            return String(Int64(now.timeIntervalSince1970))
        }
        if let rest = lower.stripPrefix("from unix ") {
            guard let secs = Int64(rest.trimmingCharacters(in: .whitespaces)) else { return nil }
            let fmt = DateFormatter()
            fmt.locale = Locale(identifier: "en_US_POSIX")
            fmt.timeZone = TimeZone(secondsFromGMT: 0)
            fmt.dateFormat = "yyyy-MM-dd HH:mm:ss 'UTC'"
            return fmt.string(from: Date(timeIntervalSince1970: TimeInterval(secs)))
        }

        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = timeZone
        let today = cal.startOfDay(for: now)

        if lower == "day of year" || lower == "day of the year" || lower == "current day of year" {
            if let ordinal = cal.ordinality(of: .day, in: .year, for: today) {
                return "Day \(ordinal) (\(formatDate(today, timeZone: timeZone)))"
            }
        }
        if let rest = lower.stripPrefix("day of year ") ?? lower.stripPrefix("day of the year ") {
            let target = stripLeadingOfFor(rest)
            if let date = parseDateExpr(target, today: today, calendar: cal),
               let ordinal = cal.ordinality(of: .day, in: .year, for: date) {
                return "Day \(ordinal) (\(formatDate(date, timeZone: timeZone)))"
            }
        }

        if lower == "quarter" || lower == "current quarter" {
            let comps = cal.dateComponents([.year, .month], from: today)
            if let year = comps.year, let month = comps.month {
                return "Q\((month - 1) / 3 + 1) \(year)"
            }
        }
        if let rest = lower.stripPrefix("quarter ") {
            let target = stripLeadingOfFor(rest)
            if let date = parseDateExpr(target, today: today, calendar: cal) {
                let comps = cal.dateComponents([.year, .month], from: date)
                if let year = comps.year, let month = comps.month {
                    return "Q\((month - 1) / 3 + 1) \(year)"
                }
            }
        }

        if lower == "week number" || lower == "iso week" || lower == "current week number" {
            var iso = Calendar(identifier: .iso8601)
            iso.timeZone = timeZone
            let c = iso.dateComponents([.weekOfYear, .yearForWeekOfYear], from: today)
            if let w = c.weekOfYear, let y = c.yearForWeekOfYear {
                return "Week \(w) (\(y))"
            }
        }
        if let rest = lower.stripPrefix("week number ") ?? lower.stripPrefix("iso week ") {
            let target = stripLeadingOfFor(rest)
            if let date = parseDateExpr(target, today: today, calendar: cal) {
                var iso = Calendar(identifier: .iso8601)
                iso.timeZone = timeZone
                let c = iso.dateComponents([.weekOfYear, .yearForWeekOfYear], from: date)
                if let w = c.weekOfYear, let y = c.yearForWeekOfYear {
                    return "Week \(w) (\(y))"
                }
            }
        }

        if let anchor = parseDateAnchor(lower, today: today, calendar: cal) {
            return formatDate(anchor, timeZone: timeZone)
        }

        for prefix in ["days until ", "day until ", "days to ", "days till "] {
            if let rest = lower.stripPrefix(prefix),
               let target = parseDateExpr(rest, today: today, calendar: cal),
               let days = cal.dateComponents([.day], from: today, to: target).day {
                return abs(days) == 1 ? "\(days) day" : "\(days) days"
            }
        }

        if let suffix = lower.stripSuffix(" from now"),
           let shifted = applyDateDelta(suffix, sign: 1, base: today, calendar: cal) {
            return formatDate(shifted, timeZone: timeZone)
        }
        if let suffix = lower.stripSuffix(" ago"),
           let shifted = applyDateDelta(suffix, sign: -1, base: today, calendar: cal) {
            return formatDate(shifted, timeZone: timeZone)
        }

        for (op, sign) in [(" + ", 1), (" - ", -1)] {
            if let range = lower.range(of: op) {
                let lhs = String(lower[..<range.lowerBound]).trimmingCharacters(in: .whitespaces)
                let rhs = String(lower[range.upperBound...]).trimmingCharacters(in: .whitespaces)
                if let base = parseDateExpr(lhs, today: today, calendar: cal),
                   let shifted = applyDateDelta(rhs, sign: sign, base: base, calendar: cal) {
                    return formatDate(shifted, timeZone: timeZone)
                }
            }
        }

        return nil
    }

    private static func stripLeadingOfFor(_ raw: String) -> String {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.hasSuffix("?") {
            s.removeLast()
            s = s.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let r = s.stripPrefix("of ") {
            return r.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let r = s.stripPrefix("for ") {
            return r.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return s
    }

    private static func parseDateExpr(_ raw: String, today: Date, calendar: Calendar) -> Date? {
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        switch s {
        case "today", "now": return today
        case "tomorrow": return calendar.date(byAdding: .day, value: 1, to: today)
        case "yesterday": return calendar.date(byAdding: .day, value: -1, to: today)
        default: break
        }
        if let anchor = parseDateAnchor(s, today: today, calendar: calendar) {
            return anchor
        }
        let isoParts = s.split(separator: "-", omittingEmptySubsequences: false)
        if isoParts.count == 3,
           isoParts[0].count == 4, isoParts[1].count == 2, isoParts[2].count == 2,
           let y = Int(isoParts[0]), let m = Int(isoParts[1]), let d = Int(isoParts[2]),
           let date = calendar.date(from: DateComponents(year: y, month: m, day: d)) {
            let check = calendar.dateComponents([.year, .month, .day], from: date)
            if check.year == y && check.month == m && check.day == d {
                return date
            }
        }
        return nil
    }

    private static func parseDateAnchor(_ raw: String, today: Date, calendar: Calendar) -> Date? {
        guard let ofRange = raw.range(of: " of ") else { return nil }
        let lhs = String(raw[..<ofRange.lowerBound]).trimmingCharacters(in: .whitespaces)
        var scope = String(raw[ofRange.upperBound...]).trimmingCharacters(in: .whitespaces)
        let isEnd: Bool
        switch lhs {
        case "start", "beginning", "first day": isEnd = false
        case "end", "last day": isEnd = true
        default: return nil
        }
        if let stripped = scope.stripPrefix("the ") {
            scope = stripped
        }
        let offset: Int
        let unit: String
        if let u = scope.stripPrefix("next ") {
            offset = 1
            unit = u
        } else if let u = scope.stripPrefix("last ") ?? scope.stripPrefix("previous ") {
            offset = -1
            unit = u
        } else if let u = scope.stripPrefix("this ") ?? scope.stripPrefix("current ") {
            offset = 0
            unit = u
        } else {
            offset = 0
            unit = scope
        }

        let comps = calendar.dateComponents([.year, .month], from: today)
        guard let curYear = comps.year, let curMonth = comps.month else { return nil }

        switch unit {
        case "month":
            let idx = curYear * 12 + (curMonth - 1) + offset
            let year = idx >= 0 ? idx / 12 : (idx - 11) / 12
            let month = ((idx % 12) + 12) % 12 + 1
            return anchorDay(year: year, month: month, isEnd: isEnd, calendar: calendar)
        case "quarter":
            let qIdx = curYear * 4 + ((curMonth - 1) / 3) + offset
            let year = qIdx >= 0 ? qIdx / 4 : (qIdx - 3) / 4
            let q = ((qIdx % 4) + 4) % 4
            let targetMonth = q * 3 + (isEnd ? 3 : 1)
            return anchorDay(year: year, month: targetMonth, isEnd: isEnd, calendar: calendar)
        case "year":
            let year = curYear + offset
            return calendar.date(from: DateComponents(year: year, month: isEnd ? 12 : 1, day: isEnd ? 31 : 1))
        default:
            return nil
        }
    }

    private static func anchorDay(year: Int, month: Int, isEnd: Bool, calendar: Calendar) -> Date? {
        guard let start = calendar.date(from: DateComponents(year: year, month: month, day: 1)) else { return nil }
        if !isEnd { return start }
        guard let range = calendar.range(of: .day, in: .month, for: start) else { return nil }
        return calendar.date(from: DateComponents(year: year, month: month, day: range.count))
    }

    private static func applyDateDelta(_ raw: String, sign: Int, base: Date, calendar: Calendar) -> Date? {
        let parts = raw.split(whereSeparator: { $0.isWhitespace }).map(String.init)
        guard parts.count == 2, let n = Int(parts[0]), abs(n) <= 100_000 else { return nil }
        let delta = n * sign
        switch parts[1] {
        case "day", "days": return calendar.date(byAdding: .day, value: delta, to: base)
        case "week", "weeks": return calendar.date(byAdding: .day, value: delta * 7, to: base)
        case "month", "months": return calendar.date(byAdding: .month, value: delta, to: base)
        case "year", "years": return calendar.date(byAdding: .year, value: delta, to: base)
        default: return nil
        }
    }

    private static func formatDate(_ date: Date, timeZone: TimeZone) -> String {
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.timeZone = timeZone
        fmt.dateFormat = "EEE, MMM d, yyyy"
        return fmt.string(from: date)
    }

    // MARK: - Units

    private enum UnitDimension {
        case length
        case mass
        case temperature
        case data
        case time
    }

    private struct UnitSpec {
        let dimension: UnitDimension
        let factor: Double
        let display: String
    }

    private static func lookupUnit(_ raw: String) -> UnitSpec? {
        let u = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch u {
        case "mm", "millimeter", "millimeters": return UnitSpec(dimension: .length, factor: 0.001, display: "mm")
        case "cm", "centimeter", "centimeters": return UnitSpec(dimension: .length, factor: 0.01, display: "cm")
        case "m", "meter", "meters": return UnitSpec(dimension: .length, factor: 1.0, display: "m")
        case "km", "kilometer", "kilometers": return UnitSpec(dimension: .length, factor: 1000.0, display: "km")
        case "in", "inch", "inches": return UnitSpec(dimension: .length, factor: 0.0254, display: "in")
        case "ft", "foot", "feet": return UnitSpec(dimension: .length, factor: 0.3048, display: "ft")
        case "yd", "yard", "yards": return UnitSpec(dimension: .length, factor: 0.9144, display: "yd")
        case "mi", "mile", "miles": return UnitSpec(dimension: .length, factor: 1609.344, display: "mi")
        case "mg", "milligram", "milligrams": return UnitSpec(dimension: .mass, factor: 0.001, display: "mg")
        case "g", "gram", "grams": return UnitSpec(dimension: .mass, factor: 1.0, display: "g")
        case "kg", "kilogram", "kilograms": return UnitSpec(dimension: .mass, factor: 1000.0, display: "kg")
        case "oz", "ounce", "ounces": return UnitSpec(dimension: .mass, factor: 28.349523125, display: "oz")
        case "lb", "lbs", "pound", "pounds": return UnitSpec(dimension: .mass, factor: 453.59237, display: "lb")
        case "c", "°c", "celsius": return UnitSpec(dimension: .temperature, factor: 1, display: "°C")
        case "f", "°f", "fahrenheit": return UnitSpec(dimension: .temperature, factor: 2, display: "°F")
        case "k", "kelvin": return UnitSpec(dimension: .temperature, factor: 3, display: "K")
        case "b", "byte", "bytes": return UnitSpec(dimension: .data, factor: 1.0, display: "B")
        case "kb": return UnitSpec(dimension: .data, factor: 1_000.0, display: "KB")
        case "mb": return UnitSpec(dimension: .data, factor: 1_000_000.0, display: "MB")
        case "gb": return UnitSpec(dimension: .data, factor: 1_000_000_000.0, display: "GB")
        case "tb": return UnitSpec(dimension: .data, factor: 1_000_000_000_000.0, display: "TB")
        case "kib": return UnitSpec(dimension: .data, factor: 1024.0, display: "KiB")
        case "mib": return UnitSpec(dimension: .data, factor: 1_048_576.0, display: "MiB")
        case "gib": return UnitSpec(dimension: .data, factor: 1_073_741_824.0, display: "GiB")
        case "s", "sec", "secs", "second", "seconds": return UnitSpec(dimension: .time, factor: 1.0, display: "s")
        case "min", "mins", "minute", "minutes": return UnitSpec(dimension: .time, factor: 60.0, display: "min")
        case "h", "hr", "hrs", "hour", "hours": return UnitSpec(dimension: .time, factor: 3600.0, display: "h")
        case "d", "day", "days": return UnitSpec(dimension: .time, factor: 86400.0, display: "days")
        default: return nil
        }
    }

    private static func evaluateUnitConversion(_ input: String) -> String? {
        let lower = input.lowercased()
        for sep in [" to ", " in "] {
            guard let range = lower.range(of: sep) else { continue }
            let lhs = String(input[..<range.lowerBound]).trimmingCharacters(in: .whitespacesAndNewlines)
            let rhs = String(input[range.upperBound...]).trimmingCharacters(in: .whitespacesAndNewlines)
            guard let (value, fromRaw) = splitLeadingNumberAndUnit(lhs),
                  let from = lookupUnit(fromRaw),
                  let to = lookupUnit(rhs),
                  from.dimension == to.dimension else {
                continue
            }
            let converted: Double
            if from.dimension == .temperature {
                let kelvin: Double
                switch from.display {
                case "°C": kelvin = value + 273.15
                case "°F": kelvin = (value - 32.0) * 5.0 / 9.0 + 273.15
                default: kelvin = value
                }
                switch to.display {
                case "°C": converted = kelvin - 273.15
                case "°F": converted = (kelvin - 273.15) * 9.0 / 5.0 + 32.0
                default: converted = kelvin
                }
            } else {
                converted = value * from.factor / to.factor
            }
            guard let numStr = formatNumber(converted) else { return nil }
            return "\(numStr) \(to.display)"
        }
        return nil
    }

    private static func splitLeadingNumberAndUnit(_ raw: String) -> (Double, String)? {
        let chars = Array(raw)
        var i = 0
        if i < chars.count && (chars[i] == "+" || chars[i] == "-") { i += 1 }
        var sawDigit = false
        var sawDot = false
        while i < chars.count {
            if chars[i].isASCII && chars[i].isNumber {
                sawDigit = true
                i += 1
            } else if chars[i] == "." && !sawDot {
                sawDot = true
                i += 1
            } else {
                break
            }
        }
        guard sawDigit else { return nil }
        let numStr = String(chars[0..<i])
        let rest = String(chars[i...]).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !rest.isEmpty, let val = Double(numStr), val.isFinite else { return nil }
        return (val, rest)
    }

    // MARK: - Safe Math (Pure-Swift Recursive Descent)

    private static func evaluateMath(_ input: String, explicit: Bool) -> String? {
        let lower = input.lowercased().trimmingCharacters(in: .whitespacesAndNewlines)
        if let pctRange = lower.range(of: "% of ") {
            let lhs = String(lower[..<pctRange.lowerBound]).trimmingCharacters(in: .whitespaces)
            let rhs = String(lower[pctRange.upperBound...]).trimmingCharacters(in: .whitespaces)
            if let pct = evalPureMath(lhs), let base = evalPureMath(rhs) {
                return formatNumber((pct / 100.0) * base)
            }
        }
        if lower.hasSuffix("%") {
            let withoutPct = String(lower.dropLast()).trimmingCharacters(in: .whitespaces)
            for (op, sign) in [("+", 1.0), ("-", -1.0)] {
                if let idx = withoutPct.lastIndex(of: Character(op)), idx > withoutPct.startIndex {
                    let lhs = String(withoutPct[..<idx]).trimmingCharacters(in: .whitespaces)
                    let rhs = String(withoutPct[withoutPct.index(after: idx)...]).trimmingCharacters(in: .whitespaces)
                    if let base = evalPureMath(lhs), let pct = evalPureMath(rhs) {
                        return formatNumber(base * (1.0 + sign * pct / 100.0))
                    }
                }
            }
        }

        if !explicit {
            let hasOperatorOrCall = lower.contains(where: { "+-*/%^()".contains($0) })
            guard hasOperatorOrCall else { return nil }
        }
        guard let value = evalPureMath(lower) else { return nil }
        return formatNumber(value)
    }

    private enum MathToken: Equatable {
        case number(Double)
        case ident(String)
        case op(Character)
        case lparen
        case rparen
    }

    private static func evalPureMath(_ input: String) -> Double? {
        guard let tokens = tokenizeMath(input), !tokens.isEmpty else { return nil }
        var parser = MathParser(tokens: tokens)
        guard let val = parser.parseExpression(depth: 0), parser.isAtEnd, val.isFinite else {
            return nil
        }
        return val
    }

    private static func tokenizeMath(_ input: String) -> [MathToken]? {
        var tokens: [MathToken] = []
        let chars = Array(input)
        var i = 0
        while i < chars.count {
            let ch = chars[i]
            if ch.isWhitespace || ch == "," {
                i += 1
                continue
            }
            if (ch.isASCII && ch.isNumber) || ch == "." {
                let start = i
                var dotCount = 0
                while i < chars.count && ((chars[i].isASCII && chars[i].isNumber) || chars[i] == ".") {
                    if chars[i] == "." { dotCount += 1 }
                    i += 1
                }
                if i < chars.count && (chars[i] == "e" || chars[i] == "E") {
                    let next = i + 1
                    if next < chars.count && (chars[next].isNumber || chars[next] == "+" || chars[next] == "-") {
                        i += 1
                        if chars[i] == "+" || chars[i] == "-" { i += 1 }
                        while i < chars.count && chars[i].isASCII && chars[i].isNumber { i += 1 }
                    }
                }
                guard dotCount <= 1, let num = Double(String(chars[start..<i])), num.isFinite else {
                    return nil
                }
                tokens.append(.number(num))
                continue
            }
            if ch.isASCII && ch.isLetter {
                let start = i
                while i < chars.count && chars[i].isASCII && (chars[i].isLetter || chars[i].isNumber) {
                    i += 1
                }
                tokens.append(.ident(String(chars[start..<i])))
                continue
            }
            if "+-*/%^".contains(ch) {
                tokens.append(.op(ch))
                i += 1
                continue
            }
            if ch == "(" {
                tokens.append(.lparen)
                i += 1
                continue
            }
            if ch == ")" {
                tokens.append(.rparen)
                i += 1
                continue
            }
            return nil
        }
        return tokens
    }

    private struct MathParser {
        let tokens: [MathToken]
        var index = 0
        static let maxDepth = 64

        var isAtEnd: Bool { index >= tokens.count }

        private func peek() -> MathToken? {
            index < tokens.count ? tokens[index] : nil
        }

        mutating func parseExpression(depth: Int) -> Double? {
            guard depth < Self.maxDepth, var lhs = parseTerm(depth: depth + 1) else { return nil }
            while let tok = peek(), tok == .op("+") || tok == .op("-") {
                index += 1
                guard let rhs = parseTerm(depth: depth + 1) else { return nil }
                lhs = tok == .op("+") ? lhs + rhs : lhs - rhs
                guard lhs.isFinite else { return nil }
            }
            return lhs
        }

        mutating func parseTerm(depth: Int) -> Double? {
            guard depth < Self.maxDepth, var lhs = parseUnary(depth: depth + 1) else { return nil }
            while let tok = peek(), tok == .op("*") || tok == .op("/") || tok == .op("%") {
                index += 1
                guard let rhs = parseUnary(depth: depth + 1) else { return nil }
                if tok == .op("*") {
                    lhs *= rhs
                } else if tok == .op("/") {
                    guard rhs != 0 else { return nil }
                    lhs /= rhs
                } else {
                    guard rhs != 0 else { return nil }
                    lhs = lhs.truncatingRemainder(dividingBy: rhs)
                }
                guard lhs.isFinite else { return nil }
            }
            return lhs
        }

        mutating func parseUnary(depth: Int) -> Double? {
            guard depth < Self.maxDepth else { return nil }
            if peek() == .op("+") {
                index += 1
                return parseUnary(depth: depth + 1)
            }
            if peek() == .op("-") {
                index += 1
                return parseUnary(depth: depth + 1).map { -$0 }
            }
            return parsePower(depth: depth + 1)
        }

        mutating func parsePower(depth: Int) -> Double? {
            guard depth < Self.maxDepth, let base = parsePrimary(depth: depth + 1) else { return nil }
            if peek() == .op("^") {
                index += 1
                guard let exp = parseUnary(depth: depth + 1) else { return nil }
                let out = pow(base, exp)
                return out.isFinite ? out : nil
            }
            return base
        }

        mutating func parsePrimary(depth: Int) -> Double? {
            guard depth < Self.maxDepth, let tok = peek() else { return nil }
            switch tok {
            case let .number(n):
                index += 1
                return n
            case .lparen:
                index += 1
                guard let inner = parseExpression(depth: depth + 1), peek() == .rparen else { return nil }
                index += 1
                return inner
            case let .ident(name):
                index += 1
                if peek() == .lparen {
                    index += 1
                    guard let arg = parseExpression(depth: depth + 1), peek() == .rparen else { return nil }
                    index += 1
                    return applyMathFunction(name, arg: arg)
                }
                switch name {
                case "pi": return Double.pi
                case "e": return M_E
                default: return nil
                }
            case .op, .rparen:
                return nil
            }
        }

        private func applyMathFunction(_ name: String, arg: Double) -> Double? {
            let out: Double
            switch name {
            case "sqrt":
                guard arg >= 0 else { return nil }
                out = sqrt(arg)
            case "abs": out = abs(arg)
            case "sin": out = sin(arg)
            case "cos": out = cos(arg)
            case "tan": out = tan(arg)
            case "log":
                guard arg > 0 else { return nil }
                out = log10(arg)
            case "ln":
                guard arg > 0 else { return nil }
                out = log(arg)
            case "round": out = arg.rounded()
            case "floor": out = floor(arg)
            case "ceil": out = ceil(arg)
            default: return nil
            }
            return out.isFinite ? out : nil
        }
    }

    private static func formatNumber(_ value: Double) -> String? {
        guard value.isFinite else { return nil }
        let cleaned = abs(value) < 1e-12 ? 0.0 : value
        if abs(cleaned - cleaned.rounded()) < 1e-10, abs(cleaned) < 1e15 {
            return String(Int64(cleaned.rounded()))
        }
        var formatted = String(format: "%.10f", locale: Locale(identifier: "en_US_POSIX"), cleaned)
        while formatted.contains(".") && (formatted.hasSuffix("0") || formatted.hasSuffix(".")) {
            formatted.removeLast()
        }
        return formatted
    }
}

private extension String {
    func stripPrefix(_ prefix: String) -> String? {
        hasPrefix(prefix) ? String(dropFirst(prefix.count)) : nil
    }

    func stripSuffix(_ suffix: String) -> String? {
        hasSuffix(suffix) ? String(dropLast(suffix.count)) : nil
    }
}
