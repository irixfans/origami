// Drives the app through the accessibility API, with real mouse and key events.
import AppKit
import ApplicationServices

let out = CommandLine.arguments[2]
var app: AXUIElement!
var appPid: pid_t = 0

func say(_ s: String) { print(s); fflush(stdout) }
func attr(_ e: AXUIElement, _ a: String) -> AnyObject? {
    var v: AnyObject?
    return AXUIElementCopyAttributeValue(e, a as CFString, &v) == .success ? v : nil
}
func str(_ e: AXUIElement, _ a: String) -> String {
    if let s = attr(e, a) as? String { return s }
    if let n = attr(e, a) as? NSNumber { return n.stringValue }
    return ""
}
func kids(_ e: AXUIElement) -> [AXUIElement] { attr(e, kAXChildrenAttribute) as? [AXUIElement] ?? [] }
func frame(_ e: AXUIElement) -> CGRect {
    var p = CGPoint.zero, s = CGSize.zero
    if let v = attr(e, kAXPositionAttribute) { AXValueGetValue(v as! AXValue, .cgPoint, &p) }
    if let v = attr(e, kAXSizeAttribute) { AXValueGetValue(v as! AXValue, .cgSize, &s) }
    return CGRect(origin: p, size: s)
}
func walk(_ e: AXUIElement, _ depth: Int, _ visit: (AXUIElement, Int) -> Void) {
    visit(e, depth)
    if depth < 30 { for k in kids(e) { walk(k, depth + 1, visit) } }
}
// Windows only: the menu bar is long and never what is wanted.
func roots() -> [AXUIElement] { attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? [] }
func texts(_ e: AXUIElement) -> [String] {
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, kAXPlaceholderValueAttribute].map { str(e, $0) }.filter { !$0.isEmpty }
}
func describe(_ e: AXUIElement) -> String {
    let f = frame(e)
    var s = str(e, kAXRoleAttribute) + " " + texts(e).map { "«\($0)»" }.joined(separator: " ")
    s += " @\(Int(f.minX)),\(Int(f.minY)) \(Int(f.width))x\(Int(f.height))"
    if (attr(e, kAXEnabledAttribute) as? Bool) == false { s += " DISABLED" }
    if (attr(e, kAXFocusedAttribute) as? Bool) == true { s += " FOCUSED" }
    return s
}
func dump() { for r in roots() { walk(r, 0) { e, d in say(String(repeating: " ", count: d) + describe(e)) } } }
/// Elements of `role` (any if "*") with a text equal to `want`, or containing it where none is equal.
func find(_ role: String, _ want: String) -> [AXUIElement] {
    var exact: [AXUIElement] = [], part: [AXUIElement] = []
    for r in roots() {
        walk(r, 0) { e, _ in
            guard role == "*" || str(e, kAXRoleAttribute) == role else { return }
            if want.isEmpty || texts(e).contains(want) { exact.append(e) }
            else if texts(e).contains(where: { $0.localizedCaseInsensitiveContains(want) }) { part.append(e) }
        }
    }
    return exact.isEmpty ? part : exact
}
/// Scroll the sheet until `e` is inside what it shows.
func reveal(_ e: AXUIElement) {
    for _ in 0..<40 {
        var area = CGRect.null
        for r in roots() { walk(r, 0) { s, _ in
            if str(s, kAXRoleAttribute) == "AXSheet" { walk(s, 0) { c, _ in if area.isNull && str(c, kAXRoleAttribute) == "AXScrollArea" { area = frame(c) } } }
        } }
        let f = frame(e)
        var inside = false
        walk(e, 0) { _, _ in }
        for r in roots() { walk(r, 0) { s, _ in
            if str(s, kAXRoleAttribute) == "AXScrollArea" && frame(s) == area { walk(s, 0) { c, _ in if CFEqual(c, e) { inside = true } } }
        } }
        if area.isNull || !inside || (f.midY > area.minY + 8 && f.midY < area.maxY - 8) { return }
        mouse(.mouseMoved, CGPoint(x: area.midX, y: area.midY))
        CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: f.midY >= area.maxY - 8 ? -40 : 40, wheel2: 0, wheel3: 0)?.post(tap: .cghidEventTap)
        spin(0.2)
    }
}
func spin(_ s: Double) { RunLoop.current.run(until: Date().addingTimeInterval(s)) }
func mouse(_ type: CGEventType, _ p: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
    spin(0.08)
}
func click(_ p: CGPoint) { mouse(.mouseMoved, p); mouse(.leftMouseDown, p); mouse(.leftMouseUp, p) }
let codes: [String: CGKeyCode] = ["return": 36, "tab": 48, "space": 49, "delete": 51, "escape": 53, "down": 125, "up": 126,
                                  "a": 0, "g": 5, "n": 45, "f": 3, "q": 12, "r": 15, "w": 13, "p": 35]
