import AppKit
import ServiceManagement

struct Usage: Decodable {
    var remaining: Int?
    var reset: TimeInterval?
    var updated: TimeInterval?
    var credits: String?
    var cards: String?
    var short: Int?
    var error: String?

    static func read() -> Usage {
        guard let ptr = qe_query() else { return Usage(error: "读取失败") }
        defer { qe_free(ptr) }
        let bytes = Data(String(cString: ptr).utf8)
        return (try? JSONDecoder().decode(Usage.self, from: bytes)) ?? Usage(error: "返回格式异常")
    }

    var percent: Int? {
        let now = Date().timeIntervalSince1970
        guard let reset, let updated, now < reset, now - updated < 600 else { return nil }
        return remaining
    }

    var details: String {
        guard let value = percent, let reset else {
            return error ?? (updated == nil ? "正在读取额度…" : "数据已过期，单击刷新")
        }
        let date = Date(timeIntervalSince1970: reset)
        let m = max(0, Int(ceil(date.timeIntervalSinceNow / 60)))
        let time = DateFormatter()
        time.dateFormat = "MM/dd HH:mm"
        var rows = ["Codex 周额度剩余   \(value)%",
                    "距离重置   \(m/1440) 天 \(m/60%24) 小时 \(m%60) 分",
                    "重置时间   \(time.string(from: date))"]
        if let short { rows.append("5 小时剩余   \(short)%") }
        rows.append("积分   \(credits ?? "—")     重置卡   \(cards ?? "—")")
        return rows.joined(separator: "\n")
    }
}

func accent(_ n: Int?, _ view: NSView) -> NSColor {
    guard let n else { return .secondaryLabelColor }
    let light = view.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .aqua
    let c = qe_color(Int32(n), light)
    return NSColor(srgbRed: CGFloat(c >> 16) / 255, green: CGFloat((c >> 8) & 255) / 255,
                   blue: CGFloat(c & 255) / 255, alpha: 1)
}

final class Meter: NSView {
    weak var app: Controller?
    private var start: NSPoint?
    private var initial = NSPoint.zero
    private var tracking: NSTrackingArea?
    private var moving = false

    override func draw(_ dirtyRect: NSRect) {
        let n = app?.usage.percent
        let color = accent(n, self)
        let k = bounds.width / 40
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.windowBackgroundColor.withAlphaComponent(0.95)
        shadow.shadowBlurRadius = 2 * k
        let text = n.map { "\($0)%" } ?? "—"
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedDigitSystemFont(ofSize: (n == 100 ? 12 : 14)*k, weight: .bold),
            .foregroundColor: color, .shadow: shadow
        ]
        let size = (text as NSString).size(withAttributes: attributes)
        (text as NSString).draw(at: NSPoint(x: (bounds.width-size.width)/2, y: 80*k), withAttributes: attributes)
        let rect = NSRect(x: 15*k, y: 4*k, width: 10*k, height: 70*k)
        let rail = NSBezierPath(roundedRect: rect, xRadius: 5*k, yRadius: 5*k)
        NSColor.systemGray.withAlphaComponent(0.45).setFill()
        rail.fill()
        NSColor.windowBackgroundColor.withAlphaComponent(0.72).setStroke()
        rail.lineWidth = k
        rail.stroke()
        if let n, n > 0 {
            let fill = NSRect(x: 16*k, y: 5*k, width: 8*k, height: max(4, 68*CGFloat(n)/100)*k)
            color.setFill()
            NSBezierPath(roundedRect: fill, xRadius: 4*k, yRadius: 4*k).fill()
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
        app?.updateIcon()
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.activeAlways, .mouseEnteredAndExited, .inVisibleRect],
                                  owner: self, userInfo: nil)
        tracking = area
        addTrackingArea(area)
    }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseEntered(with event: NSEvent) { if start == nil { app?.showInfo() } }
    override func mouseExited(with event: NSEvent) { app?.hideInfo() }
    override func rightMouseDown(with event: NSEvent) {
        app?.hideInfo()
        if let menu = app?.menu { NSMenu.popUpContextMenu(menu, with: event, for: self) }
    }
    override func mouseDown(with event: NSEvent) {
        start = NSEvent.mouseLocation
        initial = window?.frame.origin ?? .zero
        moving = false
    }
    override func mouseDragged(with event: NSEvent) {
        guard let start, app?.locked == false else { return }
        let p = NSEvent.mouseLocation
        let dx = p.x-start.x, dy = p.y-start.y
        guard moving || abs(dx)+abs(dy)>4 else { return }
        moving = true
        app?.hideInfo()
        window?.setFrameOrigin(NSPoint(x: initial.x+dx, y: initial.y+dy))
    }
    override func mouseUp(with event: NSEvent) {
        start = nil
        if moving { app?.snap() } else { app?.refresh() }
        moving = false
    }
}

