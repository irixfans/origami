import Foundation

/// Shows what the core's quit says and carries the answers back.
@MainActor
final class QuitFlow {
    private let app: AppModel
    private let reply: (Bool) -> Void
    /// The line to show while quitting waits, nil to show none; `keepOpen` adds its button.
    private let show: (_ text: String?, _ keepOpen: Bool) -> Void
    /// AppKit is waiting for the reply.
    private var pending = false
    private var reading = false
    private var stale = false

    init(app: AppModel, reply: @escaping (Bool) -> Void, show: @escaping (String?, Bool) -> Void) {
        (self.app, self.reply, self.show) = (app, reply, show)
    }

    private var core: OrigamiCore? { app.host?.core }

    /// False while a quit is already under way, which must not start another.
    func open() -> Bool {
        if pending { return false }
        pending = true
        return true
    }

    /// The person cancelled before the machines were reached.
    func close() { pending = false }

    func begin() {
        guard let core, core.quitBegin() else { finish(core == nil); return }
        refresh()
    }

    func finish(_ quit: Bool) {
        guard pending else { return }
        pending = false
        show(nil, false)
        reply(quit)
    }

    /// The notice's button: stay open. The machines still power off.
    func keepOpen() {
        core?.quitCancel()
        finish(false)
    }

    /// Ask the core what to show, off the main thread. Also after Keep Origami open, for a power off that stalls.
    func refresh() {
        guard let core else { return }
        if reading { stale = true; return }
        reading = true
        DispatchQueue.global(qos: .userInitiated).async {
            let step = core.quitStep()
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    let stale = self.stale
                    (self.reading, self.stale) = (false, false)
                    self.apply(step, core)
                    if stale { self.refresh() }
                }
            }
        }
    }

    /// A machine that could not be stopped ends the quit, with the reason.
    private func answer(_ stop: () throws -> Void) {
        do { try stop() } catch { app.announce(AppModel.sentence(of: error)); finish(false) }
    }

    private func apply(_ step: OrigamiQuitStep, _ core: OrigamiCore) {
        switch step {
        case .ask(let machines):
            guard pending else { return }
            show(nil, false)
            let keys = machines.map(\.key)
            let alert = origamiAlert(kind: .quitRunning(names: machines.map(\.name)), platform: thisPlatform)
            let i = app.present(alert)
            switch alert.buttons.indices.contains(i) ? alert.buttons[i].role : .cancel {
            case .safe: core.quitKeepRunning(keys: keys)
            case .destructive: answer { try core.quitPowerOff(keys: keys) }
            case .cancel: core.quitCancel(); finish(false)
            }
            refresh()
        case .stuck(let machines):
            show(nil, false)
            // Force quit is the only way on; Cancel leaves the machines running and the app open.
            if app.confirmed(.powerOffFailed(names: machines.map(\.name))) { answer { try core.quitForce(keys: machines.map(\.key)) } }
            else { core.quitCancel(); finish(false) }
            refresh()
        case .wait(let text, let canKeepOpen):
            if pending { show(text, canKeepOpen) }
        case .quit: finish(true)
        case .stay: break
        }
    }
}
