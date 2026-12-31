// Names all three apps show in the same places. The docs-shots run writes them to JSON so a check can compare the apps.

import Foundation

enum Labels {
    static var sidebarHeading: String { ui(.machines) }

    /// The New Machine fields in the main form and under Advanced.
    enum NewMachine {
        static let processor = "Processor", cpus = "CPUs", engine = "Engine", model = "Model", name = "Name", disk = "Disk", advanced = "Advanced"
        static var release: String { origamiDiskLabels().release }
        static let machine = ui(.machine), choose = ui(.chooseAMachine), all = ui(.allMachines)
        static let fields = [machine, all, name, disk, advanced]
        static let expertFields = [model]
    }
}
