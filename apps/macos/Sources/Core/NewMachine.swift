// The New Machine sheet's logic, apart from its views so the self-test can drive it.

import Combine
import Foundation

/// The system disk New Machine offers. The core words the choices and orders them.
enum DiskChoice: Int, CaseIterable, Identifiable {
    case noDisk
    /// An empty disk; with an IRIX model the install assistant follows (the core's Install IRIX from discs).
    case empty
    case image
    /// Offered only while the server has a disk for the model.
    case ready
    var id: Int { rawValue }

    init(_ choice: OrigamiDiskChoice) {
        switch choice {
        case .ready: self = .ready
        case .install, .empty: self = .empty
        case .image: self = .image
        case .noDisk: self = .noDisk
        }
    }
}

@MainActor
final class NewMachineModel: ObservableObject {
    @Published private(set) var offerings: [OrigamiOffering] = []
    private var suggestedName = ""
    @Published private(set) var selected = -1
    /// The chosen configuration as the line under the model and its menus show it.
    @Published private(set) var choice: OrigamiModelChoice?
    /// The chosen model's configurations, as indexes into `offerings`, for the Model menu.
    @Published private(set) var configurations: [Int] = []
    /// The line under the model is open.
    @Published var lineOpen = false
    /// `engine:id` of the configurations with a ready-made disk, for the core's starting choice.
    private var ready: [String] = []
    /// Says the line to a screen reader after a menu changes it.
    var announce: @MainActor (String) -> Void = { AppModel.speak($0) }
    @Published var name = ""
    /// Advanced: the machine ID, prefilled with the next free one, and an Ethernet address to use instead of the one it makes.
    @Published var idText = "" { didSet { if !writing { refreshIdentity() } } }
    @Published var useAddress = false { didSet { refreshIdentity() } }
    @Published var addressText = "" { didSet { refreshIdentity() } }
    @Published private(set) var identity: OrigamiIdentityPreview?
    @Published private(set) var previewError: String?
    private var writing = false
    private var identityRound = 0
    @Published var disk = DiskChoice.noDisk { didSet { if !settingDefault { diskTouched = true } } }
    /// The person has picked a disk, so a late-arriving ready-made one no longer becomes the default.
    private var diskTouched = false
    private var settingDefault = false
    /// Advanced is open; its whole header toggles it.
    @Published var advancedOpen = false
    /// The next free machine ID, from the first preview.
    @Published private(set) var nextId: UInt32?
    /// The empty disk's size in GB.
    @Published var sizeGB = Int(origamiDiskLabels().defaultGb)
    /// The ready-made disks that fit the model, and the one picked.
    @Published private(set) var readyDisks: [OrigamiReadyDisk] = []
    @Published var readyPick = 0
    @Published private(set) var readyProblem: String?
    @Published private(set) var readyLoading = false
    @Published var diskExpanded = false
    private var asked = 0
    /// Open the Install IRIX assistant on the new machine; offered only with an empty disk.
    @Published var installAfter = true
    var offersInstall: Bool { disk == .empty && offerings.indices.contains(selected) && offerings[selected].runsIrix }
    /// The copy's progress, while one runs.
    @Published private(set) var progress: (fraction: Double, text: String)?
    let image: ImageChoice
    private var imageChanges: AnyCancellable?
    private var operation: OrigamiOperation?
    private var ticker: Timer?
    @Published private(set) var error: String?
    @Published private(set) var creating = false
    @Published private(set) var loading = true
    private let app: AppModel
    private let readyLookup: @Sendable (OrigamiCore, String, String, String?) throws -> OrigamiReadyDiskRefresh
    /// The boot PROM file the person picked, for a model whose PROM nobody can download.
    @Published var bootProm: String? {
        didSet { if bootProm != oldValue, bootProm != nil { loadReady() } }
    }
    var needsProm: Bool { offerings.indices.contains(selected) && offerings[selected].firmware == .userSupplied }

    init(app: AppModel, readyLookup: @escaping @Sendable (OrigamiCore, String, String, String?) throws -> OrigamiReadyDiskRefresh = {
        try $0.chooserDisks(offering: $1, engine: $2, bootProm: $3)
    }) {
        self.app = app
        self.readyLookup = readyLookup
        image = ImageChoice(core: { app.host?.core }, machine: nil)
        // The Create button depends on the image, which is its own object.
        imageChanges = image.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
    }