func key(_ combo: String) {
    var flags: CGEventFlags = []
    var parts = combo.split(separator: "+").map(String.init)
    let last = parts.removeLast()
    if parts.contains("cmd") { flags.insert(.maskCommand) }
    if parts.contains("opt") { flags.insert(.maskAlternate) }
    if parts.contains("shift") { flags.insert(.maskShift) }
    for down in [true, false] {
        let e = CGEvent(keyboardEventSource: nil, virtualKey: codes[last]!, keyDown: down)
        e?.flags = flags
        e?.post(tap: .cghidEventTap)
        spin(0.05)
    }
}
func type(_ text: String) {
    for c in text {
        let u = Array(String(c).utf16)
        for down in [true, false] {
            let e = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)
            e?.flags = []
            e?.keyboardSetUnicodeString(stringLength: u.count, unicodeString: u)
            e?.post(tap: .cghidEventTap)
            spin(0.02)
        }
    }
}
func shot(_ name: String) {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "\(out)/\(name).png"]
    try? p.run(); p.waitUntilExit()
    say("shot \(name) \(p.terminationStatus)")
}
func attach() -> Bool {
    let end = Date().addingTimeInterval(60)
    while Date() < end {
        if let a = NSRunningApplication.runningApplications(withBundleIdentifier: "fans.irix.Origami").first {
            appPid = a.processIdentifier
            app = AXUIElementCreateApplication(appPid)
            a.activate()
            if !roots().isEmpty { return true }
        }
        spin(0.5)
    }
    return false
}

