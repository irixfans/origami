// Names all three apps show in the same places. The docs-shots run writes them to JSON so a check can compare the apps.

import Foundation

enum Labels {
    static var sidebarHeading: String { ui(.machines) }

    /// The New Machine fields in the main form and under Advanced.
    enum NewMachine {
        static let engine = "Engine", model = "Model", name = "Name", disk = "Disk", advanced = "Advanced"
        static var release: String { origamiDiskLabels().release }
        static let choose = ui(.chooseAMachine), all = ui(.allMachines)
        static let fields = [choose, all, disk, name, advanced]
        static let expertFields = [engine, model]
    }
}
