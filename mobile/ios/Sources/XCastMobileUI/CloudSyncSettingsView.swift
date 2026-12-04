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

    public func signInWithOIDC() async {
        #if canImport(AuthenticationServices) && os(iOS)
        busy = true
        defer { busy = false }
        do {
            _ = try await client.setServerURL(serverURLInput)
            let start = try await client.startOIDCLogin(teamID: teamIDInput, redirectURI: "xcast://oauth")
            let callbackURL = try await WebAuthCoordinator.authenticate(
                url: start.authorizationURL,
                callbackScheme: "xcast"
            )
            try await client.completeOIDCLogin(
                teamID: teamIDInput,
                callbackURL: callbackURL,
                expectedState: start.state
            )
            statusText = "Signed in via SSO successfully."
            await refresh()
        } catch {
            statusText = error.localizedDescription
        }
        #else
        statusText = "Interactive OIDC browser login requires iOS."
        #endif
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
                }
            }
            .navigationTitle("Cloud Sync")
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
