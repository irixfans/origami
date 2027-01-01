// The New Machine sheet: a grouped form with Machine, Disk and Advanced; errors stay under their field.

import SwiftUI

struct NewMachineSheet: View {
    @StateObject private var model: NewMachineModel
    @Environment(\.dismiss) private var dismiss
    @State private var browsing = false
    @State private var query = ""
    @FocusState private var searchFocused: Bool
    @FocusState private var machineFocused: Bool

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
                        name
                        if model.hasSelection {
                            disk
                            advanced
                        }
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
        .onAppear { model.load() }
    }

    private func create() {
        model.create { ok in
            if ok { dismiss() }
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
        Section(ui(.machine)) {
            Button { browsing = true } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(model.machinePickerTitle)
                        under(ui(.searchMachineCatalogue))
                    }
                    Spacer()
                    Image(systemName: "chevron.right").foregroundStyle(.secondary)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .keyboardShortcut("f", modifiers: .command)
            .focused($machineFocused)
            .onAppear { machineFocused = true }
            if let choice = model.choice { line(choice) }
            if model.hasSelection, let note = model.offerings[model.selected].screenNote {
                under(note)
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

    /// Processor, CPUs and Engine, behind one line that says all three.
    private func line(_ choice: OrigamiModelChoice) -> some View {
        let now = model.offerings[model.selected]
        return DisclosureGroup(isExpanded: $model.lineOpen) {
            if choice.processors.count > 1 {
                Picker(Labels.NewMachine.processor, selection: Binding(get: { now.processor }, set: { model.change(processor: $0) })) {
                    ForEach(choice.processors, id: \.self) { Text($0).tag($0) }
                }
            } else {
                fixed(Labels.NewMachine.processor, now.processor)
            }
            if choice.cpus.count > 1 {
                Picker(Labels.NewMachine.cpus, selection: Binding(get: { now.cpus }, set: { model.change(cpus: $0) })) {
                    ForEach(choice.cpus, id: \.cpus) { c in
                        Text(c.problem.map { "\(c.cpus): \($0)" } ?? "\(c.cpus)").tag(c.cpus).selectionDisabled(c.problem != nil)
                    }
                }
            } else {
                fixed(Labels.NewMachine.cpus, "\(now.cpus)")
            }
            if choice.engines.count > 1 {
                Picker(Labels.NewMachine.engine, selection: Binding(get: { now.engine }, set: { model.change(engine: $0) })) {
                    ForEach(choice.engines, id: \.self) { Text(model.engineName($0)).tag($0) }
                }
            } else {
                fixed(Labels.NewMachine.engine, model.engineName(now.engine))
            }
        } label: {
            // The whole line toggles, as Advanced does.
            Button { model.lineOpen.toggle() } label: {
                Text(choice.line).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(choice.spoken)
        }
    }

    /// A value with nothing else to pick: text, read with its name.
    private func fixed(_ title: String, _ value: String) -> some View {
        LabeledContent(title, value: value).accessibilityElement(children: .combine)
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
                                        Text(offering.topologyName)
                                        Spacer()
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
        // Set at once, before the field is in the window, the focus is dropped.
        .onAppear { DispatchQueue.main.async { searchFocused = true } }
    }

    private func choose(_ index: Int) {
        model.chooseModel(model.offerings[index].product)
        browsing = false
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
            if let problem = model.readyProblem {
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
                    Text(o.title)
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
                Picker(Labels.NewMachine.model, selection: Binding(get: { model.selected }, set: { model.pick($0) })) {
                    ForEach(model.configurations, id: \.self) { Text(model.configurationLabel($0)).tag($0) }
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
                    TextField(ui(.address), text: $model.addressText, prompt: Text(verbatim: "08:00:69:__:__:__"))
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
