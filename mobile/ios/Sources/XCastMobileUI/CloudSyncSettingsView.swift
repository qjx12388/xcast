#if canImport(SwiftUI)
import SwiftUI
import XCastMobileCore
#if canImport(AuthenticationServices) && os(iOS)
@preconcurrency import AuthenticationServices
#endif
#if canImport(UIKit)
import UIKit
#endif

@MainActor
public final class CloudSyncSettingsViewModel: ObservableObject {
    @Published public var serverURLInput: String = ""
    @Published public var emailInput: String = ""
    @Published public var passwordInput: String = ""
    @Published public var totpInput: String = ""
    @Published public var teamIDInput: String = ""
    @Published public var recoveryKeyInput: String = ""
    @Published public var exportedKeyOnce: String?
    @Published public var isSignedIn: Bool = false
    @Published public var encryptionEnabled: Bool = false
    @Published public var keyVerified: Bool = false
    @Published public var keyID: String?
    @Published public var sessions: [MobileSessionInfo] = []
    @Published public var enabledExtendedCollections: Set<String> = []
    @Published public var showRotateConfirm: Bool = false
    @Published public var showWipeConfirm: Bool = false
    @Published public var statusText: String = "Local data works offline without an account."
    @Published public var busy: Bool = false

    private let client: XCastSyncClient
    private let onSynced: @MainActor () -> Void

    public init(client: XCastSyncClient, onSynced: @escaping @MainActor () -> Void) {
        self.client = client
        self.onSynced = onSynced
    }

