// The Rename and Clone sheet: one name field with the core's words about it and, for a clone,
// the progress of the copy.

import SwiftUI

/// Which machine the sheet asks about, and for which of the two.
struct NameRequest: Identifiable {
    let key: String
    let clone: Bool
    var id: String { "\(clone ? "clone" : "rename"):\(key)" }
}

@MainActor
final class NameModel: ObservableObject {
    let request: NameRequest
    private let app: AppModel
    @Published var name = "" { didSet { check() } }
    @Published private(set) var dialog: OrigamiNameDialog?
    @Published private(set) var error: String?
    @Published private(set) var busy = false
    @Published private(set) var progress: (fraction: Double, text: String)?
    private var problem: String?
    private var operation: OrigamiOperation?
    private var ticker: Timer?

    init(app: AppModel, request: NameRequest) {
        self.app = app
        self.request = request
        guard let core = app.host?.core else { error = app.launchError; return }
        do {
            let d = try request.clone ? core.cloneDialog(key: request.key) : core.renameDialog(key: request.key)
            dialog = d
            name = d.name
        } catch { self.error = AppModel.sentence(of: error) }
    }

    var canConfirm: Bool {
        guard let dialog, !busy, problem == nil else { return false }
        return request.clone || app.host?.core.canRename(key: request.key, name: name) == true
    }

    private func check() {
        guard let core = app.host?.core, dialog != nil else { return }
        problem = request.clone ? core.cloneProblem(name: name) : core.renameProblem(key: request.key, name: name)
        error = problem
    }

    /// Give up a copy in progress; what was made of it is removed.
    func cancel() { operation?.cancel() }

    /// Rename or clone; `done` closes the sheet once the machine is listed and selected.
    func confirm(done: @escaping @MainActor () -> Void) {
        guard canConfirm, let core = app.host?.core else { return }
        busy = true
        let (request, name) = (self.request, self.name)
        DispatchQueue.global(qos: .userInitiated).async {
            var key: String?
            var failure: String?
            var left: String?
            do {
                if request.clone {
                    let op = try core.cloneMachine(key: request.key, name: name)
                    DispatchQueue.main.async { MainActor.assumeIsolated { self.watch(op) } }
                    switch op.wait(timeoutMs: nil) {
                    case .succeeded: key = op.resultMachine(); left = op.notice()
                    case .failed(_, let message): failure = message
                    default: break
                    }
                } else {
                    key = try core.renameMachine(key: request.key, name: name)
                }
            } catch { failure = AppModel.sentence(of: error) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.busy = false
                    self.ticker?.invalidate(); self.progress = nil; self.operation = nil
                    if let failure { self.error = failure; return }
                    if !request.clone, let key { Self.carryOver(from: request.key, to: key) }
                    self.app.rescanNow()   // the machine must be listed before it is selected
                    if let key { self.app.select(key) }
                    done()
                    // After the sheet has gone: what the copy does not have.
                    if let left { DispatchQueue.main.async { MainActor.assumeIsolated { self.app.tell(name, left) } } }
                }
            }
        }
    }

    /// Keep what was chosen for a machine when a rename gives it a new key.
    private static func carryOver(from old: String, to new: String) {
        for name in ["consolePanel", "consolePanelHeight", "pointerMode"] {
            AppModel.defaults.set(AppModel.defaults.object(forKey: "\(name):\(old)"), forKey: "\(name):\(new)")
            AppModel.defaults.removeObject(forKey: "\(name):\(old)")
        }
    }

    private func watch(_ op: OrigamiOperation) {
        operation = op
        ticker = Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                if let f = op.fraction() { self?.progress = (Double(f), op.progress()) }
            }
        }
    }
}

struct NameSheet: View {
    @StateObject private var model: NameModel
    @Environment(\.dismiss) private var dismiss

    init(app: AppModel, request: NameRequest) { _model = StateObject(wrappedValue: NameModel(app: app, request: request)) }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                Section(model.dialog?.title ?? "") {
                    VStack(alignment: .leading, spacing: 4) {
                        TextField(Labels.NewMachine.name, text: $model.name)
                            .onSubmit { confirm() }.disabled(model.busy)
                        if let e = model.error { Text(e).font(.caption).foregroundStyle(Color.red).fixedSize(horizontal: false, vertical: true) }
                    }
                    if let note = model.dialog?.note {
                        Text(note).font(.caption).foregroundStyle(Color.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
                if let p = model.progress { OperationProgress(progress: p) { model.cancel() } }
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button(ui(.cancel)) { model.cancel(); dismiss() }.keyboardShortcut(.cancelAction)
                Button(model.dialog?.confirm ?? "") { confirm() }.keyboardShortcut(.defaultAction).disabled(!model.canConfirm)
            }
            .padding(.horizontal, 20).padding(.vertical, 12)
        }
        .frame(width: 420)
        .fixedSize(horizontal: false, vertical: true)
    }

    private func confirm() { model.confirm { dismiss() } }
}