    var hasSelection: Bool { offerings.indices.contains(selected) }

    /// The engine the machine will run on: the chosen configuration's.
    var engine: String? { hasSelection ? offerings[selected].engine : nil }

    /// The sheet's height: its content, so no choice falls below the fold. The Form scrolls only past the screen.
    var sheetHeight: CGFloat {
        var height: CGFloat = 345
        if hasSelection { height += lineOpen ? 176 : 56 }
        if needsProm { height += 44 }
        if readyProblem != nil { height += 56 }
        if disk == .ready, readyDisk?.loginHint != nil { height += 44 }
        if disk == .ready, let readyDisk, !readyDisk.spaceRequired.isEmpty { height += 36 }
        if diskExpanded {
            height += 46 * CGFloat(options.count)
            if disk == .ready || disk == .empty { height += 44 }
            if disk == .image { height += image.question?.ask == true ? 250 : 150 }
        }
        if advancedOpen { height += 316 }
        return height
    }

    /// The core's disk choices in listing order; the first is the default.
    var options: [OrigamiDiskOption] {
        guard offerings.indices.contains(selected) else { return [] }
        let offering = offerings[selected]
        return origamiDiskOptionsForMachine(
            readyAvailable: readyLoading || readyProblem != nil || !readyDisks.isEmpty,
            product: offering.product,
            runsIrix: offering.runsIrix,
            platform: .macos
        )
            .filter { $0.choice != .install || offerings.indices.contains(selected) && offerings[selected].runsIrix }
    }

    var readyDisk: OrigamiReadyDisk? { readyDisks.indices.contains(readyPick) ? readyDisks[readyPick] : nil }

    var diskTitle: String { options.first { DiskChoice($0.choice) == disk }?.title ?? ui(.disk) }

    /// The core's choice among `model`'s configurations, as indexes into `offerings`.
    private func resolve(_ model: String, _ wanted: OrigamiModelWanted) -> (index: Int, choice: OrigamiModelChoice, all: [Int])? {
        let mine = offerings.indices.filter { offerings[$0].product == model }
        guard let choice = origamiModelChoice(catalogue: mine.map { offerings[$0] }, model: model, wanted: wanted, ready: ready) else { return nil }
        return (mine[Int(choice.offering)], choice, choice.configurations.map { mine[Int($0)] })
    }

    /// A model picked from the list starts where the core says. Picking the chosen one again keeps its choices.
    func chooseModel(_ model: String) {
        if hasSelection, offerings[selected].product == model { return }
        guard let start = resolve(model, OrigamiModelWanted()) else { return }
        lineOpen = false
        choose(start.index)
    }

    /// A menu on the line changed; the core keeps the other two where it can.
    func change(processor: String? = nil, cpus: UInt32? = nil, engine: String? = nil) {
        guard hasSelection else { return }
        let now = offerings[selected]
        // With the ID, a node-board layout from the Model menu survives an engine change.
        let wanted = OrigamiModelWanted(processor: processor ?? now.processor, cpus: cpus ?? now.cpus, engine: engine ?? now.engine, id: now.id)
        if let next = resolve(now.product, wanted) { pick(next.index) }
    }

    /// A menu picked configuration `index`.
    func pick(_ index: Int) {
        guard index != selected else { return }
        choose(index)
        if let choice { announce(choice.spoken) }
    }

    func choose(_ index: Int) {
        guard offerings.indices.contains(index), let core = app.host?.core else { return }
        let offering = offerings[index]
        // A PROM fits one model, so another choice asks again.
        if selected != index { bootProm = nil }
        selected = index
        let exact = OrigamiModelWanted(processor: offering.processor, cpus: offering.cpus, engine: offering.engine, id: offering.id)
        let now = resolve(offering.product, exact)
        choice = now?.choice
        configurations = now?.all ?? []
        if name.isEmpty || name == suggestedName {
            suggestedName = core.suggestedMachineName(model: offering.product)
            name = suggestedName
        }
        loadReady()
        // With no ready-made disk the person has to choose one.
        if !offering.hasDisplay || !options.contains(where: { $0.choice == .ready }) { diskExpanded = true }
        refreshIdentity()
    }

