#if os(iOS) && canImport(UIKit)
import UIKit
import XCastMobileCore

@MainActor
open class XCastKeyboardViewController: UIInputViewController {
    private let bannerLabel = UILabel()
    private let suggestionStack = UIStackView()
    private let snippetsButton = UIButton(type: .system)
    private let calculatorToggleButton = UIButton(type: .system)
    private let aiButton = UIButton(type: .system)
    private let dictateButton = UIButton(type: .system)

    private let calculatorContainer = UIStackView()
    private let calculatorExpressionLabel = UILabel()
    private let calculatorPreviewLabel = UILabel()
    private let calculatorScientificButton = UIButton(type: .system)
    private let calculatorInsertButton = UIButton(type: .system)
    private let calculatorScientificRow = UIStackView()
    private var calculatorButtonsByKey: [(UIButton, KeyboardCalculatorKey)] = []

    private var currentSuggestions: [String] = []
    private var activePrefix: String = ""
    private var calculatorVisible = false
    public private(set) var calculatorState = KeyboardCalculatorState()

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

        calculatorToggleButton.setTitle("Calc", for: .normal)
        calculatorToggleButton.accessibilityLabel = "Toggle offline calculator keypad"
        calculatorToggleButton.accessibilityIdentifier = "xcast.keyboard.calculatorToggle"
        calculatorToggleButton.addTarget(self, action: #selector(handleCalculatorToggleTap), for: .touchUpInside)

        aiButton.setTitle("AI Rewrite", for: .normal)
        aiButton.accessibilityLabel = "Hand off text to XCast AI"
        aiButton.addTarget(self, action: #selector(handleAIHandoffTap), for: .touchUpInside)

        dictateButton.setTitle("Dictate", for: .normal)
        dictateButton.accessibilityLabel = "Open XCast app for dictation"
        dictateButton.addTarget(self, action: #selector(handleDictateHandoffTap), for: .touchUpInside)

        let actions = UIStackView(arrangedSubviews: [snippetsButton, calculatorToggleButton, aiButton, dictateButton])
        actions.axis = .horizontal
        actions.spacing = 6
        actions.distribution = .fillEqually

        setupCalculatorViews()

        root.addArrangedSubview(bannerLabel)
        root.addArrangedSubview(suggestionStack)
        root.addArrangedSubview(actions)
        root.addArrangedSubview(calculatorContainer)

        view.addSubview(root)
        NSLayoutConstraint.activate([
            root.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            root.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
            root.topAnchor.constraint(equalTo: view.topAnchor, constant: 6),
            root.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -6),
        ])
    }

    private func setupCalculatorViews() {
        calculatorContainer.axis = .vertical
        calculatorContainer.spacing = 6
        calculatorContainer.isHidden = true

        calculatorExpressionLabel.font = .monospacedDigitSystemFont(ofSize: 15, weight: .medium)
        calculatorExpressionLabel.textColor = .label
        calculatorExpressionLabel.lineBreakMode = .byTruncatingHead
        calculatorExpressionLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        calculatorPreviewLabel.font = .monospacedDigitSystemFont(ofSize: 14, weight: .semibold)
        calculatorPreviewLabel.textColor = .tintColor
        calculatorPreviewLabel.textAlignment = .right
        calculatorPreviewLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        calculatorScientificButton.setTitle("Sci", for: .normal)
        calculatorScientificButton.accessibilityLabel = "Toggle scientific calculator keys"
        calculatorScientificButton.addTarget(self, action: #selector(handleCalculatorScientificToggle), for: .touchUpInside)

        calculatorInsertButton.setTitle("Insert", for: .normal)
        calculatorInsertButton.accessibilityLabel = "Insert calculator result into text field"
        calculatorInsertButton.accessibilityIdentifier = "xcast.keyboard.calculatorInsert"
        calculatorInsertButton.addTarget(self, action: #selector(handleCalculatorInsertTap), for: .touchUpInside)

        let displayRow = UIStackView(arrangedSubviews: [
            calculatorExpressionLabel,
            calculatorPreviewLabel,
            calculatorScientificButton,
            calculatorInsertButton,
        ])
        displayRow.axis = .horizontal
        displayRow.spacing = 6
        displayRow.alignment = .center
        calculatorContainer.addArrangedSubview(displayRow)

        calculatorScientificRow.axis = .vertical
        calculatorScientificRow.spacing = 4
        calculatorScientificRow.isHidden = true
        let sciRows: [[(String, KeyboardCalculatorKey)]] = [
            [("sin", .sin), ("cos", .cos), ("tan", .tan), ("√", .sqrt), ("^", .power)],
            [("ln", .ln), ("log", .log), ("π", .pi), ("e", .euler), ("%", .percent)],
        ]
        for rowSpec in sciRows {
            calculatorScientificRow.addArrangedSubview(makeKeypadRow(rowSpec))
        }
        calculatorContainer.addArrangedSubview(calculatorScientificRow)

        let basicRows: [[(String, KeyboardCalculatorKey)]] = [
            [("C", .clear), ("(", .openParen), (")", .closeParen), ("÷", .divide)],
            [("7", .digit7), ("8", .digit8), ("9", .digit9), ("×", .multiply)],
            [("4", .digit4), ("5", .digit5), ("6", .digit6), ("−", .subtract)],
            [("1", .digit1), ("2", .digit2), ("3", .digit3), ("+", .add)],
            [("0", .digit0), (".", .decimal), ("⌫", .backspace), ("=", .equals)],
        ]
        for rowSpec in basicRows {
            calculatorContainer.addArrangedSubview(makeKeypadRow(rowSpec))
        }
        refreshCalculatorUI()
    }

    private func makeKeypadRow(_ specs: [(String, KeyboardCalculatorKey)]) -> UIStackView {
        let row = UIStackView()
        row.axis = .horizontal
        row.spacing = 4
        row.distribution = .fillEqually
        for (title, key) in specs {
            let button = UIButton(type: .system)
            button.setTitle(title, for: .normal)
            button.titleLabel?.font = .monospacedDigitSystemFont(ofSize: 15, weight: .medium)
            button.backgroundColor = .tertiarySystemBackground
            button.layer.cornerRadius = 6
            button.accessibilityLabel = "Calculator key \(title)"
            button.tag = calculatorButtonsByKey.count
            button.addTarget(self, action: #selector(handleCalculatorKeyTap(_:)), for: .touchUpInside)
            calculatorButtonsByKey.append((button, key))
            row.addArrangedSubview(button)
        }
        return row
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
        calculatorToggleButton.isHidden = !policy.allowCalculator
        aiButton.isHidden = !policy.allowAIHandoff
        dictateButton.isHidden = !policy.allowDictationHandoff
        suggestionStack.isHidden = !policy.allowSuggestions

        if !policy.allowCalculator {
            calculatorVisible = false
            calculatorState.resetForSecureField()
        }
        calculatorContainer.isHidden = !policy.allowCalculator || !calculatorVisible
        refreshCalculatorUI()

        if ctx.isSecureField {
            bannerLabel.text = "Secure field: calculator, snippets, AI, dictation & learning disabled"
        } else if !ctx.hasFullAccess {
            bannerLabel.text = "Offline mode: calculator, snippets & emoji local · enable Full Access for AI & Dictate"
        } else {
            bannerLabel.text = "XCast Keyboard · Calculator, Swipe, Snippets, Quicklinks & App Handoff ready"
        }

        if policy.allowSuggestions {
            updateSuggestions(for: textDocumentProxy.documentContextBeforeInput ?? "")
        } else {
            clearSuggestionButtons()
        }
    }

    private func refreshCalculatorUI() {
        calculatorExpressionLabel.text = calculatorState.displayExpression
        if let err = calculatorState.errorMessage {
            calculatorPreviewLabel.text = err
            calculatorPreviewLabel.textColor = .systemRed
        } else if let preview = calculatorState.livePreviewResult {
            calculatorPreviewLabel.text = "= \(preview)"
            calculatorPreviewLabel.textColor = .tintColor
        } else {
            calculatorPreviewLabel.text = ""
        }
        calculatorScientificRow.isHidden = !calculatorState.scientificMode
        calculatorScientificButton.setTitle(calculatorState.scientificMode ? "Basic" : "Sci", for: .normal)
        let ctx = currentKeyboardContext()
        calculatorInsertButton.isEnabled = calculatorState.textToInsert(context: ctx) != nil
        calculatorToggleButton.setTitle(calculatorVisible ? "Hide Calc" : "Calc", for: .normal)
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

    @objc private func handleCalculatorToggleTap() {
        guard currentPolicy.allowCalculator else { return }
        calculatorVisible.toggle()
        calculatorContainer.isHidden = !calculatorVisible
        refreshCalculatorUI()
    }

    @objc private func handleCalculatorScientificToggle() {
        guard currentPolicy.allowCalculator else { return }
        calculatorState.toggleScientificMode()
        refreshCalculatorUI()
    }

    @objc private func handleCalculatorKeyTap(_ sender: UIButton) {
        guard currentPolicy.allowCalculator,
              sender.tag >= 0,
              sender.tag < calculatorButtonsByKey.count else { return }
        let key = calculatorButtonsByKey[sender.tag].1
        calculatorState.press(key)
        refreshCalculatorUI()
    }

    @objc private func handleCalculatorInsertTap() {
        let ctx = currentKeyboardContext()
        guard let text = calculatorState.textToInsert(context: ctx) else { return }
        textDocumentProxy.insertText(text)
        refreshContextPolicy()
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
