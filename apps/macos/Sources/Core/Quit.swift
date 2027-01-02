import Foundation

/// One attempt to quit: what is asked, the powering off, and the notice while a disk is being saved.
@MainActor
final class QuitFlow {
    private let app: AppModel
    private let reply: (Bool) -> Void
    /// The line to show while quitting waits, nil to show none; `keepOpen` adds its button.
    private let show: (_ text: String?, _ keepOpen: Bool) -> Void
    private var over = false
    private var kept: Set<String> = []
    private var progress = ""
    private var stopping = false

    init(app: AppModel, reply: @escaping (Bool) -> Void, show: @escaping (String?, Bool) -> Void) {
        (self.app, self.reply, self.show) = (app, reply, show)
    }

    /// Ask about the machines that are up, except those already saving and those to be kept running.
    func start() {
        app.quitPlan { plan in
            guard !self.over else { return }
            guard case .ask(let running) = plan else { self.answer(true); return }
            let saving = self.app.savingDisks
            let ask = running.filter { !saving.contains($0) && !self.kept.contains($0) }
            if !ask.isEmpty { self.ask(ask) }
            else if !saving.isEmpty { self.waitForSaves() }
            else { self.answer(true) }
        }
    }

    /// The notice's button: stay open. The machines still power off.
    func keepOpen() { answer(false) }

    private func answer(_ quit: Bool) {
        guard !over else { return }
        over = true
        show(nil, false)
        reply(quit)
    }

    private func ask(_ names: [String]) {
        let alert = origamiAlert(kind: .quitRunning(names: names), platform: thisPlatform)
        let i = app.present(alert)
        guard alert.buttons.indices.contains(i) else { answer(false); return }
        switch alert.buttons[i].role {
        case .safe: kept.formUnion(names); start()
        case .destructive: powerOff(force: false)
        case .cancel: answer(false)
        }
    }

    private func later(_ work: @escaping @MainActor () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { MainActor.assumeIsolated(work) }
    }

    private func waitForSaves() {
        guard !over else { return }
        let saving = app.savingDisks
        // Saved, or the stop gave up: look again at what is up.
        if saving.isEmpty { show(nil, false); start(); return }
        show(origamiSavingNotice(names: saving), true)
        later { self.waitForSaves() }
    }

    /// Never quits while a machine is still up unless the person says so.
    private func powerOff(force: Bool) {
        stopping = true
        app.stopAll(force: force, progress: { self.progress = $0; self.showProgress() }) { failed in
            self.stopping = false
            if !self.over { self.show(nil, false) }
            if failed.isEmpty { self.answer(true); return }
            // Force quit is the only way on; Cancel leaves the machines running and the app open.
            if !self.app.confirmed(.powerOffFailed(names: failed.map(\.name))) { self.answer(false) }
            else if self.over { failed.forEach { $0.stop(force: true) } }
            else { self.powerOff(force: true) }
        }
        watch()
    }

    /// The stop says nothing when its save begins, so keep looking.
    private func watch() {
        guard stopping, !over else { return }
        showProgress()
        later { self.watch() }
    }

    private func showProgress() {
        guard !over else { return }
        let saving = app.savingDisks
        if saving.isEmpty { show(progress, false) }
        else { show(origamiSavingNotice(names: saving), true) }
    }
}

extension AppModel {
    /// The machines whose disks are being saved, by name.
    var savingDisks: [String] { host?.core.saving() ?? [] }
}