    public func refresh() async {
        do {
            let config = try await client.loadConfig()
            if !config.serverURL.isEmpty {
                serverURLInput = config.serverURL
            }
            if !config.teamID.isEmpty {
                teamIDInput = config.teamID
            }
            enabledExtendedCollections = config.enabledExtendedCollections
            isSignedIn = try await client.hasSession()
            if isSignedIn {
                let st = try await client.encryptionStatus()
                encryptionEnabled = st.enabled
                keyVerified = st.keyVerified
                keyID = st.keyID
            } else {
                encryptionEnabled = false
                keyVerified = false
                keyID = nil
                sessions = []
            }
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func saveServerURL() async {
        busy = true
        defer { busy = false }
        do {
            let url = try await client.setServerURL(serverURLInput)
            serverURLInput = url.absoluteString
            statusText = "Saved server URL: \(url.absoluteString)"
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func loginWithPassword() async {
        busy = true
        defer {
            passwordInput = ""
            totpInput = ""
            busy = false
        }
        do {
            _ = try await client.setServerURL(serverURLInput)
            try await client.loginWithPassword(
                email: emailInput,
                password: passwordInput,
                totpCode: totpInput.isEmpty ? nil : totpInput
            )
            statusText = "Signed in successfully."
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
    }

    private func signInWithWebSSO(
        successMessage: String,
        start: (String) async throws -> MobileOIDCStartResult,
        complete: (String, URL, String) async throws -> Void
    ) async {
        #if canImport(AuthenticationServices) && os(iOS)
        busy = true
        defer { busy = false }
        do {
            _ = try await client.setServerURL(serverURLInput)
            let started = try await start(teamIDInput)
            let callbackURL = try await WebAuthCoordinator.authenticate(
                url: started.authorizationURL,
                callbackScheme: "xcast"
            )
            try await complete(teamIDInput, callbackURL, started.state)
            statusText = successMessage
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
        #else
        statusText = "Interactive SSO browser login requires iOS."
        #endif
    }

    public func signInWithOIDC() async {
        await signInWithWebSSO(
            successMessage: "Signed in via SSO successfully.",
            start: { try await client.startOIDCLogin(teamID: $0, redirectURI: "xcast://oauth") },
            complete: { try await client.completeOIDCLogin(teamID: $0, callbackURL: $1, expectedState: $2) }
        )
    }

    public func signInWithSAML() async {
        await signInWithWebSSO(
            successMessage: "Signed in via SAML SSO successfully.",
            start: { try await client.startSAMLLogin(teamID: $0, redirectURI: "xcast://oauth") },
            complete: { try await client.completeSAMLLogin(teamID: $0, callbackURL: $1, expectedState: $2) }
        )
    }

    public func logout() async {
        busy = true
        defer { busy = false }
        await client.logout()
        exportedKeyOnce = nil
        statusText = "Logged out; local data on this device was preserved."
        await refresh()
    }

    public func syncNow() async {
        busy = true
        defer { busy = false }
        do {
            let report = try await client.syncNow()
            statusText = "Sync complete (downloaded: \(report.downloaded), uploaded: \(report.uploaded))"
            onSynced()
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func enableE2EE() async {
        busy = true
        defer { busy = false }
        do {
            let key = try await client.enableEncryption()
            exportedKeyOnce = key
            statusText = "E2EE enabled. Back up your recovery key safely."
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func importRecoveryKey() async {
        busy = true
        let keyText = recoveryKeyInput
        recoveryKeyInput = ""
        defer { busy = false }
        do {
            try await client.importRecoveryKey(keyText)
            statusText = "Recovery key imported and verified."
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func exportRecoveryKey() async {
        busy = true
        defer { busy = false }
        do {
            exportedKeyOnce = try await client.exportRecoveryKey()
            statusText = "Recovery key unlocked below; clear once saved."
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func rotateRecoveryKey() async {
        busy = true
        defer { busy = false }
        do {
            let result = try await client.rotateRecoveryKey()
            exportedKeyOnce = result.recoveryKey
            statusText = "Recovery key rotated (\(result.reencryptedCount) items re-encrypted). Back up the new key below."
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func wipeCloudSync() async {
        busy = true
        defer { busy = false }
        do {
            try await client.wipeCloudSync()
            exportedKeyOnce = nil
            statusText = "Cloud sync data wiped; local data on this device was preserved."
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func loadSessions() async {
        busy = true
        defer { busy = false }
        do {
            sessions = try await client.listSessions()
            statusText = "Loaded \(sessions.count) device session(s)."
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func revokeSession(id: String) async {
        busy = true
        defer { busy = false }
        do {
            try await client.revokeSession(id: id)
            sessions = try await client.listSessions()
            statusText = "Session revoked."
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func revokeOtherSessions() async {
        busy = true
        defer { busy = false }
        do {
            try await client.revokeOtherSessions()
            sessions = try await client.listSessions()
            statusText = "Revoked all other device sessions."
        } catch {
            statusText = error.localizedDescription
        }
    }

    public func toggleExtendedCollection(_ collection: String, enabled: Bool) async {
        do {
            try await client.setExtendedCollectionEnabled(collection, enabled: enabled)
            enabledExtendedCollections = try await client.loadConfig().enabledExtendedCollections
        } catch {
            statusText = error.localizedDescription
        }
    }
}

public struct CloudSyncSettingsView: View {
    @ObservedObject var viewModel: CloudSyncSettingsViewModel
    @Environment(\.dismiss) private var dismiss

    public init(viewModel: CloudSyncSettingsViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(viewModel.statusText)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    if let keyID = viewModel.keyID {
                        Text("Key ID: \(keyID) (\(viewModel.keyVerified ? "verified" : "verification needed"))")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                } header: {
                    Text("Account & E2EE Sync Status")
                }

                Section("Cloud Server Origin") {
                    TextField("https://cloud.example", text: $viewModel.serverURLInput)
                        .autocorrectionDisabled()
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                        #endif
                    Button("Save Server URL") {
                        Task { await viewModel.saveServerURL() }
                    }
                    .disabled(viewModel.busy)
                }

                if !viewModel.isSignedIn {
                    Section("Password & 2FA Login") {
                        TextField("Email", text: $viewModel.emailInput)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            .keyboardType(.emailAddress)
                            #endif
                        SecureField("Password", text: $viewModel.passwordInput)
                        TextField("2FA Code (optional)", text: $viewModel.totpInput)
                        Button("Sign In") {
                            Task { await viewModel.loginWithPassword() }
                        }
                        .disabled(viewModel.busy)
                    }

                    Section("Enterprise OIDC SSO (PKCE)") {
                        TextField("Team ID (UUID)", text: $viewModel.teamIDInput)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            #endif
                        Button("Sign in with SSO (OIDC)") {
                            Task { await viewModel.signInWithOIDC() }
                        }
                        .disabled(viewModel.busy)

                        Button("Sign in with SSO (SAML)") {
                            Task { await viewModel.signInWithSAML() }
                        }
                        .disabled(viewModel.busy)
                    }
                } else {
                    Section("Synchronization & Recovery Key") {
                        Button("Sync Now") {
                            Task { await viewModel.syncNow() }
                        }
                        .disabled(viewModel.busy)

                        if !viewModel.encryptionEnabled {
                            Button("Enable E2EE") {
                                Task { await viewModel.enableE2EE() }
                            }
                            .disabled(viewModel.busy)
                        } else {
                            Button("Export Recovery Key") {
                                Task { await viewModel.exportRecoveryKey() }
                            }
                            .disabled(viewModel.busy)

                            Button("Rotate Recovery Key") {
                                viewModel.showRotateConfirm = true
                            }
                            .disabled(viewModel.busy)

                            Button("Wipe Cloud Sync Data", role: .destructive) {
                                viewModel.showWipeConfirm = true
                            }
                            .disabled(viewModel.busy)
                        }

                        SecureField("Import Base64 Recovery Key", text: $viewModel.recoveryKeyInput)
                        Button("Import Recovery Key") {
                            Task { await viewModel.importRecoveryKey() }
                        }
                        .disabled(viewModel.busy)

                        if let exported = viewModel.exportedKeyOnce {
                            VStack(alignment: .leading, spacing: 6) {
                                Text("One-time recovery key backup:")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                Text(exported)
                                    .font(.caption.monospaced())
                                    .textSelection(.enabled)
                                HStack {
                                    #if canImport(UIKit)
                                    Button("Copy Key") {
                                        UIPasteboard.general.string = exported
                                    }
                                    #endif
                                    Button("Hide") {
                                        viewModel.exportedKeyOnce = nil
                                    }
                                }
                            }
                        }

                        Button("Log Out", role: .destructive) {
                            Task { await viewModel.logout() }
                        }
                        .disabled(viewModel.busy)
                    }

                    Section("Extended Sync Categories (Opt-In)") {
                        ForEach(XCastSyncClient.extendedSyncCollections, id: \.self) { collection in
                            Toggle(
                                collection,
                                isOn: Binding(
                                    get: { viewModel.enabledExtendedCollections.contains(collection) },
                                    set: { newValue in
                                        Task { await viewModel.toggleExtendedCollection(collection, enabled: newValue) }
                                    }
                                )
                            )
                        }
                    }

                    Section("Device Sessions") {
                        Button("Refresh Sessions") {
                            Task { await viewModel.loadSessions() }
                        }
                        .disabled(viewModel.busy)

                        ForEach(viewModel.sessions) { sess in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(sess.current ? "\(sess.deviceName) (This Device)" : sess.deviceName)
                                        .font(.subheadline)
                                    Text(sess.revokedAt != nil ? "Revoked" : "Expires: \(sess.expiresAt)")
                                        .font(.caption2)
                                        .foregroundStyle(.secondary)
                                }
                                Spacer()
                                if !sess.current && sess.revokedAt == nil {
                                    Button("Revoke", role: .destructive) {
                                        Task { await viewModel.revokeSession(id: sess.id) }
                                    }
                                    .disabled(viewModel.busy)
                                }
                            }
                        }

                        if viewModel.sessions.contains(where: { !$0.current && $0.revokedAt == nil }) {
                            Button("Revoke All Other Sessions", role: .destructive) {
                                Task { await viewModel.revokeOtherSessions() }
                            }
                            .disabled(viewModel.busy)
                        }
                    }
                }
            }
            .navigationTitle("Cloud Sync")
            .alert("Rotate E2EE Recovery Key?", isPresented: $viewModel.showRotateConfirm) {
                Button("Rotate Key", role: .destructive) {
                    Task { await viewModel.rotateRecoveryKey() }
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("All synced collections will be re-encrypted with a new recovery key and other device sessions will require re-authentication.")
            }
            .alert("Wipe Cloud Sync Data?", isPresented: $viewModel.showWipeConfirm) {
                Button("Wipe Cloud Data", role: .destructive) {
                    Task { await viewModel.wipeCloudSync() }
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("Encrypted data on the cloud server will be deleted. Notes, snippets, and quicklinks on this device remain intact.")
            }
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .task {
                await viewModel.refresh()
            }
        }
    }
}

#if canImport(AuthenticationServices) && os(iOS)
@MainActor
private enum WebAuthCoordinator {
    static func authenticate(url: URL, callbackScheme: String) async throws -> URL {
        try await withCheckedThrowingContinuation { continuation in
            let provider = PresentationProvider()
            let session = ASWebAuthenticationSession(
                url: url,
                callbackURLScheme: callbackScheme
            ) { callbackURL, error in
                withExtendedLifetime(provider) {
                    if let error {
                        continuation.resume(throwing: error)
                    } else if let callbackURL {
                        continuation.resume(returning: callbackURL)
                    } else {
                        continuation.resume(throwing: XCastSyncClientError.invalidOIDCResponse("OIDC cancelled"))
                    }
                }
            }
            session.presentationContextProvider = provider
            session.prefersEphemeralWebBrowserSession = false
            if !session.start() {
                continuation.resume(throwing: XCastSyncClientError.invalidOIDCResponse("Unable to start browser authentication"))
            }
        }
    }

    private final class PresentationProvider: NSObject, ASWebAuthenticationPresentationContextProviding {
        func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
            let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            return scenes.first?.windows.first(where: \.isKeyWindow)
                ?? scenes.first?.windows.first
                ?? ASPresentationAnchor()
        }
    }
}
#endif
#endif
