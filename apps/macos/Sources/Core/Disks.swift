// Disk images in New Machine and Settings: choosing a file, where it lives, how a CHD keeps changes, and
// the OS badge. The core says what a file is; this holds what the person picked.

import AppKit
import Combine
import Foundation
import SwiftUI

/// The one place a file is chosen. The self-test queues answers because an open panel cannot be driven headless.
@MainActor
enum PathPicker {
    static var answers: [URL] = []

    static func choose(_ prompt: String, folder: Bool = false) -> URL? {
        if !answers.isEmpty { return answers.removeFirst() }
        let panel = NSOpenPanel()
        panel.prompt = prompt
        panel.canChooseDirectories = folder
        panel.canChooseFiles = !folder
        return panel.runModal() == .OK ? panel.url : nil
    }

    static func chooseFolder(_ prompt: String) -> URL? {
        if !answers.isEmpty { return answers.removeFirst() }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true; panel.canChooseFiles = false; panel.prompt = prompt
        return panel.runModal() == .OK ? panel.url : nil
    }
}

/// One image the person chose and the questions about it.
@MainActor
final class ImageChoice: ObservableObject {
    @Published private(set) var path: URL?
    @Published private(set) var check: OrigamiDiskImageCheck?
    /// What the disk holds, the core's Reading… until it says; empty when the OS is not recognised.
    @Published private(set) var badge = ui(.reading)
    /// The core's sentence when the file could not be read at all.
    @Published private(set) var problem: String?
    @Published var copy = true
    /// A CHD keeps changes apart from the image unless told to save into it.
    @Published var apart = true
    /// The machine the image is for, the place Settings adds it at, and the Windows the person says is on it.
    @Published var product = ""
    var place: OrigamiScsiAddress?
    @Published var windows: OrigamiWindowsRelease?
    private let core: @MainActor () -> OrigamiCore?
    private let machine: String?
    private var generation = 0

    /// `machine` is the machine the image is for, once it exists.
    init(core: @escaping @MainActor () -> OrigamiCore?, machine: String?) {
        self.core = core
        self.machine = machine
    }

    func choose() { if let url = PathPicker.choose(ui(.choose)) { set(url) } }

    func set(_ url: URL) {
        guard let core = core() else { return }
        path = url; check = nil; problem = nil; windows = nil; badge = ui(.reading)
        generation += 1
        let mine = generation, machine = machine
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try core.checkDiskImage(path: url.path, machine: machine) }
            let os = ((try? core.diskOs(path: url.path)) ?? nil) ?? ""
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard mine == self.generation else { return }
                    switch result {
                    case .success(let c): self.check = c; self.badge = os
                    case .failure(let e): self.problem = SettingsModel.say(e)
                    }
                }
            }
        }
    }

    /// No image, and a read still going is not to bring one back.
    func forget() {
        path = nil; check = nil; problem = nil; windows = nil; badge = ui(.reading)
        generation += 1
    }

    private var verdict: OrigamiImageVerdict? { check.map { origamiImageVerdict(check: $0, copy: copy) } }

    /// The line under the choices, and whether it is a warning; the core words it.
    var note: (text: String, bad: Bool)? {
        if let p = problem { return (p, true) }
        guard let v = verdict, let n = v.note else { return nil }
        return (n, v.warning)
    }

    /// The core's warning and question about the Windows on the image.
    var question: OrigamiWindowsQuestion? {
        guard let check else { return nil }
        if let place { return origamiWindowsQuestionAt(product: product, windows: check.windows, target: place) }
        return origamiWindowsQuestion(product: product, windows: check.windows)
    }

    /// The person's answer, when the core asks.
    var answer: OrigamiWindowsRelease? { question?.ask == true ? windows : nil }

    /// Whether the image can be added as chosen.
    var ready: Bool { (verdict?.ready ?? false) && (question?.ask != true || windows != nil) }

    var overlay: Bool { apart && (check?.isChd ?? false) }

    /// The system disk for a new machine; nil until the image can be added.
    var system: OrigamiSystemDisk? {
        guard ready, let p = path else { return nil }
        return .image(path: p.path, copy: copy, overlay: overlay)
    }
}

/// The questions about one chosen image, as New Machine and Add Disk Image both ask them.
struct ImageChoiceView: View {
    @ObservedObject var choice: ImageChoice
    private let labels = origamiDiskLabels()

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Button(ui(.chooseAnImage)) { choice.choose() }
                if let p = choice.path {
                    Text(p.lastPathComponent).lineLimit(1).truncationMode(.middle)
                    if let c = choice.check { Text(origamiSizeLabel(bytes: c.bytes)).foregroundStyle(.secondary) }
                    if choice.problem == nil, !choice.badge.isEmpty { Text(choice.badge).foregroundStyle(.secondary) }
                }
            }
            if choice.check != nil {
                Picker(ui(.whereShouldTheDiskLive), selection: $choice.copy) {
                    Text(labels.place[0]).tag(true)
                    Text(labels.place[1]).tag(false)
                }.pickerStyle(.radioGroup)
                if choice.check?.isChd == true {
                    Picker(ui(.howShouldChangesBeKept), selection: $choice.apart) {
                        Text(labels.keep[0]).tag(true)
                        Text(labels.keep[1]).tag(false)
                    }.pickerStyle(.radioGroup)
                }
            }
            if let warning = choice.question?.warning {
                Text(warning).font(.caption).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
            }
            if choice.question?.ask == true {
                Picker(ui(.whichWindowsIsOnThisDisk), selection: $choice.windows) {
                    Text(ui(.windowsNt40)).tag(OrigamiWindowsRelease?.some(.nt40))
                    Text(ui(.windows2000)).tag(OrigamiWindowsRelease?.some(.windows2000))
                }.pickerStyle(.radioGroup)
            }
            if let n = choice.note {
                Text(n.text).font(.caption).foregroundStyle(n.bad ? Color.red : Color.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(labels.sameKind).font(.caption).foregroundStyle(.secondary)
        }
    }
}

/// A long operation's progress line and bar, with Cancel.
struct OperationProgress: View {
    let progress: (fraction: Double, text: String)
    let cancel: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ProgressView(value: progress.fraction)
            HStack { Text(progress.text).font(.caption).foregroundStyle(.secondary); Spacer(); Button(ui(.cancel), action: cancel) }
        }
    }
}