final class Controller: NSObject, NSApplicationDelegate, NSMenuDelegate {
    let prefs = UserDefaults.standard
    let meter = Meter()
    let menu = NSMenu()
    let label = NSTextField(labelWithString: "")
    let slider = NSSlider(value: 100, minValue: 70, maxValue: 180, target: nil, action: nil)
    let panel = Controller.makePanel()
    let tip = Controller.makePanel()
    var item: NSStatusItem?
    var usage = Usage()
    var busy = false
    var locked: Bool { prefs.bool(forKey: "locked") }
    var scale: CGFloat { CGFloat(prefs.double(forKey: "scale")) / 100 }
    static func makePanel() -> NSPanel {
        let p = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                        backing: .buffered, defer: false)
        p.isFloatingPanel = true
        p.hidesOnDeactivate = false
        p.level = .floating
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        p.hasShadow = false
        p.backgroundColor = .clear
        p.isOpaque = false
        p.isReleasedWhenClosed = false
        return p
    }
    func applicationDidFinishLaunching(_ notification: Notification) {
        prefs.register(defaults: ["scale":100.0, "height":0.5])
        meter.app = self
        panel.contentView = meter
        tip.ignoresMouseEvents = true
        let glass = NSVisualEffectView()
        glass.material = .popover
        glass.state = .active
        glass.wantsLayer = true
        glass.layer?.cornerRadius = 12
        glass.layer?.masksToBounds = true
        tip.contentView = glass
        label.font = .systemFont(ofSize: 13, weight: .medium)
        label.maximumNumberOfLines = 0
        label.cell?.wraps = true
        label.isSelectable = false
        glass.addSubview(label)
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item?.button?.target = self
        item?.button?.action = #selector(statusClick)
        item?.button?.sendAction(on: [.leftMouseUp, .rightMouseUp])
        makeMenu()
        position()
        panel.orderFrontRegardless()
        updateIcon()
        refresh()
        Timer.scheduledTimer(withTimeInterval: 300, repeats: true) { [weak self] _ in self?.refresh() }
        Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in self?.redraw() }
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(woke(_:)),
            name: NSWorkspace.didWakeNotification, object: nil)
    }

    func applicationDidChangeScreenParameters(_ notification: Notification) { position() }
    @objc func woke(_ notification: Notification) { position(); refresh() }
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        panel.orderFrontRegardless()
        return true
    }
    func screenID(_ screen: NSScreen) -> String {
        String(describing: screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] ?? "")
    }
    func position() {
        guard let screen = NSScreen.screens.first(where: { screenID($0) == prefs.string(forKey:"screen") })
                ?? NSScreen.main else { return }
        let a = screen.visibleFrame
        let w = 40*scale, h = 100*scale
        let x = prefs.bool(forKey:"left") ? a.minX : a.maxX-w
        let y = min(a.maxY-h, max(a.minY, a.minY + a.height*CGFloat(prefs.double(forKey:"height")) - h/2))
        panel.setFrame(NSRect(x:x,y:y,width:w,height:h), display:true)
        hideInfo()
    }
    func snap() {
        let p = NSEvent.mouseLocation
        guard let screen = NSScreen.screens.first(where: { $0.frame.contains(p) }) ?? panel.screen else { return }
        let a = screen.visibleFrame
        prefs.set(screenID(screen), forKey:"screen")
        prefs.set(p.x<a.midX, forKey:"left")
        prefs.set(Double((panel.frame.midY-a.minY)/max(1,a.height)), forKey:"height")
        position()
    }
    func showInfo() {
        guard panel.isVisible, let a = panel.screen?.visibleFrame else { return }
        label.stringValue = usage.details
        let h: CGFloat = usage.percent == nil ? 66 : (usage.short == nil ? 108 : 128)
        let b = panel.frame
        let x = b.midX<a.midX ? b.maxX+6 : b.minX-260
        tip.setFrame(NSRect(x:x,y:min(a.maxY-h,max(a.minY,b.midY-h/2)),width:254,height:h), display:true)
        label.frame = NSRect(x:15,y:6,width:224,height:h-12)
        tip.orderFrontRegardless()
    }
    func hideInfo(){ tip.orderOut(nil) }
    func updateIcon(){
        guard let button = item?.button else { return }
        let n = usage.percent
        let text = n.map {String($0)} ?? "–"
        let size = NSSize(width:22,height:22)
        let icon = NSImage(size:size)
        icon.lockFocus()
        let color = accent(n, button)
        let circle = NSBezierPath(ovalIn:NSRect(x:1,y:1,width:20,height:20))
        circle.lineWidth = 1.3
        color.setStroke()
        circle.stroke()
        let attr:[NSAttributedString.Key:Any] = [
            .font:NSFont.monospacedDigitSystemFont(ofSize:n == 100 ? 8 : 10,weight:.bold),
            .foregroundColor:color
        ]
        let s = (text as NSString).size(withAttributes:attr)
        (text as NSString).draw(at:NSPoint(x:11-s.width/2,y:11-s.height/2),withAttributes:attr)
        icon.unlockFocus()
        button.image = icon
        button.toolTip = usage.details
    }
    func redraw(){
        meter.needsDisplay = true
        updateIcon()
        if tip.isVisible { showInfo() }
    }
    @objc func refresh(){
        guard !busy else { return }
        busy = true
        DispatchQueue.global(qos:.utility).async {
            let u = Usage.read()
            DispatchQueue.main.async {
                self.busy = false
                self.usage = u
                self.redraw()
                if CommandLine.arguments.contains("--smoke-test") { self.test() }
            }
        }
    }
    func test() {
        showInfo()
        guard usage.percent == 68, usage.short == 91, usage.cards == "1 张",
              tip.isVisible, panel.isVisible, item?.button?.image != nil else { exit(2) }
        hideInfo()
        toggle()
        guard !panel.isVisible else { exit(3) }
        toggle()
        let original = slider.doubleValue
        slider.doubleValue = 130
        resize()
        guard abs(panel.frame.width-52)<1 else { exit(4) }
        slider.doubleValue = original
        resize()
        print("Quota Edge: AppKit smoke test passed")
        exit(0)
    }
    @objc func statusClick(){
        if let e = NSApp.currentEvent, let button = item?.button,
           e.type == .rightMouseUp || e.modifierFlags.contains(.control) {
            NSMenu.popUpContextMenu(menu,with:e,for:button)
        } else { toggle() }
    }
    @objc func toggle(){
        hideInfo()
        if panel.isVisible { panel.orderOut(nil) } else { position();panel.orderFrontRegardless() }
    }
    @objc func resize(){
        prefs.set(slider.doubleValue.rounded(),forKey:"scale")
        position()
    }
    @objc func lockPosition(){ prefs.set(!locked,forKey:"locked") }
    @objc func resetPosition(){
        for key in ["screen","height","left"] { prefs.removeObject(forKey:key) }
        position()
        panel.orderFrontRegardless()
    }
    @objc func openUsage(){
        if let url = URL(string:"https://chatgpt.com/codex/settings/usage") { NSWorkspace.shared.open(url) }
    }
    @objc func login(){
        let service = SMAppService.mainApp
        do {
            switch service.status {
            case .enabled: try service.unregister()
            case .requiresApproval: SMAppService.openSystemSettingsLoginItems()
            default: try service.register()
            }
        } catch { NSAlert(error:error).runModal() }
    }
    @objc func quit(){ NSApp.terminate(nil) }
    func makeMenu(){
        menu.delegate = self
        func add(_ title:String, _ action:Selector){
            menu.addItem(withTitle:title,action:action,keyEquivalent:"").target = self
        }
        add("立即刷新",#selector(refresh))
        add("打开官方用量页",#selector(openUsage))
        menu.addItem(.separator())
        slider.target = self
        slider.action = #selector(resize)
        slider.isContinuous = true
        slider.doubleValue = scale*100
        slider.setAccessibilityLabel("悬浮条大小")
        let holder = NSView(frame:NSRect(x:0,y:0,width:220,height:32))
        slider.frame = holder.bounds.insetBy(dx:14,dy:4)
        holder.addSubview(slider)
        let sizeItem = NSMenuItem()
        sizeItem.view = holder
        menu.addItem(sizeItem)
        add("锁定位置",#selector(lockPosition))
        add("回到右侧中间",#selector(resetPosition))
        add("登录时启动",#selector(login))
        add("隐藏悬浮条",#selector(toggle))
        menu.addItem(.separator())
        add("退出 Quota Edge",#selector(quit))
    }
    func menuNeedsUpdate(_ menu: NSMenu) {
        for entry in menu.items {
            switch entry.action {
            case #selector(toggle): entry.title = panel.isVisible ? "隐藏悬浮条" : "显示悬浮条"
            case #selector(lockPosition): entry.state = locked ? .on : .off
            case #selector(login):
                entry.state = SMAppService.mainApp.status == .enabled ? .on : .off
                entry.title = SMAppService.mainApp.status == .requiresApproval ? "在系统设置中批准启动…" : "登录时启动"
            default: break
            }
        }
    }
}

let application = NSApplication.shared
let controller = Controller()
application.setActivationPolicy(.accessory)
application.delegate = controller
application.run()
