import UIKit
import XCastMobileCore
import XCastMobileUI

@MainActor
final class ShareViewController: UIViewController {
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        let items = extensionContext?.inputItems as? [NSExtensionItem] ?? []
        let store = XCastMobileStore.appGroupStore()
            ?? XCastMobileStore(
                baseDirectory: FileManager.default
                    .urls(for: .applicationSupportDirectory, in: .userDomainMask)
                    .first!
                    .appendingPathComponent("XCast", isDirectory: true)
            )
        Task { @MainActor [weak self] in
            _ = await XCastShareExtensionProcessor.ingestExtensionItems(items, store: store)
            self?.extensionContext?.completeRequest(returningItems: nil)
        }
    }
}