    /// Each model with a matching configuration, once, by family, as that configuration's index.
    func search(_ query: String) -> [String: [Int]] {
        let parts = query.lowercased().split(whereSeparator: \.isWhitespace)
        var seen = Set<String>()
        let matching = offerings.indices.filter { index in
            let offering = offerings[index]
            let text = "\(offering.label) \(offering.searchTerms)".lowercased()
            return parts.allSatisfy { text.contains($0) } && seen.insert(offering.product).inserted
        }.sorted { offerings[$0].topologyName.localizedStandardCompare(offerings[$1].topologyName) == .orderedAscending }
        return Dictionary(grouping: matching) { offerings[$0].family }
    }

    private func useDefaultDisk() {
        let choices = options
        guard let first = choices.first else { return }
        let currentIsOffered = choices.contains { DiskChoice($0.choice) == disk }
        guard !diskTouched || !currentIsOffered else { return }
        diskTouched = false
        settingDefault = true; disk = DiskChoice(first.choice); settingDefault = false
    }

    /// Ask the server for the disks that fit the model, off the main thread; a later model choice wins.
    private func loadReady(preservingSelection: Bool = false) {
        guard let core = app.host?.core, offerings.indices.contains(selected) else { return }
        asked += 1
        let turn = asked, offering = offerings[selected], lookup = readyLookup, prom = bootProm
        let preferred = preservingSelection ? readyDisk?.name : nil
        // Between Windows and IRIX the disk choice starts afresh.
        let windows = { (product: String) in origamiWindowsQuestion(product: product, windows: .notFound).ask }
        if !image.product.isEmpty, windows(image.product) != windows(offering.product) {
            image.forget()
            diskTouched = false
        }
        image.product = offering.product
        readyDisks = []
        readyPick = 0
        readyProblem = nil
        readyLoading = true
        useDefaultDisk()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try lookup(core, offering.id, offering.engine, prom) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard turn == self.asked else { return }
                    self.readyLoading = false
                    switch result {
                    case .success(let refresh):
                        let found = refresh.entries
                        self.readyProblem = refresh.fetched ? nil : ui(.connectToRefreshReadyMadeDisks)
                        self.readyDisks = found
                        self.readyPick = found.firstIndex { $0.name == preferred } ?? 0
                        if found.isEmpty, self.disk == .ready {
                            self.diskTouched = false
                            self.diskExpanded = true
                        }
                    case .failure:
                        self.readyDisks = []
                        self.readyProblem = "Connect to the internet to download it."
                    }
                    self.useDefaultDisk()
                }
            }
        }
    }

    func retryReady() {
        loadReady(preservingSelection: true)
    }

    var trimmedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    var canCreate: Bool {
        !trimmedName.isEmpty
            && !creating
            && offerings.indices.contains(selected)
            && options.contains { DiskChoice($0.choice) == disk }
            && (!needsProm || bootProm != nil)
            && (disk != .image || image.ready)
            && (disk != .ready || !readyLoading && readyDisks.indices.contains(readyPick))
            && identityProblem == nil
    }

    /// Why the ID or address cannot be used, in the core's words.
    var identityProblem: String? { identity?.problem ?? previewError }

    /// The problem that belongs under `field`; one with no field goes under the ID.
    func identityProblem(for field: OrigamiIdentityField) -> String? {
        if let p = identity?.problem { return (identity?.problemField ?? .id) == field ? p : nil }
        return field == .id ? previewError : nil
    }

    /// The address the ID makes, for under "From the machine ID"; none when the machine sets its own.
    var madeAddress: String? {
        guard let mac = identity?.mac, !mac.isEmpty else { return nil }
        return mac
    }

    /// Ask the core what the choices so far give. It reads the library folder, so off the main thread.
    func refreshIdentity() {
        guard let core = app.host?.core, offerings.indices.contains(selected) else { return }
        identityRound += 1
        let round = identityRound, offering = offerings[selected].id, chosen = offerings[selected].engine
        let typed = idText, mac = useAddress && !addressText.isEmpty ? addressText : nil
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try core.previewNewIdentity(offering: offering, engine: chosen, emuId: typed, mac: mac) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard round == self.identityRound else { return }
                    switch result {
                    case .success(let p):
                        self.identity = p; self.previewError = nil
                        if self.nextId == nil { self.nextId = p.emuId }
                        // The next free ID fills an empty field, never one the person has started typing.
                        if typed.trimmingCharacters(in: .whitespaces).isEmpty, self.idText.trimmingCharacters(in: .whitespaces).isEmpty {
                            self.writing = true; self.idText = String(p.emuId); self.writing = false
                        }
                        if p.mac.isEmpty, !self.useAddress { self.useAddress = true }
                    case .failure(let e): self.previewError = SettingsModel.say(e)
                    }
                }
            }
        }
    }

    /// Stops a download or a copy.
    func cancelCopy() { operation?.cancel() }

    /// Show the operation's progress until it ends.
    private func watch(_ op: OrigamiOperation) {
        operation = op
        ticker = Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                if let f = op.fraction() { self?.progress = (Double(f), op.progress()) }
            }
        }
    }

    var machinePickerTitle: String {
        hasSelection ? offerings[selected].topologyName : Labels.NewMachine.choose
    }

    /// The Model menu's entry, naming the engine where the model has more than one.
    func configurationLabel(_ index: Int) -> String {
        let o = offerings[index]
        guard configurations.contains(where: { offerings[$0].engine != o.engine }) else { return o.label }
        return "\(o.label), \(engineName(o.engine))"
    }

    /// The engine as a person knows it, from the core.
    func engineName(_ id: String) -> String { app.host?.core.engines().first { $0.id == id }?.name ?? id }

    /// The catalogue's first call may start the engine's program, so it runs off the main thread.
    func load() {
        guard let core = app.host?.core else { error = app.launchError ?? "No core."; loading = false; return }
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try core.catalogue() }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.loading = false
                    switch result {
                    case .success(let o):
                        self.offerings = o
                        self.selected = -1
                        self.choice = nil
                        self.configurations = []
                        // A dropped image stays chosen when the catalogue returns.
                        if let url = self.app.droppedDisk {
                            self.disk = .image
                            self.diskExpanded = true
                            self.image.set(url)
                            self.app.droppedDisk = nil
                        }
                        self.loadReady()
                        self.refreshIdentity()
                    case .failure(let e): self.error = "The machines could not be listed: \(e)"
                    }
                }
            }
            // After the list, so a slow disk server does not hold the sheet.
            let disks = (try? core.readyCatalogue()) ?? []
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self.ready = disks.map { "\($0.engine):\($0.offering)" } }
            }
        }
    }

    private var identityRequest: OrigamiIdentityRequest {
        OrigamiIdentityRequest(emuId: idText, mac: useAddress && !addressText.isEmpty ? addressText : nil)
    }

    /// Create the machine; `done(true)` once it exists and is open, `done(false)` with `error` set.
    func create(done: @escaping @MainActor (Bool) -> Void) {
        guard canCreate, let core = app.host?.core else { return }
        let systemDisk: OrigamiSystemDisk?
        switch disk {
        case .noDisk: systemDisk = nil
        case .empty: systemDisk = .empty(gb: UInt32(max(1, sizeGB)))
        case .image: systemDisk = image.system
        case .ready: systemDisk = .ready(name: readyDisks[readyPick].name)
        }
        let request = OrigamiCreateRequest(name: trimmedName, offering: offerings[selected].id, memoryPerNodeMib: nil,
                                           graphics: nil, bootProm: bootProm, ioProm: nil, engine: offerings[selected].engine,
                                           systemDisk: systemDisk, identity: identityRequest, windows: disk == .image ? image.answer : nil)
        creating = true; error = nil
        DispatchQueue.global(qos: .userInitiated).async {
            var key: String?
            var failure: String?
            var nothingMade = false
            do {
                let op = try core.createMachine(request: request)
                DispatchQueue.main.async { MainActor.assumeIsolated { self.watch(op) } }
                switch op.wait(timeoutMs: nil) {
                case .succeeded:
                    key = op.resultMachine()
                    if key == nil { failure = "The machine was created but could not be opened. Look for it in the library." }
                case .failed(_, let message): failure = message
                // A cancelled copy leaves the machine without a disk; a cancelled download made nothing.
                case .cancelled: nothingMade = op.resultMachine() == nil
                default: failure = "The machine was not created."
                }
            } catch { failure = "\(error)" }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.creating = false
                    self.ticker?.invalidate(); self.progress = nil; self.operation = nil
                    if let failure { self.error = failure; done(false); return }
                    if nothingMade { done(false); return }
                    self.app.rescanNow()   // the new machine must be listed before it is selected
                    if let key { self.app.select(key) }
                    if self.offersInstall && self.installAfter, let key { self.app.installIrix(key) }
                    done(true)
                }
            }
        }
    }
}
