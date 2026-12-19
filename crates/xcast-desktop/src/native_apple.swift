import AppKit
@preconcurrency import ApplicationServices
@preconcurrency import AVFoundation
@preconcurrency import Contacts
@preconcurrency import CoreAudio
@preconcurrency import CoreServices
import Darwin
@preconcurrency import EventKit
import Foundation
import ImageIO
@preconcurrency import PDFKit
import QuartzCore
@preconcurrency import Speech
@preconcurrency import Vision

final class ResultBox<T>: @unchecked Sendable {
    var value: T?
    var error: Error?
}

private let axMessagingTimeoutSeconds: Float = 1.5
private let maxDictationVocabTerms = 50
private let maxDictationVocabTermChars = 20

@discardableResult
func withAXTimeout(_ element: AXUIElement, seconds: Float = axMessagingTimeoutSeconds) -> AXUIElement {
    _ = AXUIElementSetMessagingTimeout(element, seconds)
    return element
}

func normalizeDictationVocabulary(_ rawTerms: [String]) -> [String] {
    var out: [String] = []
    var seen = Set<String>()
    for raw in rawTerms {
        if out.count >= maxDictationVocabTerms { break }
        let cleanedScalars = raw.unicodeScalars.filter { scalar in
            !CharacterSet.controlCharacters.contains(scalar) || scalar == " " || scalar == "\t"
        }
        let cleaned = String(String.UnicodeScalarView(cleanedScalars))
        let collapsed = cleaned.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        if collapsed.isEmpty { continue }
        let capped = String(collapsed.prefix(maxDictationVocabTermChars))
            .trimmingCharacters(in: .whitespaces)
        if capped.isEmpty { continue }
        if seen.insert(capped.lowercased()).inserted {
            out.append(capped)
        }
    }
    return out
}

func parseDictationArgs(_ args: [String], startIndex: Int) -> (positional: [String], vocab: [String]) {
    var positional: [String] = []
    var rawVocab: [String] = []
    var i = startIndex
    while i < args.count {
        let arg = args[i]
        if arg == "--vocab" {
            if i + 1 < args.count {
                rawVocab.append(args[i + 1])
                i += 2
            } else {
                i += 1
            }
        } else if arg.hasPrefix("--vocab=") {
            rawVocab.append(String(arg.dropFirst("--vocab=".count)))
            i += 1
        } else {
            positional.append(arg)
            i += 1
        }
    }
    return (positional, normalizeDictationVocabulary(rawVocab))
}

func readRegularFileBounded(path: String, maxBytes: Int) -> Result<Data, Error> {
    let fd = Darwin.open(path, O_RDONLY | O_NOFOLLOW)
    if fd < 0 {
        let errCode = errno
        let reason = errCode == ELOOP
            ? "Symlinks are not permitted for image input"
            : String(cString: strerror(errCode))
        return .failure(NSError(domain: "XCast", code: Int(errCode), userInfo: [NSLocalizedDescriptionKey: "Cannot open input file: \(reason)"]))
    }
    defer { Darwin.close(fd) }

    var st = stat()
    if Darwin.fstat(fd, &st) != 0 {
        let errCode = errno
        return .failure(NSError(domain: "XCast", code: Int(errCode), userInfo: [NSLocalizedDescriptionKey: "Cannot stat input file"]))
    }
    if (st.st_mode & S_IFMT) != S_IFREG {
        return .failure(NSError(domain: "XCast", code: 2, userInfo: [NSLocalizedDescriptionKey: "Input path must be a regular file"]))
    }
    if st.st_size <= 0 {
        return .failure(NSError(domain: "XCast", code: 3, userInfo: [NSLocalizedDescriptionKey: "Input image file is empty"]))
    }
    if st.st_size > Int64(maxBytes) {
        return .failure(NSError(domain: "XCast", code: 4, userInfo: [NSLocalizedDescriptionKey: "Input image exceeds \(maxBytes) byte limit"]))
    }

    var data = Data()
    data.reserveCapacity(min(Int(st.st_size), maxBytes))
    var buffer = [UInt8](repeating: 0, count: 65_536)
    while true {
        let n = Darwin.read(fd, &buffer, buffer.count)
        if n < 0 {
            if errno == EINTR { continue }
            let errCode = errno
            return .failure(NSError(domain: "XCast", code: Int(errCode), userInfo: [NSLocalizedDescriptionKey: "Failed reading input file"]))
        }
        if n == 0 { break }
        if data.count + n > maxBytes {
            return .failure(NSError(domain: "XCast", code: 4, userInfo: [NSLocalizedDescriptionKey: "Input image exceeds \(maxBytes) byte limit"]))
        }
        data.append(buffer, count: n)
    }
    if data.isEmpty {
        return .failure(NSError(domain: "XCast", code: 3, userInfo: [NSLocalizedDescriptionKey: "Input image file is empty"]))
    }
    return .success(data)
}

func writeNewPrivateFileNoFollow(path: String, data: Data) -> Result<Void, Error> {
    let fd = Darwin.open(path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, mode_t(0o600))
    if fd < 0 {
        let errCode = errno
        let reason = String(cString: strerror(errCode))
        return .failure(NSError(domain: "XCast", code: Int(errCode), userInfo: [NSLocalizedDescriptionKey: "Cannot create output file: \(reason)"]))
    }
    let writeResult: Result<Void, Error> = data.withUnsafeBytes { rawBuf in
        guard let base = rawBuf.baseAddress else { return .success(()) }
        var written = 0
        while written < rawBuf.count {
            let n = Darwin.write(fd, base.advanced(by: written), rawBuf.count - written)
            if n < 0 {
                if errno == EINTR { continue }
                let errCode = errno
                return .failure(NSError(domain: "XCast", code: Int(errCode), userInfo: [NSLocalizedDescriptionKey: "Failed writing transcoded image"]))
            }
            written += n
        }
        return .success(())
    }
    let closeStatus = Darwin.close(fd)
    if case .failure(let err) = writeResult {
        _ = Darwin.unlink(path)
        return .failure(err)
    }
    if closeStatus != 0 {
        _ = Darwin.unlink(path)
        return .failure(NSError(domain: "XCast", code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "Failed closing transcoded image"]))
    }
    return .success(())
}

func emitSuccess(_ value: Any) -> Never {
    let payload: [String: Any] = ["ok": true, "value": value]
    if let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]) {
        FileHandle.standardOutput.write(data)
        FileHandle.standardOutput.write(Data([10]))
    }
    exit(0)
}

func emitFailure(_ message: String, permissionDenied: Bool = false) -> Never {
    let payload: [String: Any] = [
        "ok": false,
        "error": message,
        "permissionDenied": permissionDenied,
    ]
    if let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]) {
        FileHandle.standardOutput.write(data)
        FileHandle.standardOutput.write(Data([10]))
    }
    exit(0)
}

func readStdinJson() -> [String: Any] {
    let data = FileHandle.standardInput.readDataToEndOfFile()
    guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
        emitFailure("Invalid JSON payload on stdin")
    }
    return obj
}

func ensureContactsAccess(_ store: CNContactStore) {
    let status = CNContactStore.authorizationStatus(for: .contacts)
    if status == .authorized { return }
    if status == .denied || status == .restricted {
        emitFailure(
            "Contacts permission denied · enable XCast in System Settings > Privacy & Security > Contacts",
            permissionDenied: true
        )
    }
    let sem = DispatchSemaphore(value: 0)
    let box = ResultBox<Bool>()
    store.requestAccess(for: .contacts) { granted, err in
        box.value = granted
        box.error = err
        sem.signal()
    }
    sem.wait()
    if box.value != true {
        emitFailure(
            box.error?.localizedDescription ?? "Contacts permission not granted",
            permissionDenied: true
        )
    }
}

func ensureCalendarAccess(_ store: EKEventStore) {
    let status = EKEventStore.authorizationStatus(for: .event)
    if #available(macOS 14.0, *) {
        if status == .fullAccess || status == .writeOnly { return }
    } else {
        if status == .authorized { return }
    }
    if status == .denied || status == .restricted {
        emitFailure(
            "Calendar permission denied · enable XCast in System Settings > Privacy & Security > Calendars",
            permissionDenied: true
        )
    }
    let sem = DispatchSemaphore(value: 0)
    let box = ResultBox<Bool>()
    if #available(macOS 14.0, *) {
        store.requestFullAccessToEvents { granted, err in
            box.value = granted
            box.error = err
            sem.signal()
        }
    } else {
        store.requestAccess(to: .event) { granted, err in
            box.value = granted
            box.error = err
            sem.signal()
        }
    }
    sem.wait()
    if box.value != true {
        emitFailure(
            box.error?.localizedDescription ?? "Calendar permission not granted",
            permissionDenied: true
        )
    }
}

func ensureRemindersAccess(_ store: EKEventStore) {
    let status = EKEventStore.authorizationStatus(for: .reminder)
    if #available(macOS 14.0, *) {
        if status == .fullAccess { return }
    } else {
        if status == .authorized { return }
    }
    if status == .denied || status == .restricted {
        emitFailure(
            "Reminders permission denied · enable XCast in System Settings > Privacy & Security > Reminders",
            permissionDenied: true
        )
    }
    let sem = DispatchSemaphore(value: 0)
    let box = ResultBox<Bool>()
    if #available(macOS 14.0, *) {
        store.requestFullAccessToReminders { granted, err in
            box.value = granted
            box.error = err
            sem.signal()
        }
    } else {
        store.requestAccess(to: .reminder) { granted, err in
            box.value = granted
            box.error = err
            sem.signal()
        }
    }
    sem.wait()
    if box.value != true {
        emitFailure(
            box.error?.localizedDescription ?? "Reminders permission not granted",
            permissionDenied: true
        )
    }
}

func runProcessWithTimeout(
    executable: String,
    arguments: [String],
    timeoutSeconds: TimeInterval
) -> (status: Int32, stdout: Data, stderr: Data, timedOut: Bool) {
    let proc = Process()
    proc.executableURL = URL(fileURLWithPath: executable)
    proc.arguments = arguments
    let outPipe = Pipe()
    let errPipe = Pipe()
    proc.standardOutput = outPipe
    proc.standardError = errPipe

    let outBox = ResultBox<Data>()
    let errBox = ResultBox<Data>()
    let readGroup = DispatchGroup()

    do {
        try proc.run()
    } catch {
        return (-1, Data(), Data(error.localizedDescription.utf8), false)
    }

    readGroup.enter()
    DispatchQueue.global(qos: .userInitiated).async {
        outBox.value = outPipe.fileHandleForReading.readDataToEndOfFile()
        readGroup.leave()
    }
    readGroup.enter()
    DispatchQueue.global(qos: .userInitiated).async {
        errBox.value = errPipe.fileHandleForReading.readDataToEndOfFile()
        readGroup.leave()
    }

    let exitSem = DispatchSemaphore(value: 0)
    proc.terminationHandler = { _ in
        exitSem.signal()
    }
    var timedOut = false
    if exitSem.wait(timeout: .now() + timeoutSeconds) == .timedOut {
        timedOut = true
        proc.terminate()
        _ = exitSem.wait(timeout: .now() + 1.0)
        if proc.isRunning {
            kill(proc.processIdentifier, SIGKILL)
        }
    }
    _ = readGroup.wait(timeout: .now() + 2.0)
    return (proc.terminationStatus, outBox.value ?? Data(), errBox.value ?? Data(), timedOut)
}

