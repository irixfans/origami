// The New Machine sheet: a grouped form with Machine, Disk and Advanced; errors stay under their field.

import SwiftUI

struct NewMachineSheet: View {
    @StateObject private var model: NewMachineModel
    @Environment(\.dismiss) private var dismiss
    @AppStorage("newMachineBrowse") private var preferBrowser = false
    @State private var browsing = false
    @State private var usedBrowser = false
    @State private var query = ""
    @FocusState private var searchFocused: Bool

    init(app: AppModel) { self.init(model: NewMachineModel(app: app)) }
    init(model: NewMachineModel) { _model = StateObject(wrappedValue: model) }

    var body: some View {
        VStack(spacing: 0) {
            if model.loading {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if browsing {
                machineBrowser
            } else {
                Form {
                    Group {
                        machine
                        disk
                        name
                        advanced
                    }
                    .disabled(model.creating)
                    if let p = model.progress { OperationProgress(progress: p) { model.cancelCopy() } }
                }
                .formStyle(.grouped)
            }
            if !browsing {
                HStack {
                    Spacer()
                    Button(ui(.cancel)) { dismiss() }.keyboardShortcut(.cancelAction)
                    Button(ui(.create)) { create() }.keyboardShortcut(.defaultAction).disabled(!model.canCreate)
                }
                .padding(.horizontal, 20).padding(.vertical, 12)
            }
        }
        .frame(width: 460, height: min(browsing ? 600 : model.sheetHeight, Self.screenRoom))
        .onAppear {
            browsing = preferBrowser && !AppModel.underTest
            model.load()
        }
    }

    private func create() {
        model.create { ok in
            if ok {
                if !AppModel.underTest { preferBrowser = usedBrowser }
                dismiss()
            }
        }
    }

    /// The most height the sheet may take: the screen less its menu bar and a margin.
    static var screenRoom: CGFloat { roomLimit ?? max(520, (NSScreen.main?.visibleFrame.height ?? 900) - 80) }
    /// The docs pictures ask for the whole sheet on a runner whose screen is small.
    static var roomLimit: CGFloat?

    /// A line under a field, red when it is the problem.
    private func under(_ text: String, bad: Bool = false) -> some View {
        Text(text).font(.caption).foregroundStyle(bad ? Color.red : Color.secondary).fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var machine: some View {
        Section(Labels.NewMachine.choose) {
            ForEach(Array(model.picks.enumerated()), id: \.offset) { index, pick in
                Button {
                    usedBrowser = false
                    model.choose(pick)
                } label: {
                    HStack(spacing: 10) {
                        Image(systemName: model.isSelected(pick) ? "largecircle.fill.circle" : "circle")
                            .foregroundStyle(model.isSelected(pick) ? Color.accentColor : Color.secondary)
                            .accessibilityHidden(true)
                        if let offer = model.offerings.first(where: { $0.id == pick.offering && $0.engine == pick.engine }) {
                            NewMachineCard(product: Product.withArt(of: offer), width: 64)
                                .accessibilityHidden(true)
                        }
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text(pick.title).fontWeight(.semibold)
                                if index == 0 { Text(ui(.recommended)).font(.caption).foregroundStyle(Color.accentColor) }
                            }
                            under(pick.detail)
                        }
                        Spacer(minLength: 0)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(model.isSelected(pick) ? [.isSelected] : [])
            }
            Button { browsing = true } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(Labels.NewMachine.all)
                        under(ui(.browseMachineCatalogue))
                    }
                    Spacer()
                    Image(systemName: "chevron.right").foregroundStyle(.secondary)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .keyboardShortcut("f", modifiers: .command)
            if model.offerings.indices.contains(model.selected) && !model.picks.contains(where: model.isSelected) {
                let offering = model.offerings[model.selected]
                LabeledContent(Labels.NewMachine.model, value: model.label(offering))
                if !offering.hasDisplay { under("This machine has no graphics. You use it through the console.") }
            }
            if model.needsProm {
                LabeledContent(ui(.bootProm)) {
                    Button(model.bootProm.map { URL(fileURLWithPath: $0).lastPathComponent } ?? ui(.chooseFile)) {
                        if let file = PathPicker.choose(ui(.choose)) { model.bootProm = file.path }
                    }
                }
            }
        }
    }

    private var name: some View {
        Section {
            VStack(alignment: .leading, spacing: 4) {
                TextField(Labels.NewMachine.name, text: $model.name).onSubmit { create() }
                if let e = model.error { under(e, bad: true) }
            }
        }
    }

    private var machineBrowser: some View {
        let groups = model.search(query)
        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                Button { browsing = false } label: { Label(ui(.back), systemImage: "chevron.left") }
                    .keyboardShortcut(.cancelAction)
                Text(Labels.NewMachine.all).font(.headline)
            }
            .padding([.top, .horizontal], 16)
            TextField(ui(.searchMachineCatalogue), text: $query)
                .focused($searchFocused)
                .padding(.horizontal, 16)
                .onSubmit {
                    if let first = groups.keys.sorted().first.flatMap({ groups[$0]?.first }) { choose(first) }
                }
            if groups.isEmpty {
                VStack(spacing: 8) {
                    Text(origamiNoMachineMatches(query: query))
                    Button(ui(.clearSearch)) { query = "" }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List {
                    ForEach(groups.keys.sorted(), id: \.self) { family in
                        Section(family) {
                            ForEach(groups[family] ?? [], id: \.self) { index in
                                let offering = model.offerings[index]
                                Button { choose(index) } label: {
                                    HStack {
                                        Text(offering.label)
                                        Spacer()
                                        Text(model.engineName(offering.engine)).foregroundStyle(.secondary)
                                    }
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }
            }
        }
        .onAppear { searchFocused = true }
    }

    private func choose(_ index: Int) {
        model.choose(index)
        browsing = false
        usedBrowser = true
    }

    @ViewBuilder private var disk: some View {
        Section(ui(.disk)) {
            DisclosureGroup(isExpanded: $model.diskExpanded) {
                diskChoices
            } label: {
                VStack(alignment: .leading, spacing: 3) {
                    Text(model.diskTitle)
                    if model.disk == .ready, let readyDisk = model.readyDisk {
                        under(readyDisk.label)
                        if !readyDisk.spaceRequired.isEmpty { under(readyDisk.spaceRequired) }
                    }
                }
            }
            if model.disk == .ready, let hint = model.readyDisk?.loginHint {
                under(hint)
            }
            if let problem = model.catalogueProblem {
                HStack {
                    under(problem)
                    Spacer()
                    Button(ui(.retryMachineCatalogue)) { model.retryReady() }
                }
            }
        }
    }

    @ViewBuilder private var diskChoices: some View {
        Picker(Labels.NewMachine.disk, selection: $model.disk) {
            ForEach(model.options, id: \.title) { o in
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 6) {
                        Text(o.title)
                        if o.recommended { Text(ui(.recommended)).font(.caption).foregroundStyle(Color.accentColor) }
                    }
                    under(o.caption)
                }
                .tag(DiskChoice(o.choice))
            }
        }
        .pickerStyle(.radioGroup).labelsHidden()
        if model.disk == .ready && !model.readyDisks.isEmpty {
            Picker(Labels.NewMachine.release, selection: $model.readyPick) {
                ForEach(model.readyDisks.indices, id: \.self) { Text(model.readyDisks[$0].label).tag($0) }
            }
        }
        if model.disk == .empty {
            LabeledContent(ui(.diskSize)) {
                HStack(spacing: 6) {
                    TextField(ui(.diskSize), value: $model.sizeGB, format: .number).labelsHidden()
                        .multilineTextAlignment(.trailing).frame(width: 70)
                    Text(ui(.gb))
                }
            }
        }
        if model.disk == .image { ImageChoiceView(choice: model.image) }
    }

    @ViewBuilder private var advanced: some View {
        Section {
            DisclosureGroup(isExpanded: $model.advancedOpen) {
                if model.canPickEngine {
                    Picker(Labels.NewMachine.engine, selection: $model.engine) {
                        ForEach(model.engines, id: \.self) { Text(model.engineName($0)).tag(String?.some($0)) }
                    }
                }
                Picker(Labels.NewMachine.model, selection: $model.selected) {
                    ForEach(model.visible, id: \.self) { Text(model.label(model.offerings[$0])).tag($0) }
                }
                VStack(alignment: .leading, spacing: 4) {
                    TextField(ui(.machineId), text: $model.idText, prompt: Text("1 to 2999"))
                    if let next = model.nextId { under(origamiMachineIdCaption(next: next)) }
                    if let p = model.identityProblem(for: .id) { under(p, bad: true) }
                }
                Picker(ui(.ethernetAddress), selection: $model.useAddress) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(ui(.fromTheMachineId))
                        if let made = model.madeAddress { under(made) }
                    }.tag(false)
                    Text(ui(.custom)).tag(true)
                }
                .pickerStyle(.radioGroup)
                VStack(alignment: .leading, spacing: 4) {
                    TextField(ui(.address), text: $model.addressText, prompt: Text("08:00:69:__:__:__"))
                        .labelsHidden().disabled(!model.useAddress)
                    if let p = model.identityProblem(for: .address) { under(p, bad: true) }
                }
            } label: {
                // The whole header toggles, not only the arrow.
                Button { model.advancedOpen.toggle() } label: {
                    Text(Labels.NewMachine.advanced).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
    }
}

/// The 120 x 90 point card for a product, or its glyph.
struct NewMachineCard: View {
    let product: Product
    var width: CGFloat = 120
    @Environment(\.colorScheme) private var scheme
    var body: some View {
        let height = width * 0.75
        if let id = product.art, let img = Art.image(id, "card-\(scheme == .dark ? "dark" : "light")", points: NSSize(width: width, height: height)) {
            Image(nsImage: img).resizable().interpolation(.high).frame(width: width, height: height)
        } else {
            ChassisGlyph(product: product).scaleEffect(width / 48).frame(width: width, height: height)
        }
    }
}