say("trusted \(AXIsProcessTrusted()) screen \(NSScreen.main?.frame ?? .zero) visible \(NSScreen.main?.visibleFrame ?? .zero)")
guard attach() else { say("FAIL no window"); shot("no-window"); exit(1) }
// One command per line: verb, then tab-separated arguments.
for (n, line) in try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8).split(separator: "\n").enumerated() {
    if line.hasPrefix("#") { say(String(line)); continue }
    let a = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
    say("> \(n + 1) \(a.joined(separator: " "))")
    func arg(_ i: Int) -> String { a.count > i ? a[i] : "" }
    switch a[0] {
    case "dump": dump()
    case "shot": shot(arg(1))
    case "sleep": spin(Double(arg(1))!)
    case "key": key(arg(1)); spin(0.4)
    case "type": type(arg(1)); spin(0.6)
    case "click", "press": // role, text, index
        let found = find(arg(1), arg(2))
        let i = Int(arg(3)) ?? 0
        guard found.indices.contains(i) else { say("FAIL not found: \(arg(1)) «\(arg(2))»"); shot("fail-\(n + 1)"); dump(); continue }
        reveal(found[i])
        say("  " + describe(found[i]))
        if a[0] == "press" { AXUIElementPerformAction(found[i], kAXPressAction as CFString) }
        else { let f = frame(found[i]); click(CGPoint(x: f.midX, y: f.midY)) }
        spin(0.8)
    case "triangle": // text of a disclosure group, index; only the arrow opens it
        let found = find("AXDisclosureTriangle", arg(1))
        guard let e = found.first else { say("FAIL no triangle «\(arg(1))»"); shot("fail-\(n + 1)"); dump(); continue }
        say("  " + describe(e))
        reveal(e)
        let f = frame(e); click(CGPoint(x: f.minX + 26, y: f.midY)); spin(1.2)
    case "watch": // name, count, seconds apart: a picture and the window's words each time
        for i in 1...Int(arg(2))! {
            spin(Double(arg(3))!)
            shot("\(arg(1))-\(i)")
            var seen: [String] = []
            for r in roots() { walk(r, 0) { e, _ in if ["AXStaticText", "AXButton", "AXTextArea"].contains(str(e, kAXRoleAttribute)) { seen += texts(e).map { String($0.suffix(200)) } } } }
            say("watch \(i): " + seen.joined(separator: " | "))
        }
    case "focus": // what has the keyboard
        if let e = attr(app, kAXFocusedUIElementAttribute) { say("  keyboard is on: " + describe(e as! AXUIElement)) } else { say("  keyboard is on: nothing") }
    case "screen": // width, height, on this throwaway runner, for as long as this program runs
        let modes = (CGDisplayCopyAllDisplayModes(CGMainDisplayID(), nil) as? [CGDisplayMode]) ?? []
        say("  modes " + modes.map { "\($0.width)x\($0.height)" }.joined(separator: " "))
        if let m = modes.first(where: { $0.width == Int(arg(1))! && $0.height == Int(arg(2))! }) {
            say("  set \(CGDisplaySetDisplayMode(CGMainDisplayID(), m, nil).rawValue)"); spin(5)
        } else { say("FAIL no such mode") }
    case "size": // width, height of the window; the app clamps to its smallest
        if let w = roots().first {
            var z = CGSize(width: Double(arg(1))!, height: Double(arg(2))!)
            AXUIElementSetAttributeValue(w, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &z)!)
            spin(2); say("  " + describe(w))
        }
    case "find": for e in find(arg(1), arg(2)) { say("  " + describe(e)) }
    case "wait": // text, seconds
        let end = Date().addingTimeInterval(Double(arg(2))!)
        while find("*", arg(1)).isEmpty && Date() < end { spin(1) }
        say(find("*", arg(1)).isEmpty ? "FAIL waited for «\(arg(1))»" : "  seen «\(arg(1))»")
    case "pages": // name, count: scroll the list under the first window and record every page
        guard let list = find("AXScrollArea", "").last else { say("FAIL no scroll area"); continue }
        let f = frame(list)
        mouse(.mouseMoved, CGPoint(x: f.midX, y: f.midY))
        var before = ""
        for page in 1...Int(arg(2))! {
            var seen: [String] = []
            walk(list, 0) { e, _ in if str(e, kAXRoleAttribute) == "AXStaticText" || str(e, kAXRoleAttribute) == "AXButton" { seen += texts(e) } }
            let now = seen.joined(separator: " | ")
            shot("\(arg(1))-\(page)")
            say("page \(page): \(now)")
            var shift = -Int32(f.height * 0.8)
            while shift < 0 {
                CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: max(shift, -40), wheel2: 0, wheel3: 0)?.post(tap: .cghidEventTap)
                shift += 40; spin(0.03)
            }
            spin(0.8)
            if now == before { break }
            before = now
        }
    case "at": click(CGPoint(x: Double(arg(1))!, y: Double(arg(2))!)); spin(0.8)
    case "sh": // a check from outside the app
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/bin/bash")
        p.arguments = ["-c", arg(1)]
        try? p.run(); p.waitUntilExit()
    case "when": // role, text: press it the moment it is there and enabled
        let end = Date().addingTimeInterval(60)
        var done = false
        while !done && Date() < end {
            if let e = find(arg(1), arg(2)).first, (attr(e, kAXEnabledAttribute) as? Bool) != false {
                AXUIElementPerformAction(e, kAXPressAction as CFString)
                say("  pressed at \(Date().timeIntervalSince1970): " + describe(e)); done = true
            } else { spin(0.1) }
        }
        if !done { say("FAIL never there: \(arg(2))"); dump() }
    case "openmenu": // menu title, picture name: open it, take it and list its items
        if let bar = attr(app, kAXMenuBarAttribute), let top = kids(bar as! AXUIElement).first(where: { str($0, kAXTitleAttribute) == arg(1) }) {
            AXUIElementPerformAction(top, kAXPressAction as CFString); spin(1.5)
            shot(arg(2))
            walk(top, 0) { e, _ in if str(e, kAXRoleAttribute) == "AXMenuItem" { say("  item " + describe(e)) } }
            key("escape"); spin(1)
        } else { say("FAIL no menu \(arg(1))") }
    case "windows": // menu items open anywhere in the windows
        for r in roots() { walk(r, 0) { e, _ in if str(e, kAXRoleAttribute) == "AXMenuItem" { say("  item " + describe(e)) } } }
    case "menu": // menu title, item title
        var done = false
        if let bar = attr(app, kAXMenuBarAttribute), let top = kids(bar as! AXUIElement).first(where: { str($0, kAXTitleAttribute) == arg(1) }) {
            walk(top, 0) { e, _ in
                if !done && str(e, kAXRoleAttribute) == "AXMenuItem" && str(e, kAXTitleAttribute) == arg(2) {
                    say("  " + describe(e))
                    done = AXUIElementPerformAction(e, kAXPressAction as CFString) == .success
                }
            }
        }
        say(done ? "  chose \(arg(2))" : "FAIL no menu item \(arg(2))"); spin(1)
    default: say("FAIL unknown \(a[0])")
    }
}
