import AppKit
@preconcurrency import ApplicationServices
@preconcurrency import AVFoundation
@preconcurrency import Contacts
@preconcurrency import CoreAudio
@preconcurrency import CoreServices
@preconcurrency import EventKit
import Foundation
@preconcurrency import PDFKit
@preconcurrency import Speech
@preconcurrency import Vision

final class ResultBox<T>: @unchecked Sendable {
    var value: T?
    var error: Error?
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
    let seconds = min(max(Int(args.count >= 3 ? args[2] : "8") ?? 8, 2), 30)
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
    let appElem = AXUIElementCreateApplication(pid)
    guard let menuBarRef = axValue(appElem, kAXMenuBarAttribute) else {
        emitFailure("Unable to read menu bar for the target application")
    }
    let menuBar = menuBarRef as! AXUIElement
    var collected: [[String: Any]] = []
    func walkMenu(_ elem: AXUIElement, indices: [Int], pathParts: [String], depth: Int) {
        if depth > 6 || collected.count >= 500 { return }
        let children = (axValue(elem, kAXChildrenAttribute) as? [AXUIElement]) ?? []
        for (idx, child) in children.enumerated() {
            if collected.count >= 500 { break }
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
    let appElem = AXUIElementCreateApplication(pid)
    guard let menuBarRef = axVal(appElem, kAXMenuBarAttribute) else {
        emitFailure("Target application menu bar is unavailable")
    }
    var curr = menuBarRef as! AXUIElement
    for idx in pathTokens {
        guard let children = axVal(curr, kAXChildrenAttribute) as? [AXUIElement], idx < children.count else {
            emitFailure("Menu item changed; refresh menu items and try again")
        }
        curr = children[idx]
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

default:
    emitFailure("Unknown native_apple subcommand: \(args[1])")
}
