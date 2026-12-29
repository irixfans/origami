// One monitor of a machine that has several, in a window of its own. The machine's page shows the monitor the
// core names; View > Monitors opens each of the others here.

import AppKit

@MainActor
final class MonitorWindow: NSObject, NSWindowDelegate {
    let head: UInt32
    let window: NSWindow
    let view: MachineView
    private(set) weak var model: MachineModel?
    private let closed: (MonitorWindow) -> Void

    /// The picture centred at the largest size that keeps its shape, as in the machine's own page.
    private final class Board: NSView {
        let view: MachineView
        init(_ view: MachineView) {
            self.view = view
            super.init(frame: .zero)
            wantsLayer = true
            layer?.backgroundColor = NSColor.black.cgColor
            addSubview(view)
        }
        required init?(coder: NSCoder) { fatalError() }
        override func layout() {
            super.layout()
            guard let h = view.session.info(view.head), h.width > 0, h.height > 0 else { return }
            let size = Scaling.viewSize(guest: CGSize(width: h.width, height: h.height), available: bounds.size)
            let snap = Scaling.snap(container: bounds.size, size: size, backing: window?.backingScaleFactor ?? 1)
            let to = NSRect(x: (bounds.width - size.width) / 2 + snap.width, y: (bounds.height - size.height) / 2 + snap.height,
                            width: size.width, height: size.height)
            if view.frame != to { view.frame = to }
        }
    }

    init(_ model: MachineModel, _ monitor: OrigamiMonitor, closed: @escaping (MonitorWindow) -> Void) {
        self.model = model
        self.closed = closed
        head = monitor.head
        view = MachineView(session: model.session!, monitor: monitor.head)
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 512),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        super.init()
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.title = monitor.title
        window.contentMinSize = NSSize(width: 320, height: 240)
        window.collectionBehavior.insert(.fullScreenPrimary)
        window.contentView = Board(view)
        window.delegate = self
        view.setAccessibilityLabel(monitor.title)
        view.onCaptureChange = { [weak model] on in model?.captureChanged(on) }
        model.monitorWindows.append(self)
        sync()
    }

    func open() {
        window.center()
        if let h = view.session.info(head), let room = NSScreen.main?.visibleFrame {
            let chrome = window.frame.height - (window.contentView?.frame.height ?? 0)
            show(pointsPerPixel: Scaling.firstScale(guest: CGSize(width: h.width, height: h.height),
                                                    room: CGSize(width: room.width, height: room.height - chrome)))
        }
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(view)
    }

    /// Follow the machine: its pointer mode and state. The window goes when it stops or its page takes this head.
    func sync() {
        guard let model else { return }
        if !(model.isUp || model.state == .noPicture) || model.session?.headIndex == head { window.close(); return }
        view.absolutePointer = model.pointerMode == .follow
        view.ownPointer = model.record.summary.ownPointer
        if model.pointerMode == .follow && view.captured { view.endCapture() }
        window.subtitle = model.word
        window.contentView?.needsLayout = true
    }

    /// Resize the window so the picture is `p` points per guest pixel, as far as the screen allows.
    func show(pointsPerPixel p: CGFloat) {
        guard let h = view.session.info(head), !window.styleMask.contains(.fullScreen),
              let room = (window.screen ?? NSScreen.main)?.visibleFrame else { return }
        var f = window.frameRect(forContentRect: NSRect(x: 0, y: 0, width: CGFloat(h.width) * p, height: CGFloat(h.height) * p))
        f.size = CGSize(width: min(f.width, room.width), height: min(f.height, room.height))
        f.origin.x = min(max(room.minX, window.frame.minX), room.maxX - f.width)
        f.origin.y = max(room.minY, window.frame.maxY - f.height)
        window.setFrame(f, display: true)
    }

    /// Only the window goes; the machine runs on.
    func windowWillClose(_ notification: Notification) {
        view.endCapture()
        view.releaseAllKeys()
        view.setVisible(false)
        view.detach()
        model?.monitorWindows.removeAll { $0 === self }
        closed(self)
    }
}
