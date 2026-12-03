import SwiftUI
import XCastMobileCore
import XCastMobileUI

@main
@MainActor
struct XCastMobileApp: App {
    @StateObject private var viewModel = XCastMobileHomeViewModel(
        store: XCastMobileStore.appGroupStore()
            ?? XCastMobileStore(
                baseDirectory: FileManager.default
                    .urls(for: .applicationSupportDirectory, in: .userDomainMask)
                    .first!
                    .appendingPathComponent("XCast", isDirectory: true)
            )
    )

    var body: some Scene {
        WindowGroup {
            XCastMobileHomeView(viewModel: viewModel)
                .onOpenURL { url in
                    if let request = try? KeyboardTextEngine.parseHandoffURL(url) {
                        viewModel.query = request.text
                        viewModel.statusMessage = "Handoff: \(request.action.rawValue)"
                        viewModel.reload()
                    }
                }
        }
    }
}
