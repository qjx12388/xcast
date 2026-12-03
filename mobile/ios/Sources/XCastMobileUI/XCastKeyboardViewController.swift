#if os(iOS) && canImport(UIKit)
import UIKit
import XCastMobileCore

@MainActor
open class XCastKeyboardViewController: UIInputViewController {
    private let bannerLabel = UILabel()
    private let suggestionStack = UIStackView()
    private let snippetsButton = UIButton(type: .system)
    private let aiButton = UIButton(type: .system)
    private let dictateButton = UIButton(type: .system)
    private var currentSuggestions: [String] = []
    private var activePrefix: String = ""

    public private(set) var currentPolicy: KeyboardSurfacePolicy = KeyboardSurfacePolicy.forContext(
        KeyboardContext(isSecureField: false, hasFullAccess: false)
    )

    public override func viewDidLoad() {
        super.viewDidLoad()
        setupViews()
        refreshContextPolicy()
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        refreshContextPolicy()
    }

    public override func textDidChange(_ textInput: (any UITextInput)?) {
        super.textDidChange(textInput)
        refreshContextPolicy()
    }

    private func setupViews() {
        view.backgroundColor = .secondarySystemBackground
        let root = UIStackView()
        root.axis = .vertical
        root.spacing = 8
        root.translatesAutoresizingMaskIntoConstraints = false

        bannerLabel.font = .preferredFont(forTextStyle: .caption1)
        bannerLabel.textColor = .secondaryLabel
        bannerLabel.numberOfLines = 1
        bannerLabel.isAccessibilityElement = true

        suggestionStack.axis = .horizontal
        suggestionStack.spacing = 6
        suggestionStack.distribution = .fillEqually

        snippetsButton.setTitle("Snippets", for: .normal)
        snippetsButton.accessibilityLabel = "Insert offline snippet"
        snippetsButton.addTarget(self, action: #selector(handleSnippetTap), for: .touchUpInside)

        aiButton.setTitle("AI Rewrite", for: .normal)
        aiButton.accessibilityLabel = "Hand off text to XCast AI"
        aiButton.addTarget(self, action: #selector(handleAIHandoffTap), for: .touchUpInside)

        dictateButton.setTitle("Dictate", for: .normal)
        dictateButton.accessibilityLabel = "Open XCast app for dictation"
        dictateButton.addTarget(self, action: #selector(handleDictateHandoffTap), for: .touchUpInside)

        let actions = UIStackView(arrangedSubviews: [snippetsButton, aiButton, dictateButton])
        actions.axis = .horizontal
        actions.spacing = 8
        actions.distribution = .fillEqually

        root.addArrangedSubview(bannerLabel)
        root.addArrangedSubview(suggestionStack)
        root.addArrangedSubview(actions)

        view.addSubview(root)
        NSLayoutConstraint.activate([
            root.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            root.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
            root.topAnchor.constraint(equalTo: view.topAnchor, constant: 6),
            root.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -6),
        ])
    }

    public func currentKeyboardContext() -> KeyboardContext {
        let isSecure = textDocumentProxy.isSecureTextEntry ?? false
        let locale = textDocumentProxy.documentInputMode?.primaryLanguage ?? "en-US"
        return KeyboardContext(
            isSecureField: isSecure,
            hasFullAccess: hasFullAccess,
            locale: locale
        )
    }

    public func refreshContextPolicy() {
        let ctx = currentKeyboardContext()
        let policy = KeyboardSurfacePolicy.forContext(ctx)
        currentPolicy = policy

        snippetsButton.isHidden = !policy.allowSnippets
        aiButton.isHidden = !policy.allowAIHandoff
        dictateButton.isHidden = !policy.allowDictationHandoff
        suggestionStack.isHidden = !policy.allowSuggestions

        if ctx.isSecureField {
            bannerLabel.text = "Secure field: snippets, AI, dictation & learning disabled"
        } else if !ctx.hasFullAccess {
            bannerLabel.text = "Offline mode: snippets/emoji local · enable Full Access for AI & Dictate"
        } else {
            bannerLabel.text = "XCast Keyboard · Swipe, Snippets, Quicklinks & App Handoff ready"
        }

        if policy.allowSuggestions {
            updateSuggestions(for: textDocumentProxy.documentContextBeforeInput ?? "")
        } else {
            clearSuggestionButtons()
        }
    }

    private func updateSuggestions(for beforeInput: String) {
        let token = beforeInput.split(whereSeparator: { $0.isWhitespace }).last.map(String.init) ?? ""
        activePrefix = token
        currentSuggestions = KeyboardTextEngine.suggestCompletions(prefix: token, limit: 3)
        clearSuggestionButtons()
        for word in currentSuggestions {
            let button = UIButton(type: .system)
            button.setTitle(word, for: .normal)
            button.accessibilityLabel = "Insert suggestion \(word)"
            button.addTarget(self, action: #selector(handleSuggestionTap(_:)), for: .touchUpInside)
            suggestionStack.addArrangedSubview(button)
        }
    }

    private func clearSuggestionButtons() {
        for subview in suggestionStack.arrangedSubviews {
            suggestionStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
    }

    @objc private func handleSuggestionTap(_ sender: UIButton) {
        guard currentPolicy.allowSuggestions, let word = sender.title(for: .normal) else { return }
        for _ in 0 ..< activePrefix.count {
            textDocumentProxy.deleteBackward()
        }
        textDocumentProxy.insertText("\(word) ")
        refreshContextPolicy()
    }

    @objc private func handleSnippetTap() {
        guard currentPolicy.allowSnippets,
              let store = XCastMobileStore.appGroupStore(),
              let snippets = try? store.loadState().entries.filter({ $0.kind == .snippet }),
              let first = snippets.first else {
            return
        }
        let expanded = KeyboardTextEngine.expandSnippet(template: first.target)
        textDocumentProxy.insertText(expanded)
    }

    @objc private func handleAIHandoffTap() {
        let selected = textDocumentProxy.selectedText ?? textDocumentProxy.documentContextBeforeInput ?? ""
        triggerHandoff(action: .aiRewrite, text: String(selected.suffix(4_000)))
    }

    @objc private func handleDictateHandoffTap() {
        triggerHandoff(action: .dictation, text: "")
    }

    private func triggerHandoff(action: HandoffAction, text: String) {
        let ctx = currentKeyboardContext()
        guard let url = try? KeyboardTextEngine.buildHandoffURL(
            context: ctx,
            request: KeyboardHandoffRequest(action: action, text: text)
        ) else {
            return
        }
        var responder: UIResponder? = self
        let selector = NSSelectorFromString("openURL:")
        while let current = responder {
            if current.responds(to: selector) {
                current.perform(selector, with: url)
                return
            }
            responder = current.next
        }
    }
}
#endif