func makeConfettiParticleImage(width: Int, height: Int, circle: Bool) -> CGImage? {
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    guard let ctx = CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: width * 4,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
        return nil
    }
    ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
    let rect = CGRect(x: 0, y: 0, width: width, height: height)
    if circle {
        ctx.fillEllipse(in: rect)
    } else {
        let path = CGPath(roundedRect: rect, cornerWidth: 2, cornerHeight: 2, transform: nil)
        ctx.addPath(path)
        ctx.fillPath()
    }
    return ctx.makeImage()
}

final class StreamState: @unchecked Sendable {
    let lock = NSLock()
    var latestText: String = ""
    var lastPartialEmitted: String = ""
    var stopping: Bool = false
    var finalEmitted: Bool = false
}

func emitNdjsonLine(_ payload: [String: Any], queue: DispatchQueue) {
    queue.sync {
        if let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]) {
            FileHandle.standardOutput.write(data)
            FileHandle.standardOutput.write(Data([10]))
        }
    }
}

func reminderToJson(_ reminder: EKReminder, iso: ISO8601DateFormatter) -> [String: Any] {
    var dueDate: Date? = nil
    if let comps = reminder.dueDateComponents {
        dueDate = Calendar.current.date(from: comps)
    }
    let dueUnixVal: Any = dueDate != nil ? Int64(dueDate!.timeIntervalSince1970) : NSNull()
    let dueIsoVal: String = dueDate != nil ? iso.string(from: dueDate!) : ""
    return [
        "id": reminder.calendarItemIdentifier,
        "title": reminder.title ?? "Untitled Reminder",
        "notes": reminder.notes ?? "",
        "list": reminder.calendar?.title ?? "Reminders",
        "completed": reminder.isCompleted,
        "priority": reminder.priority,
        "dueUnix": dueUnixVal,
        "dueIso": dueIsoVal,
    ]
}

let args = CommandLine.arguments
guard args.count >= 2 else {
    emitFailure("Missing native_apple subcommand")
}

switch args[1] {
case "contacts-search":
    let query = (args.count >= 3 ? args[2] : "").trimmingCharacters(in: .whitespacesAndNewlines)
    let store = CNContactStore()
    ensureContactsAccess(store)
    let keys: [CNKeyDescriptor] = [
        CNContactIdentifierKey as CNKeyDescriptor,
        CNContactGivenNameKey as CNKeyDescriptor,
        CNContactFamilyNameKey as CNKeyDescriptor,
        CNContactOrganizationNameKey as CNKeyDescriptor,
        CNContactEmailAddressesKey as CNKeyDescriptor,
        CNContactPhoneNumbersKey as CNKeyDescriptor,
    ]
    var results: [[String: Any]] = []
    do {
        if query.isEmpty {
            let req = CNContactFetchRequest(keysToFetch: keys)
            try store.enumerateContacts(with: req) { contact, stop in
                let full = "\(contact.givenName) \(contact.familyName)".trimmingCharacters(in: .whitespaces)
                let org = contact.organizationName
                let name = full.isEmpty ? (org.isEmpty ? "Unnamed Contact" : org) : full
                results.append([
                    "id": contact.identifier,
                    "name": name,
                    "email": (contact.emailAddresses.first?.value as String?) ?? "",
                    "phone": contact.phoneNumbers.first?.value.stringValue ?? "",
                    "organization": org,
                ])
                if results.count >= 50 { stop.pointee = true }
            }
        } else {
            let pred = CNContact.predicateForContacts(matchingName: query)
            let matched = try store.unifiedContacts(matching: pred, keysToFetch: keys)
            for contact in matched.prefix(50) {
                let full = "\(contact.givenName) \(contact.familyName)".trimmingCharacters(in: .whitespaces)
                let org = contact.organizationName
                let name = full.isEmpty ? (org.isEmpty ? "Unnamed Contact" : org) : full
                results.append([
                    "id": contact.identifier,
                    "name": name,
                    "email": (contact.emailAddresses.first?.value as String?) ?? "",
                    "phone": contact.phoneNumbers.first?.value.stringValue ?? "",
                    "organization": org,
                ])
            }
        }
        emitSuccess(results)
    } catch {
        emitFailure("Failed to query Contacts: \(error.localizedDescription)")
    }

case "contacts-create":
    let input = readStdinJson()
    let store = CNContactStore()
    ensureContactsAccess(store)
    let contact = CNMutableContact()
    contact.givenName = (input["givenName"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    contact.familyName = (input["familyName"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    contact.organizationName = (input["organization"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    let email = (input["email"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if !email.isEmpty {
        contact.emailAddresses = [CNLabeledValue(label: CNLabelWork, value: email as NSString)]
    }
    let phone = (input["phone"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if !phone.isEmpty {
        contact.phoneNumbers = [CNLabeledValue(label: CNLabelPhoneNumberMain, value: CNPhoneNumber(stringValue: phone))]
    }
    let saveReq = CNSaveRequest()
    saveReq.add(contact, toContainerWithIdentifier: nil)
    do {
        try store.execute(saveReq)
        let full = "\(contact.givenName) \(contact.familyName)".trimmingCharacters(in: .whitespaces)
        emitSuccess(["id": contact.identifier, "name": full.isEmpty ? email : full])
    } catch {
        emitFailure("Failed to save contact: \(error.localizedDescription)")
    }

case "contacts-update":
    let input = readStdinJson()
    let id = (input["id"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if id.isEmpty {
        emitFailure("Contact identifier is required")
    }
    let store = CNContactStore()
    ensureContactsAccess(store)
    let keys: [CNKeyDescriptor] = [
        CNContactIdentifierKey as CNKeyDescriptor,
        CNContactGivenNameKey as CNKeyDescriptor,
        CNContactFamilyNameKey as CNKeyDescriptor,
        CNContactOrganizationNameKey as CNKeyDescriptor,
        CNContactEmailAddressesKey as CNKeyDescriptor,
        CNContactPhoneNumbersKey as CNKeyDescriptor,
    ]
    do {
        let existing = try store.unifiedContact(withIdentifier: id, keysToFetch: keys)
        guard let mutable = existing.mutableCopy() as? CNMutableContact else {
            emitFailure("Failed to create mutable contact copy")
        }
        if let v = input["givenName"] as? String {
            mutable.givenName = v.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let v = input["familyName"] as? String {
            mutable.familyName = v.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let v = input["organization"] as? String {
            mutable.organizationName = v.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let v = input["email"] as? String {
            let trimmed = v.trimmingCharacters(in: .whitespacesAndNewlines)
            mutable.emailAddresses = trimmed.isEmpty
                ? []
                : [CNLabeledValue(label: CNLabelWork, value: trimmed as NSString)]
        }
        if let v = input["phone"] as? String {
            let trimmed = v.trimmingCharacters(in: .whitespacesAndNewlines)
            mutable.phoneNumbers = trimmed.isEmpty
                ? []
                : [CNLabeledValue(label: CNLabelPhoneNumberMain, value: CNPhoneNumber(stringValue: trimmed))]
        }
        let saveReq = CNSaveRequest()
        saveReq.update(mutable)
        try store.execute(saveReq)
        let full = "\(mutable.givenName) \(mutable.familyName)".trimmingCharacters(in: .whitespaces)
        let org = mutable.organizationName
        let email = (mutable.emailAddresses.first?.value as String?) ?? ""
        let phone = mutable.phoneNumbers.first?.value.stringValue ?? ""
        let name = full.isEmpty ? (org.isEmpty ? email : org) : full
        emitSuccess([
            "id": mutable.identifier,
            "name": name,
            "email": email,
            "phone": phone,
            "organization": org,
        ])
    } catch {
        emitFailure("Failed to update contact: \(error.localizedDescription)")
    }

case "contacts-delete":
    let input = readStdinJson()
    let id = (input["id"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if id.isEmpty {
        emitFailure("Contact identifier is required")
    }
    let store = CNContactStore()
    ensureContactsAccess(store)
    let keys: [CNKeyDescriptor] = [CNContactIdentifierKey as CNKeyDescriptor]
    do {
        let existing = try store.unifiedContact(withIdentifier: id, keysToFetch: keys)
        guard let mutable = existing.mutableCopy() as? CNMutableContact else {
            emitFailure("Failed to create mutable contact copy")
        }
        let saveReq = CNSaveRequest()
        saveReq.delete(mutable)
        try store.execute(saveReq)
        emitSuccess(["deleted": true, "id": id])
    } catch {
        emitFailure("Failed to delete contact: \(error.localizedDescription)")
    }

case "calendar-upcoming":
    let daysRaw = args.count >= 3 ? (Int(args[2]) ?? 7) : 7
    let days = max(1, min(daysRaw, 30))
    let store = EKEventStore()
    ensureCalendarAccess(store)
    let start = Date()
    let end = Calendar.current.date(byAdding: .day, value: days, to: start) ?? start.addingTimeInterval(TimeInterval(days * 86400))
    let pred = store.predicateForEvents(withStart: start, end: end, calendars: nil)
    let iso = ISO8601DateFormatter()
    let events = store.events(matching: pred).prefix(100).map { ev -> [String: Any] in
        [
            "id": ev.eventIdentifier ?? UUID().uuidString,
            "title": ev.title ?? "Untitled Event",
            "start": iso.string(from: ev.startDate),
            "end": iso.string(from: ev.endDate),
            "calendar": ev.calendar?.title ?? "Calendar",
            "location": ev.location ?? "",
            "notes": ev.notes ?? "",
            "meetingUrl": ev.url?.absoluteString ?? "",
        ]
    }
    emitSuccess(Array(events))

case "calendar-create":
    let input = readStdinJson()
    let store = EKEventStore()
    ensureCalendarAccess(store)
    let title = (input["title"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if title.isEmpty {
        emitFailure("Event title is required")
    }
    let iso = ISO8601DateFormatter()
    guard let startStr = input["startIso"] as? String,
          let startDate = iso.date(from: startStr),
          let endStr = input["endIso"] as? String,
          let endDate = iso.date(from: endStr) else {
        emitFailure("Start and end dates must be valid ISO-8601 timestamps")
    }
    guard let calendar = store.defaultCalendarForNewEvents else {
        emitFailure("No writable default calendar available")
    }
    let ev = EKEvent(eventStore: store)
    ev.calendar = calendar
    ev.title = title
    ev.startDate = startDate
    ev.endDate = endDate > startDate ? endDate : startDate.addingTimeInterval(3600)
    if let loc = input["location"] as? String, !loc.isEmpty {
        ev.location = loc
    }
    if let notes = input["notes"] as? String, !notes.isEmpty {
        ev.notes = notes
    }
    do {
        try store.save(ev, span: .thisEvent)
        emitSuccess(["id": ev.eventIdentifier ?? UUID().uuidString, "title": ev.title ?? title])
    } catch {
        emitFailure("Failed to create event: \(error.localizedDescription)")
    }

case "ocr-image":
    guard args.count >= 3 else {
        emitFailure("Image path required")
    }
    let url = URL(fileURLWithPath: args[2])
    let handler = VNImageRequestHandler(url: url, options: [:])
    let textBox = ResultBox<[String]>()
    let barcodeBox = ResultBox<[String]>()
    let textReq = VNRecognizeTextRequest { req, err in
        if let obs = req.results as? [VNRecognizedTextObservation] {
            textBox.value = obs.compactMap { $0.topCandidates(1).first?.string }
        } else {
            textBox.error = err
        }
    }
    textReq.recognitionLevel = .accurate
    textReq.usesLanguageCorrection = true
    let barcodeReq = VNDetectBarcodesRequest { req, _ in
        if let obs = req.results as? [VNBarcodeObservation] {
            barcodeBox.value = obs.compactMap { $0.payloadStringValue }
        }
    }
    do {
        try handler.perform([textReq, barcodeReq])
        let lines = textBox.value ?? []
        let barcodes = barcodeBox.value ?? []
        emitSuccess([
            "text": lines.joined(separator: "\n"),
            "barcodes": barcodes,
        ])
    } catch {
        emitFailure("Vision OCR failed: \(error.localizedDescription)")
    }

case "cameras-list":
    let discovery = AVCaptureDevice.DiscoverySession(
        deviceTypes: [.builtInWideAngleCamera, .external],
        mediaType: .video,
        position: .unspecified
    )
    let cameras = discovery.devices.map { dev -> [String: Any] in
        ["id": dev.uniqueID, "name": dev.localizedName]
    }
    emitSuccess(cameras)

case "audio-inputs":
    let audioDiscovery = AVCaptureDevice.DiscoverySession(
        deviceTypes: [.microphone, .external],
        mediaType: .audio,
        position: .unspecified
    )
    let inputs = audioDiscovery.devices.map { dev -> [String: Any] in
        ["id": dev.uniqueID, "name": dev.localizedName]
    }
    emitSuccess(inputs)

case "pdf-text":
    guard args.count >= 3 else {
        emitFailure("PDF path required")
    }
    let pdfUrl = URL(fileURLWithPath: args[2])
    guard let doc = PDFDocument(url: pdfUrl) else {
        emitFailure("Unable to open PDF document")
    }
    let pageCount = min(doc.pageCount, 200)
    var sections: [String] = []
    var totalBytes = 0
    for idx in 0..<pageCount {
        if let text = doc.page(at: idx)?.string, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            let chunk = "[Page \(idx + 1)]\n" + text
            totalBytes += chunk.utf8.count
            if totalBytes > 256 * 1024 {
                break
            }
            sections.append(chunk)
        }
    }
    emitSuccess(["text": sections.joined(separator: "\n\n"), "pages": doc.pageCount])

case "screen-capture":
    guard args.count >= 3 else {
        emitFailure("Output screenshot path required")
    }
    let outPath = args[2]
    let proc = Process()
    proc.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    proc.arguments = ["-i", "-x", outPath]
    do {
        try proc.run()
        proc.waitUntilExit()
    } catch {
        emitFailure("Failed to start macOS screencapture: \(error.localizedDescription)")
    }
    guard proc.terminationStatus == 0 else {
        emitFailure("Screen capture cancelled or denied", permissionDenied: true)
    }
    let fm = FileManager.default
    guard let attrs = try? fm.attributesOfItem(atPath: outPath),
          let size = attrs[.size] as? NSNumber,
          size.intValue > 0 && size.intValue <= 5 * 1024 * 1024 else {
        emitFailure("Captured screenshot was empty or exceeded 5 MiB limit")
    }
    emitSuccess(["path": outPath])

case "dictate-once":
    let (dictatePos, dictateVocab) = parseDictationArgs(args, startIndex: 2)
    let seconds = min(max(Int(dictatePos.first ?? "8") ?? 8, 2), 30)
    let audioStatus = AVCaptureDevice.authorizationStatus(for: .audio)
    if audioStatus == .denied || audioStatus == .restricted {
        emitFailure("Microphone permission denied in System Settings", permissionDenied: true)
    }
    if audioStatus == .notDetermined {
        let micSem = DispatchSemaphore(value: 0)
        let micBox = ResultBox<Bool>()
        AVCaptureDevice.requestAccess(for: .audio) { granted in
            micBox.value = granted
            micSem.signal()
        }
        _ = micSem.wait(timeout: .now() + 20)
        if micBox.value != true {
            emitFailure("Microphone permission denied", permissionDenied: true)
        }
    }

    let speechStatus = SFSpeechRecognizer.authorizationStatus()
    if speechStatus == .denied || speechStatus == .restricted {
        emitFailure("Speech Recognition permission denied in System Settings", permissionDenied: true)
    }
    if speechStatus == .notDetermined {
        let speechSem = DispatchSemaphore(value: 0)
        let speechBox = ResultBox<SFSpeechRecognizerAuthorizationStatus>()
        SFSpeechRecognizer.requestAuthorization { status in
            speechBox.value = status
            speechSem.signal()
        }
        _ = speechSem.wait(timeout: .now() + 20)
        if speechBox.value != .authorized {
            emitFailure("Speech Recognition permission denied", permissionDenied: true)
        }
    }

    guard let recognizer = SFSpeechRecognizer(), recognizer.isAvailable else {
        emitFailure("Speech recognizer is unavailable on this system")
    }
    let audioEngine = AVAudioEngine()
    let inputNode = audioEngine.inputNode
    let format = inputNode.outputFormat(forBus: 0)
    guard format.sampleRate > 0 && format.channelCount > 0 else {
        emitFailure("No active microphone input format detected")
    }

    let req = SFSpeechAudioBufferRecognitionRequest()
    let onDevice = recognizer.supportsOnDeviceRecognition
    req.requiresOnDeviceRecognition = onDevice
    req.shouldReportPartialResults = true
    if !dictateVocab.isEmpty {
        req.contextualStrings = dictateVocab
    }

    let transcriptBox = ResultBox<String>()
    let errBox = ResultBox<String>()
    let doneSem = DispatchSemaphore(value: 0)

    inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
        req.append(buffer)
    }
    audioEngine.prepare()
    do {
        try audioEngine.start()
    } catch {
        inputNode.removeTap(onBus: 0)
        emitFailure("Failed to start microphone capture: \(error.localizedDescription)")
    }

    let task = recognizer.recognitionTask(with: req) { result, error in
        if let result = result {
            transcriptBox.value = result.bestTranscription.formattedString
            if result.isFinal {
                doneSem.signal()
            }
        }
        if let error = error {
            errBox.value = error.localizedDescription
            doneSem.signal()
        }
    }

    _ = doneSem.wait(timeout: .now() + .seconds(seconds))
    audioEngine.stop()
    inputNode.removeTap(onBus: 0)
    req.endAudio()
    _ = doneSem.wait(timeout: .now() + 1)
    task.cancel()

    let finalText = (transcriptBox.value ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if finalText.isEmpty {
        emitFailure(errBox.value ?? "No speech detected during dictation window")
    }
    emitSuccess(["text": finalText, "onDevice": onDevice])

case "menu-list":
    guard AXIsProcessTrusted() else {
        emitFailure(
            "Accessibility permission required · enable XCast in System Settings > Privacy & Security > Accessibility",
            permissionDenied: true
        )
    }
    guard args.count >= 3, let pid = Int32(args[2]), pid > 0, pid != getpid() else {
        emitFailure("Valid target application PID required")
    }
    func axValue(_ elem: AXUIElement, _ attr: String) -> CFTypeRef? {
        var out: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(elem, attr as CFString, &out)
        return err == .success ? out : nil
    }
    func formatShortcut(_ elem: AXUIElement) -> String {
        guard let key = (axValue(elem, kAXMenuItemCmdCharAttribute) as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
              !key.isEmpty else {
            return ""
        }
        let mods = (axValue(elem, kAXMenuItemCmdModifiersAttribute) as? Int) ?? 0
        var out = ""
        if (mods & 4) != 0 { out += "⌃" }
        if (mods & 2) != 0 { out += "⌥" }
        if (mods & 1) != 0 { out += "⇧" }
        if (mods & 8) == 0 { out += "⌘" }
        return out + key.uppercased()
    }
    let appElem = withAXTimeout(AXUIElementCreateApplication(pid))
    guard let menuBarRef = axValue(appElem, kAXMenuBarAttribute) else {
        emitFailure("Unable to read menu bar for the target application")
    }
    let menuBar = withAXTimeout(menuBarRef as! AXUIElement)
    var collected: [[String: Any]] = []
    func walkMenu(_ elem: AXUIElement, indices: [Int], pathParts: [String], depth: Int) {
        if depth > 6 || collected.count >= 500 { return }
        withAXTimeout(elem)
        let children = (axValue(elem, kAXChildrenAttribute) as? [AXUIElement]) ?? []
        for (idx, child) in children.enumerated() {
            if collected.count >= 500 { break }
            withAXTimeout(child)
            let title = ((axValue(child, kAXTitleAttribute) as? String) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if depth == 0 && idx == 0 && (title.isEmpty || title == "Apple") {
                continue
            }
            let role = (axValue(child, kAXRoleAttribute) as? String) ?? ""
            let enabled = (axValue(child, kAXEnabledAttribute) as? Bool) ?? true
            let nextIndices = indices + [idx]
            let subChildren = (axValue(child, kAXChildrenAttribute) as? [AXUIElement]) ?? []
            if subChildren.isEmpty {
                if role == (kAXMenuItemRole as String) && enabled && !title.isEmpty {
                    let fullPath = pathParts.isEmpty ? title : pathParts.joined(separator: " → ")
                    let id = nextIndices.map(String.init).joined(separator: ".")
                    collected.append([
                        "id": id,
                        "title": title,
                        "path": fullPath,
                        "shortcut": formatShortcut(child),
                    ])
                }
            } else {
                var nextParts = pathParts
                if !title.isEmpty && role != (kAXMenuRole as String) {
                    nextParts.append(title)
                }
                walkMenu(child, indices: nextIndices, pathParts: nextParts, depth: depth + 1)
            }
        }
    }
    walkMenu(menuBar, indices: [], pathParts: [], depth: 0)
    emitSuccess(collected)

case "menu-press":
    guard AXIsProcessTrusted() else {
        emitFailure(
            "Accessibility permission required · enable XCast in System Settings > Privacy & Security > Accessibility",
            permissionDenied: true
        )
    }
    guard args.count >= 4, let pid = Int32(args[2]), pid > 0, pid != getpid() else {
        emitFailure("Valid target application PID and menu path required")
    }
    let pathTokens = args[3].split(separator: ".").compactMap { Int($0) }
    guard !pathTokens.isEmpty && pathTokens.count == args[3].split(separator: ".").count && pathTokens.allSatisfy({ $0 >= 0 }) else {
        emitFailure("Invalid menu item path")
    }
    let expectedTitle = args.count >= 5 ? args[4].trimmingCharacters(in: .whitespacesAndNewlines) : ""
    func axVal(_ elem: AXUIElement, _ attr: String) -> CFTypeRef? {
        var out: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(elem, attr as CFString, &out)
        return err == .success ? out : nil
    }
    let appElem = withAXTimeout(AXUIElementCreateApplication(pid))
    guard let menuBarRef = axVal(appElem, kAXMenuBarAttribute) else {
        emitFailure("Target application menu bar is unavailable")
    }
    var curr = withAXTimeout(menuBarRef as! AXUIElement)
    for idx in pathTokens {
        guard let children = axVal(curr, kAXChildrenAttribute) as? [AXUIElement], idx < children.count else {
            emitFailure("Menu item changed; refresh menu items and try again")
        }
        curr = withAXTimeout(children[idx])
    }
    let actualTitle = ((axVal(curr, kAXTitleAttribute) as? String) ?? "")
        .trimmingCharacters(in: .whitespacesAndNewlines)
    if !expectedTitle.isEmpty && actualTitle != expectedTitle {
        emitFailure("Menu item changed; refresh menu items and try again")
    }
    _ = NSRunningApplication(processIdentifier: pid)?.activate(options: [])
    let pressErr = AXUIElementPerformAction(curr, kAXPressAction as CFString)
    guard pressErr == .success else {
        emitFailure("Failed to trigger menu item (AX error \(pressErr.rawValue))")
    }
    emitSuccess(["title": actualTitle])

case "define-word":
    guard args.count >= 3 else {
        emitFailure("Word is required")
    }
    let word = args[2].trimmingCharacters(in: .whitespacesAndNewlines)
    guard !word.isEmpty && word.count <= 128 else {
        emitFailure("Word must be 1..=128 characters")
    }
    let nsWord = word as NSString
    guard let rawDef = DCSCopyTextDefinition(nil, word as CFString, CFRangeMake(0, nsWord.length))?.takeRetainedValue() as String? else {
        emitFailure("No dictionary definition found")
    }
    let trimmedDef = rawDef.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmedDef.isEmpty else {
        emitFailure("No dictionary definition found")
    }
    var outDef = ""
    var bytes = 0
    for ch in trimmedDef {
        let len = String(ch).utf8.count
        if bytes + len > 32 * 1024 { break }
        outDef.append(ch)
        bytes += len
    }
    emitSuccess(["word": word, "definition": outDef])

case "audio-devices-list":
    func getDefaultDevice(_ selector: AudioObjectPropertySelector) -> AudioObjectID {
        var dev: AudioObjectID = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        var addr = AudioObjectPropertyAddress(
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, &size, &dev)
        return dev
    }
    func hasStreams(_ dev: AudioObjectID, _ scope: AudioObjectPropertyScope) -> Bool {
        var size: UInt32 = 0
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyStreams,
            mScope: scope,
            mElement: kAudioObjectPropertyElementMain
        )
        return AudioObjectGetPropertyDataSize(dev, &addr, 0, nil, &size) == noErr && size > 0
    }
    func getDeviceString(_ dev: AudioObjectID, _ selector: AudioObjectPropertySelector) -> String? {
        var val: Unmanaged<CFString>?
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        var addr = AudioObjectPropertyAddress(
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        let status = withUnsafeMutablePointer(to: &val) { ptr in
            AudioObjectGetPropertyData(dev, &addr, 0, nil, &size, ptr)
        }
        guard status == noErr, let unwrapped = val else { return nil }
        return unwrapped.takeRetainedValue() as String
    }
    var listAddr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDevices,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    var listSize: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(AudioObjectID(kAudioObjectSystemObject), &listAddr, 0, nil, &listSize) == noErr else {
        emitFailure("Failed to query macOS audio devices")
    }
    let count = Int(listSize) / MemoryLayout<AudioObjectID>.size
    var ids = [AudioObjectID](repeating: 0, count: count)
    if count > 0 {
        guard AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &listAddr, 0, nil, &listSize, &ids) == noErr else {
            emitFailure("Failed to read macOS audio devices")
        }
    }
    let defaultOut = getDefaultDevice(kAudioHardwarePropertyDefaultOutputDevice)
    let defaultIn = getDefaultDevice(kAudioHardwarePropertyDefaultInputDevice)
    var rows: [[String: Any]] = []
    for dev in ids {
        let name = getDeviceString(dev, kAudioObjectPropertyName) ?? "Audio Device \(dev)"
        let uid = getDeviceString(dev, kAudioDevicePropertyDeviceUID) ?? String(dev)
        if hasStreams(dev, kAudioDevicePropertyScopeOutput) {
            rows.append([
                "id": Int(dev),
                "uid": uid,
                "name": name,
                "kind": "output",
                "isDefault": dev == defaultOut,
            ])
        }
        if hasStreams(dev, kAudioDevicePropertyScopeInput) {
            rows.append([
                "id": Int(dev),
                "uid": uid,
                "name": name,
                "kind": "input",
                "isDefault": dev == defaultIn,
            ])
        }
    }
    emitSuccess(rows)

case "audio-device-set":
    guard args.count >= 4, let devId = UInt32(args[2]) else {
        emitFailure("Valid audio device ID and kind (output|input) required")
    }
    let kind = args[3]
    let scope: AudioObjectPropertyScope
    let defaultSelector: AudioObjectPropertySelector
    if kind == "output" {
        scope = kAudioDevicePropertyScopeOutput
        defaultSelector = kAudioHardwarePropertyDefaultOutputDevice
    } else if kind == "input" {
        scope = kAudioDevicePropertyScopeInput
        defaultSelector = kAudioHardwarePropertyDefaultInputDevice
    } else {
        emitFailure("Audio device kind must be output or input")
    }
    var streamSize: UInt32 = 0
    var streamAddr = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyStreams,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain
    )
    guard AudioObjectGetPropertyDataSize(devId, &streamAddr, 0, nil, &streamSize) == noErr, streamSize > 0 else {
        emitFailure("Audio device does not support \(kind)")
    }
    var mutableId = devId
    var setAddr = AudioObjectPropertyAddress(
        mSelector: defaultSelector,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    let setErr = AudioObjectSetPropertyData(
        AudioObjectID(kAudioObjectSystemObject),
        &setAddr,
        0,
        nil,
        UInt32(MemoryLayout<AudioObjectID>.size),
        &mutableId
    )
    guard setErr == noErr else {
        emitFailure("Failed to switch \(kind) audio device (CoreAudio error \(setErr))")
    }
    emitSuccess(["id": Int(devId), "kind": kind])

case "share-file":
    guard args.count >= 4 else {
        emitFailure("File path and share service required")
    }
    let path = args[2]
    let serviceNameRaw = args[3]
    guard FileManager.default.fileExists(atPath: path) else {
        emitFailure("File does not exist: \(path)")
    }
    let serviceName: NSSharingService.Name
    switch serviceNameRaw {
    case "airdrop": serviceName = .sendViaAirDrop
    case "mail": serviceName = .composeEmail
    case "messages": serviceName = .composeMessage
    default: emitFailure("Unsupported share service: \(serviceNameRaw)")
    }
    guard let service = NSSharingService(named: serviceName) else {
        emitFailure("Sharing service \(serviceNameRaw) is unavailable on this Mac")
    }
    let url = URL(fileURLWithPath: path)
    guard service.canPerform(withItems: [url]) else {
        emitFailure("Cannot share this item via \(serviceNameRaw)")
    }
    service.perform(withItems: [url])
    RunLoop.main.run(until: Date().addingTimeInterval(0.35))
    emitSuccess(["shared": true])

case "pick-color":
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    app.activate(ignoringOtherApps: true)
    var retainedSampler: NSColorSampler? = NSColorSampler()
    DispatchQueue.main.async {
        retainedSampler?.show { selected in
            retainedSampler = nil
            guard let color = selected else {
                emitSuccess(["cancelled": true])
            }
            let srgb = color.usingColorSpace(.sRGB) ?? color.usingColorSpace(.deviceRGB) ?? color
            let r = Int((max(0.0, min(1.0, srgb.redComponent)) * 255.0).rounded())
            let g = Int((max(0.0, min(1.0, srgb.greenComponent)) * 255.0).rounded())
            let b = Int((max(0.0, min(1.0, srgb.blueComponent)) * 255.0).rounded())
            let a = Int((max(0.0, min(1.0, srgb.alphaComponent)) * 255.0).rounded())
            let hex = a == 255
                ? String(format: "#%02X%02X%02X", r, g, b)
                : String(format: "#%02X%02X%02X%02X", r, g, b, a)
            emitSuccess([
                "cancelled": false,
                "r": r,
                "g": g,
                "b": b,
                "a": a,
                "hex": hex,
            ])
        }
    }
    app.run()

case "confetti":
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    guard let screen = NSScreen.main ?? NSScreen.screens.first else {
        emitSuccess(["completed": true])
    }
    let frame = screen.frame
    let window = NSWindow(
        contentRect: frame,
        styleMask: [.borderless],
        backing: .buffered,
        defer: false
    )
    window.isOpaque = false
    window.backgroundColor = .clear
    window.hasShadow = false
    window.ignoresMouseEvents = true
    window.level = .screenSaver
    window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]

    let rootView = NSView(frame: CGRect(origin: .zero, size: frame.size))
    rootView.wantsLayer = true
    let rootLayer = CALayer()
    rootLayer.frame = rootView.bounds
    rootLayer.backgroundColor = NSColor.clear.cgColor
    rootView.layer = rootLayer
    window.contentView = rootView

    let rectImg = makeConfettiParticleImage(width: 12, height: 7, circle: false)
    let circleImg = makeConfettiParticleImage(width: 9, height: 9, circle: true)
    let palette: [NSColor] = [
        NSColor(srgbRed: 1.00, green: 0.23, blue: 0.19, alpha: 1.0),
        NSColor(srgbRed: 1.00, green: 0.58, blue: 0.00, alpha: 1.0),
        NSColor(srgbRed: 1.00, green: 0.80, blue: 0.00, alpha: 1.0),
        NSColor(srgbRed: 0.20, green: 0.78, blue: 0.35, alpha: 1.0),
        NSColor(srgbRed: 0.00, green: 0.78, blue: 0.75, alpha: 1.0),
        NSColor(srgbRed: 0.00, green: 0.48, blue: 1.00, alpha: 1.0),
        NSColor(srgbRed: 0.69, green: 0.32, blue: 0.87, alpha: 1.0),
        NSColor(srgbRed: 1.00, green: 0.18, blue: 0.33, alpha: 1.0),
    ]

    func makeCells(velocity: CGFloat, velocityRange: CGFloat, longitude: CGFloat, range: CGFloat, yAccel: CGFloat, birth: Float) -> [CAEmitterCell] {
        var cells: [CAEmitterCell] = []
        for (idx, color) in palette.enumerated() {
            let cell = CAEmitterCell()
            cell.contents = (idx % 3 == 0 ? circleImg : rectImg)
            cell.color = color.cgColor
            cell.birthRate = birth
            cell.lifetime = 2.4
            cell.lifetimeRange = 0.5
            cell.velocity = velocity
            cell.velocityRange = velocityRange
            cell.emissionLongitude = longitude
            cell.emissionRange = range
            cell.yAcceleration = yAccel
            cell.spin = 4.2
            cell.spinRange = 6.0
            cell.scale = 1.0
            cell.scaleRange = 0.45
            cell.alphaSpeed = -0.35
            cells.append(cell)
        }
        return cells
    }

    let leftCannon = CAEmitterLayer()
    leftCannon.emitterPosition = CGPoint(x: frame.width * 0.18, y: 0)
    leftCannon.emitterShape = .point
    leftCannon.emitterCells = makeCells(
        velocity: max(700, frame.height * 0.95),
        velocityRange: 260,
        longitude: .pi * 0.38,
        range: .pi * 0.28,
        yAccel: -520,
        birth: 18
    )
    rootLayer.addSublayer(leftCannon)

    let rightCannon = CAEmitterLayer()
    rightCannon.emitterPosition = CGPoint(x: frame.width * 0.82, y: 0)
    rightCannon.emitterShape = .point
    rightCannon.emitterCells = makeCells(
        velocity: max(700, frame.height * 0.95),
        velocityRange: 260,
        longitude: .pi * 0.62,
        range: .pi * 0.28,
        yAccel: -520,
        birth: 18
    )
    rootLayer.addSublayer(rightCannon)

    let topCanopy = CAEmitterLayer()
    topCanopy.emitterPosition = CGPoint(x: frame.width * 0.5, y: frame.height + 10)
    topCanopy.emitterSize = CGSize(width: frame.width * 0.85, height: 1)
    topCanopy.emitterShape = .line
    topCanopy.emitterCells = makeCells(
        velocity: 180,
        velocityRange: 90,
        longitude: -.pi * 0.5,
        range: .pi * 0.3,
        yAccel: -280,
        birth: 10
    )
    rootLayer.addSublayer(topCanopy)

    window.orderFrontRegardless()
    let retainedWindow = window
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) {
        leftCannon.birthRate = 0
        rightCannon.birthRate = 0
        topCanopy.birthRate = 0
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 2.6) {
        retainedWindow.orderOut(nil)
        emitSuccess(["completed": true])
    }
    app.run()

case "reminders-list":
    let mode = (args.count >= 3 ? args[2] : "incomplete").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    let store = EKEventStore()
    ensureRemindersAccess(store)
    let pred: NSPredicate
    if mode == "all" {
        pred = store.predicateForReminders(in: nil)
    } else {
        pred = store.predicateForIncompleteReminders(withDueDateStarting: nil, ending: nil, calendars: nil)
    }
    let sem = DispatchSemaphore(value: 0)
    let box = ResultBox<[EKReminder]>()
    store.fetchReminders(matching: pred) { fetched in
        box.value = fetched ?? []
        sem.signal()
    }
    _ = sem.wait(timeout: .now() + 15)
    let reminders = box.value ?? []
    let iso = ISO8601DateFormatter()
    let sorted = reminders.sorted { a, b in
        if a.isCompleted != b.isCompleted {
            return !a.isCompleted
        }
        let aDue = a.dueDateComponents.flatMap { Calendar.current.date(from: $0) }
        let bDue = b.dueDateComponents.flatMap { Calendar.current.date(from: $0) }
        switch (aDue, bDue) {
        case let (da?, db?):
            if da != db { return da < db }
        case (_?, nil):
            return true
        case (nil, _?):
            return false
        case (nil, nil):
            break
        }
        let aPrio = a.priority == 0 ? 99 : a.priority
        let bPrio = b.priority == 0 ? 99 : b.priority
        if aPrio != bPrio { return aPrio < bPrio }
        return (a.title ?? "").localizedCaseInsensitiveCompare(b.title ?? "") == .orderedAscending
    }
    let rows = sorted.prefix(200).map { reminderToJson($0, iso: iso) }
    emitSuccess(Array(rows))

case "reminders-create":
    let input = readStdinJson()
    let store = EKEventStore()
    ensureRemindersAccess(store)
    let title = (input["title"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if title.isEmpty || title.count > 500 {
        emitFailure("Reminder title must be 1..=500 characters")
    }
    let listName = (input["list"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    var targetCalendar: EKCalendar? = nil
    if !listName.isEmpty {
        targetCalendar = store.calendars(for: .reminder).first {
            $0.title.caseInsensitiveCompare(listName) == .orderedSame && $0.allowsContentModifications
        }
    }
    if targetCalendar == nil {
        targetCalendar = store.defaultCalendarForNewReminders()
            ?? store.calendars(for: .reminder).first { $0.allowsContentModifications }
    }
    guard let calendar = targetCalendar else {
        emitFailure("No writable Reminders list available")
    }
    let rem = EKReminder(eventStore: store)
    rem.calendar = calendar
    rem.title = title
    let notes = (input["notes"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if !notes.isEmpty {
        rem.notes = notes
    }
    if let prio = input["priority"] as? Int {
        rem.priority = max(0, min(9, prio))
    } else if let prioNum = input["priority"] as? NSNumber {
        rem.priority = max(0, min(9, prioNum.intValue))
    }
    if let dueNum = input["dueUnix"] as? NSNumber {
        let dueDate = Date(timeIntervalSince1970: dueNum.doubleValue)
        rem.dueDateComponents = Calendar.current.dateComponents(
            [.year, .month, .day, .hour, .minute, .second],
            from: dueDate
        )
    }
    do {
        try store.save(rem, commit: true)
        let iso = ISO8601DateFormatter()
        emitSuccess(reminderToJson(rem, iso: iso))
    } catch {
        emitFailure("Failed to create reminder: \(error.localizedDescription)")
    }

case "reminders-toggle":
    guard args.count >= 3 else {
        emitFailure("Reminder ID is required")
    }
    let remId = args[2].trimmingCharacters(in: .whitespacesAndNewlines)
    guard !remId.isEmpty && remId.count <= 256 else {
        emitFailure("Valid reminder ID is required")
    }
    let explicitState: Bool?
    if args.count >= 4 {
        let raw = args[3].trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if raw == "true" { explicitState = true }
        else if raw == "false" { explicitState = false }
        else { emitFailure("Completed state must be true or false") }
    } else {
        explicitState = nil
    }
    let store = EKEventStore()
    ensureRemindersAccess(store)
    guard let rem = store.calendarItem(withIdentifier: remId) as? EKReminder else {
        emitFailure("Reminder not found")
    }
    let nextCompleted = explicitState ?? !rem.isCompleted
    rem.isCompleted = nextCompleted
    rem.completionDate = nextCompleted ? Date() : nil
    do {
        try store.save(rem, commit: true)
        emitSuccess([
            "id": rem.calendarItemIdentifier,
            "title": rem.title ?? "",
            "completed": rem.isCompleted,
        ])
    } catch {
        emitFailure("Failed to update reminder: \(error.localizedDescription)")
    }

case "notes-search":
    let query = (args.count >= 3 ? args[2] : "").trimmingCharacters(in: .whitespacesAndNewlines)
    if query.count > 256 {
        emitFailure("Notes query exceeds 256 characters")
    }
    let jxa = """
    function run(argv) {
      var query = (argv[0] || "").trim().toLowerCase();
      var limit = 50;
      var scanLimit = 250;
      var app = Application("Notes");
      var folders = app.folders();
      var results = [];
      var scanned = 0;
      function pushIfMatch(id, name, folderName, plaintext, modDate) {
        var cleanName = String(name || "Untitled Note");
        var cleanBody = String(plaintext || "").replace(/\\s+/g, " ").trim();
        if (query && cleanName.toLowerCase().indexOf(query) === -1 &&
            cleanBody.toLowerCase().indexOf(query) === -1 &&
            folderName.toLowerCase().indexOf(query) === -1) {
          return;
        }
        var modIso = "";
        try { if (modDate && modDate.toISOString) modIso = modDate.toISOString(); } catch (e) {}
        results.push({
          id: String(id || ""),
          name: cleanName,
          folder: folderName,
          snippet: cleanBody.slice(0, 180),
          modified: modIso
        });
      }
      for (var f = 0; f < folders.length && results.length < limit && scanned < scanLimit; f++) {
        var folder = folders[f];
        var folderName = "";
        try { folderName = String(folder.name() || ""); } catch (e) { continue; }
        if (folderName === "Recently Deleted") continue;
        var batchOk = false;
        try {
          var ids = folder.notes.id();
          var names = folder.notes.name();
          var mods = folder.notes.modificationDate();
          var bodies = folder.notes.plaintext();
          batchOk = true;
          for (var i = 0; i < ids.length && results.length < limit && scanned < scanLimit; i++) {
            scanned++;
            pushIfMatch(ids[i], names[i], folderName, bodies[i], mods[i]);
          }
        } catch (e) {}
        if (!batchOk) {
          var notes = [];
          try { notes = folder.notes(); } catch (e) { continue; }
          for (var j = 0; j < notes.length && results.length < limit && scanned < scanLimit; j++) {
            scanned++;
            try {
              var n = notes[j];
              var nBody = "";
              try { nBody = String(n.plaintext() || ""); } catch (e) {}
              pushIfMatch(n.id(), n.name(), folderName, nBody, n.modificationDate());
            } catch (e) {}
          }
        }
      }
      return JSON.stringify(results);
    }
    """
    let res = runProcessWithTimeout(
        executable: "/usr/bin/osascript",
        arguments: ["-l", "JavaScript", "-e", jxa, "--", query],
        timeoutSeconds: 12.0
    )
    if res.timedOut {
        emitFailure("Timed out searching Apple Notes")
    }
    let stderrStr = String(data: res.stderr, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if res.status != 0 {
        let lower = stderrStr.lowercased()
        let denied = lower.contains("-1743") || lower.contains("not authorized") || lower.contains("permission")
        if denied {
            emitFailure(
                "Apple Notes automation permission denied · enable XCast in System Settings > Privacy & Security > Automation",
                permissionDenied: true
            )
        }
        emitFailure(stderrStr.isEmpty ? "Failed to search Apple Notes" : stderrStr)
    }
    guard let parsed = try? JSONSerialization.jsonObject(with: res.stdout) as? [[String: Any]] else {
        emitFailure("Invalid JSON response from Apple Notes")
    }
    emitSuccess(parsed)

case "notes-open":
    guard args.count >= 3 else {
        emitFailure("Note ID is required")
    }
    let noteId = args[2].trimmingCharacters(in: .whitespacesAndNewlines)
    guard !noteId.isEmpty && noteId.count <= 256 && !noteId.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else {
        emitFailure("Valid Apple Note ID is required")
    }
    let script = """
    on run argv
      set targetId to item 1 of argv
      tell application "Notes"
        activate
        show (first note whose id is targetId)
      end tell
    end run
    """
    let res = runProcessWithTimeout(
        executable: "/usr/bin/osascript",
        arguments: ["-e", script, "--", noteId],
        timeoutSeconds: 10.0
    )
    if res.timedOut {
        emitFailure("Timed out opening Apple Note")
    }
    let stderrStr = String(data: res.stderr, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if res.status != 0 {
        let lower = stderrStr.lowercased()
        let denied = lower.contains("-1743") || lower.contains("not authorized") || lower.contains("permission")
        if denied {
            emitFailure(
                "Apple Notes automation permission denied · enable XCast in System Settings > Privacy & Security > Automation",
                permissionDenied: true
            )
        }
        emitFailure(stderrStr.isEmpty ? "Failed to reveal Apple Note" : stderrStr)
    }
    emitSuccess(["opened": true, "id": noteId])

case "dictate-stream":
    let emitQueue = DispatchQueue(label: "dev.xcast.dictate-stream.emit")
    func emitStreamError(_ message: String, permissionDenied: Bool = false, reason: String = "unavailable", locale: String = "") -> Never {
        emitNdjsonLine([
            "type": "error",
            "error": message,
            "permissionDenied": permissionDenied,
            "reason": reason,
            "locale": locale,
            "onDevice": false,
        ], queue: emitQueue)
        exit(0)
    }

    let audioStatus = AVCaptureDevice.authorizationStatus(for: .audio)
    if audioStatus == .denied || audioStatus == .restricted {
        emitStreamError("Microphone permission denied in System Settings", permissionDenied: true, reason: "microphone_denied")
    }
    if audioStatus == .notDetermined {
        let micSem = DispatchSemaphore(value: 0)
        let micBox = ResultBox<Bool>()
        AVCaptureDevice.requestAccess(for: .audio) { granted in
            micBox.value = granted
            micSem.signal()
        }
        _ = micSem.wait(timeout: .now() + 20)
        if micBox.value != true {
            emitStreamError("Microphone permission denied", permissionDenied: true)
        }
    }

    let speechStatus = SFSpeechRecognizer.authorizationStatus()
    if speechStatus == .denied || speechStatus == .restricted {
        emitStreamError("Speech Recognition permission denied in System Settings", permissionDenied: true, reason: "speech_denied")
    }
    if speechStatus == .notDetermined {
        let speechSem = DispatchSemaphore(value: 0)
        let speechBox = ResultBox<SFSpeechRecognizerAuthorizationStatus>()
        SFSpeechRecognizer.requestAuthorization { status in
            speechBox.value = status
            speechSem.signal()
        }
        _ = speechSem.wait(timeout: .now() + 20)
        if speechBox.value != .authorized {
            emitStreamError("Speech Recognition permission denied", permissionDenied: true)
        }
    }

    let (streamPos, streamVocab) = parseDictationArgs(args, startIndex: 2)
    let localeArg = (streamPos.first ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    let recognizerOpt: SFSpeechRecognizer? = localeArg.isEmpty
        ? SFSpeechRecognizer()
        : SFSpeechRecognizer(locale: Locale(identifier: localeArg))
    guard let recognizer = recognizerOpt, recognizer.isAvailable else {
        emitStreamError("Speech recognizer is unavailable on this system", reason: "recognizer_unavailable", locale: localeArg)
    }

    let audioEngine = AVAudioEngine()
    let inputNode = audioEngine.inputNode
    let format = inputNode.outputFormat(forBus: 0)
    guard format.sampleRate > 0 && format.channelCount > 0 else {
        emitStreamError("No active microphone input format detected", reason: "no_audio_input", locale: localeArg)
    }

    let req = SFSpeechAudioBufferRecognitionRequest()
    let onDevice = recognizer.supportsOnDeviceRecognition
    req.requiresOnDeviceRecognition = onDevice
    req.shouldReportPartialResults = true
    if !streamVocab.isEmpty {
        req.contextualStrings = streamVocab
    }

    let state = StreamState()
    let stopSem = DispatchSemaphore(value: 0)
    let finalSem = DispatchSemaphore(value: 0)

    func requestStop() {
        state.lock.lock()
        let already = state.stopping
        state.stopping = true
        state.lock.unlock()
        if !already {
            stopSem.signal()
        }
    }

    signal(SIGTERM, SIG_IGN)
    signal(SIGINT, SIG_IGN)
    let sigQueue = DispatchQueue(label: "dev.xcast.dictate-stream.signals")
    let termSource = DispatchSource.makeSignalSource(signal: SIGTERM, queue: sigQueue)
    termSource.setEventHandler { requestStop() }
    termSource.resume()
    let intSource = DispatchSource.makeSignalSource(signal: SIGINT, queue: sigQueue)
    intSource.setEventHandler { requestStop() }
    intSource.resume()

    DispatchQueue.global(qos: .utility).async {
        let stdinHandle = FileHandle.standardInput
        while true {
            let chunk = stdinHandle.availableData
            if chunk.isEmpty {
                requestStop()
                break
            }
            if let s = String(data: chunk, encoding: .utf8), s.lowercased().contains("stop") {
                requestStop()
                break
            }
        }
    }

    inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
        req.append(buffer)
    }
    audioEngine.prepare()
    do {
        try audioEngine.start()
    } catch {
        inputNode.removeTap(onBus: 0)
        emitStreamError("Failed to start microphone capture: \(error.localizedDescription)")
    }

    emitNdjsonLine(["type": "ready", "onDevice": onDevice], queue: emitQueue)

    let task = recognizer.recognitionTask(with: req) { result, error in
        if let result = result {
            let text = result.bestTranscription.formattedString
            state.lock.lock()
            state.latestText = text
            let shouldEmitPartial = !result.isFinal && text != state.lastPartialEmitted
            if shouldEmitPartial {
                state.lastPartialEmitted = text
            }
            let shouldEmitFinal = result.isFinal && !state.finalEmitted
            if shouldEmitFinal {
                state.finalEmitted = true
            }
            state.lock.unlock()
            if shouldEmitPartial {
                emitNdjsonLine(["type": "partial", "text": text], queue: emitQueue)
            }
            if shouldEmitFinal {
                emitNdjsonLine(["type": "final", "text": text, "onDevice": onDevice], queue: emitQueue)
                finalSem.signal()
                requestStop()
            }
        }
        if let error = error {
            state.lock.lock()
            let wasStopping = state.stopping
            let alreadyFinal = state.finalEmitted
            let currentText = state.latestText.trimmingCharacters(in: .whitespacesAndNewlines)
            if !alreadyFinal {
                state.finalEmitted = true
            }
            state.lock.unlock()
            if !alreadyFinal {
                if wasStopping || !currentText.isEmpty {
                    emitNdjsonLine(["type": "final", "text": currentText, "onDevice": onDevice], queue: emitQueue)
                } else {
                    emitNdjsonLine([
                        "type": "error",
                        "error": error.localizedDescription,
                        "permissionDenied": false,
                    ], queue: emitQueue)
                }
            }
            finalSem.signal()
            requestStop()
        }
    }

    // Hard 5-minute safety cap (300 seconds).
    _ = stopSem.wait(timeout: .now() + .seconds(300))
    audioEngine.stop()
    inputNode.removeTap(onBus: 0)
    req.endAudio()
    _ = finalSem.wait(timeout: .now() + 0.35)
    task.cancel()

    state.lock.lock()
    let emitFinalNow = !state.finalEmitted
    let finalText = state.latestText.trimmingCharacters(in: .whitespacesAndNewlines)
    if emitFinalNow {
        state.finalEmitted = true
    }
    state.lock.unlock()
    if emitFinalNow {
        emitNdjsonLine(["type": "final", "text": finalText, "onDevice": onDevice], queue: emitQueue)
    }
    termSource.cancel()
    intSource.cancel()
    exit(0)

case "selected-text":
    let stdinData = FileHandle.standardInput.readDataToEndOfFile()
    let payload: [String: Any]
    if stdinData.isEmpty {
        payload = [:]
    } else if let obj = try? JSONSerialization.jsonObject(with: stdinData) as? [String: Any] {
        payload = obj
    } else {
        payload = [:]
    }
    let requestedPid = (payload["pid"] as? NSNumber)?.int32Value ?? 0
    let allowCopyFallback = (payload["allowCopyFallback"] as? Bool) ?? false
    let restoreXcastPid = (payload["restoreXcastPid"] as? NSNumber)?.int32Value ?? 0
    let excludePid = (payload["excludePid"] as? NSNumber)?.int32Value ?? 0
    let promptIfUntrusted = (payload["promptIfUntrusted"] as? Bool) ?? false

    func activatePid(_ pid: Int32) {
        guard pid > 0, let app = NSRunningApplication(processIdentifier: pid), !app.isTerminated else { return }
        if #available(macOS 14.0, *) {
            _ = app.activate()
        } else {
            _ = app.activate(options: .activateIgnoringOtherApps)
        }
    }

    func resolveTargetPid(requestedPid: Int32, excludePid: Int32) -> Int32 {
        if requestedPid > 0, requestedPid != excludePid,
           let app = NSRunningApplication(processIdentifier: requestedPid),
           !app.isTerminated {
            return requestedPid
        }
        if let front = NSWorkspace.shared.frontmostApplication,
           front.processIdentifier > 0,
           front.processIdentifier != excludePid {
            return front.processIdentifier
        }
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
        for win in windows {
            let layer = (win[kCGWindowLayer as String] as? NSNumber)?.intValue ?? -1
            let alpha = (win[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 1.0
            guard layer == 0, alpha > 0 else { continue }
            guard let boundsDict = win[kCGWindowBounds as String] as? NSDictionary,
                  let rect = CGRect(dictionaryRepresentation: boundsDict),
                  rect.width >= 50, rect.height >= 50 else { continue }
            guard let ownerPid = (win[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value,
                  ownerPid > 0,
                  ownerPid != excludePid,
                  let app = NSRunningApplication(processIdentifier: ownerPid),
                  !app.isTerminated,
                  app.activationPolicy == .regular else { continue }
            return ownerPid
        }
        return 0
    }

    func axStringAttr(_ elem: AXUIElement, _ attr: String) -> String? {
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(elem, attr as CFString, &raw) == .success else { return nil }
        return raw as? String
    }

    func isSecureFocusedElement(_ elem: AXUIElement) -> Bool {
        axStringAttr(elem, kAXRoleAttribute) == "AXSecureTextField"
            || axStringAttr(elem, kAXSubroleAttribute) == "AXSecureTextField"
    }

    func readAxSelectedText(targetPid: Int32) -> (text: String?, isSecure: Bool) {
        guard AXIsProcessTrusted(), targetPid > 0 else { return (nil, false) }
        let maxBytes = 1_048_576
        var focusedElem: AXUIElement?
        let appElem = withAXTimeout(AXUIElementCreateApplication(targetPid))
        var rawFocused: CFTypeRef?
        if AXUIElementCopyAttributeValue(appElem, kAXFocusedUIElementAttribute as CFString, &rawFocused) == .success,
           let rawFocused {
            focusedElem = (rawFocused as! AXUIElement)
        } else if targetPid == NSWorkspace.shared.frontmostApplication?.processIdentifier {
            let sysElem = withAXTimeout(AXUIElementCreateSystemWide())
            if AXUIElementCopyAttributeValue(sysElem, kAXFocusedUIElementAttribute as CFString, &rawFocused) == .success,
               let rawFocused {
                focusedElem = (rawFocused as! AXUIElement)
            }
        }
        guard let focused = focusedElem else { return (nil, false) }
        withAXTimeout(focused)
        if isSecureFocusedElement(focused) {
            return (nil, true)
        }
        if let selected = axStringAttr(focused, kAXSelectedTextAttribute),
           !selected.isEmpty,
           selected.utf8.count <= maxBytes {
            return (selected, false)
        }
        var rawRange: CFTypeRef?
        if AXUIElementCopyAttributeValue(focused, kAXSelectedTextRangeAttribute as CFString, &rawRange) == .success,
           let rawRange,
           CFGetTypeID(rawRange) == AXValueGetTypeID() {
            let rangeVal = rawRange as! AXValue
            var cfRange = CFRange(location: 0, length: 0)
            if AXValueGetType(rangeVal) == .cfRange,
               AXValueGetValue(rangeVal, .cfRange, &cfRange),
               cfRange.length > 0,
               cfRange.location >= 0 {
                var paramRaw: CFTypeRef?
                if AXUIElementCopyParameterizedAttributeValue(
                    focused,
                    kAXStringForRangeParameterizedAttribute as CFString,
                    rangeVal,
                    &paramRaw
                ) == .success,
                   let ranged = paramRaw as? String,
                   !ranged.isEmpty,
                   ranged.utf8.count <= maxBytes {
                    return (ranged, false)
                }
                if let full = axStringAttr(focused, kAXValueAttribute), !full.isEmpty {
                    let ns = full as NSString
                    if cfRange.location <= ns.length,
                       cfRange.length <= ns.length - cfRange.location {
                        let slice = ns.substring(with: NSRange(location: cfRange.location, length: cfRange.length))
                        if !slice.isEmpty, slice.utf8.count <= maxBytes {
                            return (slice, false)
                        }
                    }
                }
            }
        }
        return (nil, false)
    }

    func restorePasteboard(_ board: NSPasteboard, _ savedItems: [[(NSPasteboard.PasteboardType, Data)]]) {
        board.clearContents()
        if savedItems.isEmpty {
            board.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.RestoredType"))
            board.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.TransientType"))
            return
        }
        var restoredObjects: [NSPasteboardItem] = []
        for (index, pairs) in savedItems.enumerated() {
            let item = NSPasteboardItem()
            for (type, data) in pairs {
                item.setData(data, forType: type)
            }
            if index == 0 {
                item.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.RestoredType"))
                item.setData(Data(), forType: NSPasteboard.PasteboardType("org.nspasteboard.TransientType"))
            }
            restoredObjects.append(item)
        }
        board.writeObjects(restoredObjects)
    }

    let targetPid = resolveTargetPid(requestedPid: requestedPid, excludePid: excludePid)
    var trusted = AXIsProcessTrusted()
    if !trusted {
        if promptIfUntrusted {
            let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
            trusted = AXIsProcessTrustedWithOptions(opts)
        }
        if !trusted {
            emitSuccess(["text": "", "pid": Int(targetPid), "method": "untrusted", "trusted": false])
        }
    }
    let pass1 = readAxSelectedText(targetPid: targetPid)
    if pass1.isSecure {
        emitSuccess(["text": "", "pid": Int(targetPid), "method": "blocked-secure", "trusted": trusted])
    }
    if let text = pass1.text, !text.isEmpty {
        emitSuccess(["text": text, "pid": Int(targetPid), "method": "ax", "trusted": trusted])
    }

    guard allowCopyFallback, trusted, targetPid > 0 else {
        emitSuccess(["text": "", "pid": Int(targetPid), "method": "none", "trusted": trusted])
    }

    let board = NSPasteboard.general
    var savedItems: [[(NSPasteboard.PasteboardType, Data)]] = []
    var totalSavedBytes = 0
    let maxClipboardRestoreBytes = 12_582_912
    var clipboardTooLarge = false
    for item in board.pasteboardItems ?? [] {
        var pairs: [(NSPasteboard.PasteboardType, Data)] = []
        for type in item.types {
            if let data = item.data(forType: type) {
                totalSavedBytes += data.count
                if totalSavedBytes > maxClipboardRestoreBytes {
                    clipboardTooLarge = true
                    break
                }
                pairs.append((type, data))
            }
        }
        if clipboardTooLarge { break }
        if !pairs.isEmpty {
            savedItems.append(pairs)
        }
    }
    if clipboardTooLarge {
        emitSuccess(["text": "", "pid": Int(targetPid), "method": "none", "trusted": trusted])
    }

    let wasFrontmost = NSWorkspace.shared.frontmostApplication?.processIdentifier == targetPid
    if !wasFrontmost {
        activatePid(targetPid)
        var becameFrontmost = false
        for _ in 0..<18 {
            Thread.sleep(forTimeInterval: 0.01)
            if NSWorkspace.shared.frontmostApplication?.processIdentifier == targetPid {
                becameFrontmost = true
                break
            }
        }
        if !becameFrontmost {
            if restoreXcastPid > 0 { activatePid(restoreXcastPid) }
            emitSuccess(["text": "", "pid": Int(targetPid), "method": "none", "trusted": trusted])
        }
    }

    let pass2 = readAxSelectedText(targetPid: targetPid)
    if pass2.isSecure {
        if !wasFrontmost, restoreXcastPid > 0 { activatePid(restoreXcastPid) }
        emitSuccess(["text": "", "pid": Int(targetPid), "method": "blocked-secure", "trusted": trusted])
    }
    if let text = pass2.text, !text.isEmpty {
        if !wasFrontmost, restoreXcastPid > 0 { activatePid(restoreXcastPid) }
        emitSuccess(["text": text, "pid": Int(targetPid), "method": "ax", "trusted": trusted])
    }

    let beforeCount = board.changeCount
    let source = CGEventSource(stateID: .combinedSessionState)
    let keyDown = CGEvent(keyboardEventSource: source, virtualKey: 8, keyDown: true)
    keyDown?.flags = .maskCommand
    let keyUp = CGEvent(keyboardEventSource: source, virtualKey: 8, keyDown: false)
    keyUp?.flags = .maskCommand
    keyDown?.post(tap: .cghidEventTap)
    keyUp?.post(tap: .cghidEventTap)

    var copied = false
    for _ in 0..<22 {
        Thread.sleep(forTimeInterval: 0.01)
        if board.changeCount != beforeCount {
            copied = true
            break
        }
    }

    var capturedText = ""
    if copied {
        let candidate = board.string(forType: .string) ?? ""
        if candidate.utf8.count <= 1_048_576 {
            capturedText = candidate
        }
        restorePasteboard(board, savedItems)
    }

    if !wasFrontmost, restoreXcastPid > 0 {
        activatePid(restoreXcastPid)
    }
    let method = (copied && !capturedText.isEmpty) ? "copy" : "none"
    emitSuccess(["text": capturedText, "pid": Int(targetPid), "method": method, "trusted": trusted])

case "permissions-status":
    let contactsStatus: String
    switch CNContactStore.authorizationStatus(for: .contacts) {
    case .authorized:
        contactsStatus = "granted"
    case .notDetermined:
        contactsStatus = "not_determined"
    default:
        contactsStatus = "denied"
    }

    let calStatus: String
    let rawCal = EKEventStore.authorizationStatus(for: .event)
    if #available(macOS 14.0, *) {
        switch rawCal {
        case .fullAccess, .writeOnly, .authorized:
            calStatus = "granted"
        case .notDetermined:
            calStatus = "not_determined"
        default:
            calStatus = "denied"
        }
    } else {
        switch rawCal {
        case .authorized:
            calStatus = "granted"
        case .notDetermined:
            calStatus = "not_determined"
        default:
            calStatus = "denied"
        }
    }

    let remStatus: String
    let rawRem = EKEventStore.authorizationStatus(for: .reminder)
    if #available(macOS 14.0, *) {
        switch rawRem {
        case .fullAccess, .writeOnly, .authorized:
            remStatus = "granted"
        case .notDetermined:
            remStatus = "not_determined"
        default:
            remStatus = "denied"
        }
    } else {
        switch rawRem {
        case .authorized:
            remStatus = "granted"
        case .notDetermined:
            remStatus = "not_determined"
        default:
            remStatus = "denied"
        }
    }

    let micStatus: String
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized:
        micStatus = "granted"
    case .notDetermined:
        micStatus = "not_determined"
    default:
        micStatus = "denied"
    }

    let speechStatus: String
    switch SFSpeechRecognizer.authorizationStatus() {
    case .authorized:
        speechStatus = "granted"
    case .notDetermined:
        speechStatus = "not_determined"
    default:
        speechStatus = "denied"
    }

    let bookmarksPath = (NSHomeDirectory() as NSString).appendingPathComponent("Library/Safari/Bookmarks.plist")
    let fdaStatus: String
    if !FileManager.default.fileExists(atPath: bookmarksPath) {
        fdaStatus = "not_determined"
    } else {
        let fd = Darwin.open(bookmarksPath, O_RDONLY)
        if fd >= 0 {
            Darwin.close(fd)
            fdaStatus = "granted"
        } else if errno == EPERM || errno == EACCES {
            fdaStatus = "denied"
        } else {
            fdaStatus = "not_determined"
        }
    }

    emitSuccess([
        "accessibility": AXIsProcessTrusted() ? "granted" : "denied",
        "inputMonitoring": CGPreflightListenEventAccess() ? "granted" : "denied",
        "fullDiskAccess": fdaStatus,
        "contacts": contactsStatus,
        "calendars": calStatus,
        "reminders": remStatus,
        "microphone": micStatus,
        "speechRecognition": speechStatus,
        "screenRecording": CGPreflightScreenCaptureAccess() ? "granted" : "denied",
    ])

case "transcode-image":
    guard args.count >= 4 else {
        emitFailure("Input and output image paths are required")
    }
    let inPath = args[2]
    let outPath = args[3]
    let rawFormat = (args.count >= 5 ? args[4] : "png")
        .trimmingCharacters(in: .whitespacesAndNewlines)
        .lowercased()
    let normFormat: String
    let destType: CFString
    let mimeType: String
    switch rawFormat {
    case "png":
        normFormat = "png"
        destType = "public.png" as CFString
        mimeType = "image/png"
    case "jpeg", "jpg":
        normFormat = "jpeg"
        destType = "public.jpeg" as CFString
        mimeType = "image/jpeg"
    default:
        emitFailure("Output image format must be png or jpeg")
    }

    let requestedMaxDim = args.count >= 6 ? (Int(args[5]) ?? 2048) : 2048
    let maxDim = max(64, min(requestedMaxDim, 4096))
    let maxInputBytes = 25 * 1024 * 1024
    let maxOutputBytes = 5 * 1024 * 1024
    let maxSourceDimension = 16_384
    let maxSourcePixels = 64_000_000

    let inputData: Data
    switch readRegularFileBounded(path: inPath, maxBytes: maxInputBytes) {
    case .success(let d):
        inputData = d
    case .failure(let err):
        emitFailure(err.localizedDescription)
    }

    let sourceOptions: [CFString: Any] = [kCGImageSourceShouldCache: false]
    guard let source = CGImageSourceCreateWithData(inputData as CFData, sourceOptions as CFDictionary),
          CGImageSourceGetCount(source) >= 1 else {
        emitFailure("Unable to decode image source")
    }

    let allowedSourceTypes: Set<String> = [
        "public.heic",
        "public.heif",
        "public.heifs",
        "public.heics",
        "public.avci",
        "public.png",
        "public.jpeg",
        "public.tiff",
        "public.webp",
        "com.compuserve.gif",
        "com.microsoft.bmp",
    ]
    guard let srcType = CGImageSourceGetType(source) as String?,
          allowedSourceTypes.contains(srcType.lowercased()) else {
        emitFailure("Unsupported source image type")
    }

    guard let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
          let rawWidth = (props[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue,
          let rawHeight = (props[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue,
          rawWidth > 0, rawHeight > 0 else {
        emitFailure("Unable to determine source image dimensions")
    }
    guard rawWidth <= maxSourceDimension && rawHeight <= maxSourceDimension
            && Int64(rawWidth) * Int64(rawHeight) <= Int64(maxSourcePixels) else {
        emitFailure("Source image dimensions exceed safety cap")
    }

    let initialTargetDim = max(1, min(maxDim, max(rawWidth, rawHeight)))
    var candidateDims = [initialTargetDim]
    for fallback in [1536, 1024, 768, 512] where fallback < initialTargetDim {
        candidateDims.append(fallback)
    }

    var encodedData: Data? = nil
    var finalWidth = 0
    var finalHeight = 0

    for targetDim in candidateDims {
        let thumbOptions: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: targetDim,
            kCGImageSourceShouldCacheImmediately: true,
        ]
        guard let cgImage = CGImageSourceCreateThumbnailAtIndex(source, 0, thumbOptions as CFDictionary) else {
            emitFailure("Failed to decode image pixels")
        }
        guard let outMutable = CFDataCreateMutable(kCFAllocatorDefault, 0),
              let dest = CGImageDestinationCreateWithData(outMutable, destType, 1, nil) else {
            emitFailure("Failed to initialize image encoder")
        }
        var destProps: [CFString: Any] = [:]
        if normFormat == "jpeg" {
            destProps[kCGImageDestinationLossyCompressionQuality] = 0.88
        }
        CGImageDestinationAddImage(dest, cgImage, destProps.isEmpty ? nil : destProps as CFDictionary)
        guard CGImageDestinationFinalize(dest) else {
            emitFailure("Failed to encode transcoded image")
        }
        let candidate = outMutable as Data
        if !candidate.isEmpty && candidate.count <= maxOutputBytes {
            encodedData = candidate
            finalWidth = cgImage.width
            finalHeight = cgImage.height
            break
        }
    }

    guard let finalData = encodedData else {
        emitFailure("Transcoded image exceeded 5 MiB limit")
    }
    switch writeNewPrivateFileNoFollow(path: outPath, data: finalData) {
    case .success:
        emitSuccess([
            "path": outPath,
            "format": normFormat,
            "mimeType": mimeType,
            "width": finalWidth,
            "height": finalHeight,
            "bytes": finalData.count,
        ])
    case .failure(let err):
        emitFailure(err.localizedDescription)
    }

case "pick-screen-element":
    let payload = readStdinJson()
    let includeScreenshot = (payload["includeScreenshot"] as? Bool) ?? false
    let promptIfUntrusted = (payload["promptIfUntrusted"] as? Bool) ?? false
    var trusted = AXIsProcessTrusted()
    if !trusted && promptIfUntrusted {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        trusted = AXIsProcessTrustedWithOptions(opts)
    }
    if !trusted {
        emitFailure("Accessibility permission is required to inspect screen elements")
    }

    func elementString(_ elem: AXUIElement, _ attr: String) -> String {
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(elem, attr as CFString, &raw) == .success,
              let s = raw as? String else {
            return ""
        }
        return s
    }

    func elementFrame(_ elem: AXUIElement) -> CGRect? {
        var posRef: CFTypeRef?
        var sizeRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(elem, kAXPositionAttribute as CFString, &posRef) == .success,
              AXUIElementCopyAttributeValue(elem, kAXSizeAttribute as CFString, &sizeRef) == .success,
              let posVal = posRef,
              let sizeVal = sizeRef,
              CFGetTypeID(posVal) == AXValueGetTypeID(),
              CFGetTypeID(sizeVal) == AXValueGetTypeID() else {
            return nil
        }
        var pt = CGPoint.zero
        var sz = CGSize.zero
        guard AXValueGetValue(posVal as! AXValue, .cgPoint, &pt),
              AXValueGetValue(sizeVal as! AXValue, .cgSize, &sz) else {
            return nil
        }
        return CGRect(origin: pt, size: sz)
    }

    let mouse = NSEvent.mouseLocation
    let primaryHeight = NSScreen.screens.first?.frame.height ?? 0
    let cgX = Float(mouse.x)
    let cgY = Float(primaryHeight > 0 ? primaryHeight - mouse.y : mouse.y)
    let sys = withAXTimeout(AXUIElementCreateSystemWide())
    var hitRef: AXUIElement?
    guard AXUIElementCopyElementAtPosition(sys, cgX, cgY, &hitRef) == .success,
          let hitElem = hitRef else {
        emitFailure("No accessible screen element found under cursor")
    }
    withAXTimeout(hitElem)

    var pid: pid_t = 0
    AXUIElementGetPid(hitElem, &pid)
    let runningApp = pid > 0 ? NSRunningApplication(processIdentifier: pid) : nil
    let appName = runningApp?.localizedName ?? ""
    let bundleId = runningApp?.bundleIdentifier ?? ""

    // Fail-closed password field guard across element + up to 6 ancestors.
    var cursor: AXUIElement? = hitElem
    var isSecure = false
    for _ in 0..<7 {
        guard let node = cursor else { break }
        let r = elementString(node, kAXRoleAttribute)
        let sr = elementString(node, kAXSubroleAttribute)
        if r == "AXSecureTextField" || sr == "AXSecureTextField" {
            isSecure = true
            break
        }
        var parentRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(node, kAXParentAttribute as CFString, &parentRef) == .success,
           let parent = parentRef {
            let parentElem = parent as! AXUIElement
            withAXTimeout(parentElem)
            cursor = parentElem
        } else {
            cursor = nil
        }
    }

    if isSecure {
        emitSuccess([
            "blockedSecureField": true,
            "appName": appName,
            "bundleId": bundleId,
            "pid": Int(pid),
            "role": "AXSecureTextField",
            "subrole": "",
            "title": "",
            "description": "",
            "value": "",
            "frame": NSNull(),
            "screenshotPath": NSNull(),
            "screenshotError": NSNull(),
        ])
    }

    let role = elementString(hitElem, kAXRoleAttribute)
    let subrole = elementString(hitElem, kAXSubroleAttribute)
    let title = String(elementString(hitElem, kAXTitleAttribute).prefix(512))
    let desc = String(elementString(hitElem, kAXDescriptionAttribute).prefix(1024))
    let rawValue = elementString(hitElem, kAXValueAttribute)
    let valueText = String(rawValue.prefix(4096))
    let frame = elementFrame(hitElem)
    var frameObj: Any = NSNull()
    var screenshotPath: Any = NSNull()
    var screenshotError: Any = NSNull()

    if let rect = frame {
        frameObj = [
            "x": rect.origin.x,
            "y": rect.origin.y,
            "width": rect.size.width,
            "height": rect.size.height,
        ]
        if includeScreenshot
            && rect.size.width >= 8 && rect.size.height >= 8
            && rect.size.width <= 4096 && rect.size.height <= 4096 {
            if !CGPreflightScreenCaptureAccess() {
                screenshotError = "Screen Recording permission is required for element screenshots"
            } else {
                let tmpPath = NSTemporaryDirectory() + "xcast-element-\(UUID().uuidString).png"
                let proc = Process()
                proc.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
                let region = "\(Int(rect.origin.x.rounded())),\(Int(rect.origin.y.rounded())),\(Int(rect.size.width.rounded())),\(Int(rect.size.height.rounded()))"
                proc.arguments = ["-x", "-R", region, tmpPath]
                let sem = DispatchSemaphore(value: 0)
                proc.terminationHandler = { _ in sem.signal() }
                do {
                    try proc.run()
                    if sem.wait(timeout: .now() + 3.0) == .timedOut {
                        proc.terminate()
                        screenshotError = "Element screenshot timed out"
                    } else if proc.terminationStatus == 0 {
                        var st = stat()
                        if lstat(tmpPath, &st) == 0 && (st.st_mode & S_IFMT) == S_IFREG && st.st_size > 0 && st.st_size <= 2 * 1024 * 1024 {
                            _ = chmod(tmpPath, 0o600)
                            screenshotPath = tmpPath
                        } else {
                            unlink(tmpPath)
                            screenshotError = "Element screenshot rejected (invalid or > 2 MiB)"
                        }
                    } else {
                        unlink(tmpPath)
                        screenshotError = "Element screenshot capture failed"
                    }
                } catch {
                    screenshotError = "Element screenshot unavailable: \(error.localizedDescription)"
                }
            }
        }
    }

    emitSuccess([
        "blockedSecureField": false,
        "appName": appName,
        "bundleId": bundleId,
        "pid": Int(pid),
        "role": role,
        "subrole": subrole,
        "title": title,
        "description": desc,
        "value": valueText,
        "frame": frameObj,
        "screenshotPath": screenshotPath,
        "screenshotError": screenshotError,
    ])

default:
    emitFailure("Unknown native_apple subcommand: \(args[1])")
}
