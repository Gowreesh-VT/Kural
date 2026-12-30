import KuralEngine
import SwiftUI

struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.openWindow) private var openWindow
    @State private var name = ""

    var body: some View {
        ZStack {
            if model.engine == nil {
                EmptyPage("Kural couldn't open", model.message ?? "Quit Kural and open it again.", "exclamationmark.triangle")
            } else if !model.settings.consentGiven {
                WelcomeView().transition(.opacity)
            } else {
                HStack(spacing: 0) {
                    Sidebar().frame(width: 212)
                    detail.background(Color.page).overlay(alignment: .bottom) { UndoToast() }
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Color.hairline))
                        .padding([.vertical, .trailing], 8)
                }
                .background(Color.side).ignoresSafeArea(edges: .top)
                .transition(.opacity)
            }
        }
        .animation(Motion.smooth, value: model.settings.consentGiven)
        .onAppear { model.openWindow = { openWindow(id: "main") } }
        .alert(
            "Kural",
            isPresented: Binding {
                model.message != nil && model.inFront && model.engine != nil
            } set: {
                if !$0 { model.message = nil }
            }
        ) {
            Button("OK") {}
        } message: {
            Text(model.message ?? "")
        }
        .alert(
            model.folderDraft?.id == nil ? "New Folder" : "Rename Folder",
            isPresented: Binding {
                model.folderDraft != nil
            } set: {
                if !$0 { model.folderDraft = nil }
            }, presenting: model.folderDraft
        ) { draft in
            TextField("Name", text: $name)
            Button(draft.id == nil ? "Create" : "Rename") {
                var new = draft
                new.name = name
                model.save(new)
            }
            Button("Cancel", role: .cancel) {}
        }
        .onChange(of: model.folderDraft) { _, new in if let new { name = new.name } }
    }

    private var detail: some View {
        ZStack {
            if let id = model.open, let meeting = model.meetings.first(where: { $0.id == id }) {
                TranscriptView(meeting: meeting).id(id).transition(Motion.enter(x: 24))
            } else {
                Group {
                    switch model.page {
                    case .meetings: HomeView().id(model.shownFolder)
                    case .starred: StarredView()
                    case .people: PeopleView()
                    case .dictionary: DictionaryView()
                    case .trash: TrashView()
                    }
                }
                .transition(Motion.enter(y: 6))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(Motion.smooth, value: model.open)
        .animation(Motion.smooth, value: model.page).animation(Motion.smooth, value: model.shownFolder)
    }
}

private struct Sidebar: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: SideRow.gap) {
                Logo().fill(Color.kural).frame(width: SideRow.icon, height: 18)
                Text("Kural").font(Font(Typeface.font(16, .semibold)))
            }
            .padding(.horizontal, SideRow.inset).padding(.bottom, 16).accessibilityHidden(true)
            ForEach(Page.allCases, id: \.self) { page in
                SideRow(page.rawValue, page.image, chosen: model.page == page && model.shownFolder == nil) { model.go(page) }
            }
            HStack {
                Text("Folders").font(.tiny).foregroundStyle(.secondary).accessibilityAddTraits(.isHeader)
                Spacer()
                Button("New Folder", systemImage: "plus") { model.folderDraft = FolderDraft() }.buttonStyle(IconButton()).help("New folder")
            }
            .padding(.leading, SideRow.inset).padding(.trailing, 4).padding(.top, 16)
            ScrollView {
                VStack(spacing: 2) {
                    ForEach(model.folders, id: \.id) { folder in
                        SideRow(folder.name, "folder", count: Int(folder.meetings), chosen: model.shownFolder == folder.id) {
                            model.go(.meetings, folder: folder.id)
                        }
                        .contextMenu { FolderActions(folder: folder) }
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            SettingsLink { SideLabel("Settings", "gearshape") }.buttonStyle(.plain)
        }
        // Below the window's own buttons.
        .padding(.top, 48).padding(.horizontal, 10).padding(.bottom, 12)
        .accessibilityElement(children: .contain).accessibilityLabel("Sidebar")
    }
}

struct FolderActions: View {
    @Environment(AppModel.self) private var model
    let folder: Folder

    var body: some View {
        Button("Rename…") { model.folderDraft = FolderDraft(id: folder.id, name: folder.name) }
        if !folder.titles.isEmpty {
            Menu("New Meetings Added Here") {
                ForEach(folder.titles, id: \.self) { title in Button("Stop for “\(title)”") { model.stopFiling(title) } }
            }
        }
        Button("Delete Folder") { model.delete(folder) }
    }
}

/// One line of the sidebar. Icons share a column, whatever their own width is.
private struct SideRow: View {
    static let (icon, gap, inset): (CGFloat, CGFloat, CGFloat) = (20, 10, 10)
    let title: String
    let image: String
    let count: Int
    let chosen: Bool
    let action: () -> Void

    init(_ title: String, _ image: String, count: Int = 0, chosen: Bool, action: @escaping () -> Void) {
        (self.title, self.image, self.count, self.chosen, self.action) = (title, image, count, chosen, action)
    }

    var body: some View {
        Button(action: action) { SideLabel(title, image, count: count, chosen: chosen) }.buttonStyle(.plain)
            .accessibilityLabel(title).accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

private struct SideLabel: View {
    let title: String
    let image: String
    let count: Int
    let chosen: Bool
    @State private var over = false

    init(_ title: String, _ image: String, count: Int = 0, chosen: Bool = false) {
        (self.title, self.image, self.count, self.chosen) = (title, image, count, chosen)
    }

    var body: some View {
        HStack(spacing: SideRow.gap) {
            Image(systemName: image).font(.system(size: 14)).frame(width: SideRow.icon)
                .foregroundStyle(chosen ? AnyShapeStyle(Color.kural) : AnyShapeStyle(.secondary))
            Text(title).font(.strong).lineLimit(1)
            Spacer(minLength: 0)
            if count > 0 { Text("\(count)").font(.small).monospacedDigit().foregroundStyle(.secondary) }
        }
        .padding(.horizontal, SideRow.inset).frame(height: 34)
        .background(chosen ? Color.sideRow : over ? .hover : .clear, in: RoundedRectangle(cornerRadius: 8))
        .contentShape(Rectangle()).onHover { over = $0 }
        .animation(Motion.quick, value: over).animation(Motion.quick, value: chosen)
    }
}

/// The name of a page, with what belongs beside it.
struct PageHead<Actions: View>: View {
    let title: String
    var detail: String?
    @ViewBuilder var actions: Actions

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            Text(title).font(.pageTitle).accessibilityAddTraits(.isHeader)
            if let detail { Text(detail).foregroundStyle(.secondary).contentTransition(.numericText()) }
            Spacer()
            actions
        }
        .padding(.horizontal, 28).padding(.top, 20).padding(.bottom, 20)
    }
}

extension PageHead where Actions == EmptyView {
    init(_ title: String, _ detail: String? = nil) { self.init(title: title, detail: detail) {} }
}

/// Takes the last change back, for a while after it.
private struct UndoToast: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        ZStack {
            if let last = model.undoable {
                HStack(spacing: 12) {
                    Text(last.text).lineLimit(1)
                    if let word = model.offer {
                        Button("Always write “\(word.to)” for “\(word.from)”") { model.learn(word) }.lineLimit(1)
                    }
                    if let rule = last.rule {
                        Button("Always put “\(rule.title)” here") { model.always(rule) }.lineLimit(1)
                    }
                    Button("Undo") { model.undo() }.keyboardShortcut("z").fontWeight(.medium)
                }
                .font(.plain).buttonStyle(.borderless).tint(.kural)
                .padding(.horizontal, 16).frame(height: 36)
                .background(Color.raised, in: Capsule()).overlay(Capsule().strokeBorder(Color.hairline))
                .shadow(color: .black.opacity(0.14), radius: 10, y: 3)
                .padding(.horizontal, 24).padding(.bottom, model.open == nil ? 20 : 84)
                .id(last.id).transition(Motion.enter(y: 16))
                .onAppear { AccessibilityNotification.Announcement("\(last.text). Undo with Command Z.").post() }
            }
        }
        .animation(Motion.pill, value: model.undoable)
    }
}

/// Times and lengths as people write them.
enum Show {
    static func clock(_ ms: Int64) -> String { date(ms).formatted(date: .omitted, time: .shortened) }
    static func date(_ ms: Int64) -> Date { Date(timeIntervalSince1970: Double(ms) / 1000) }

    /// 1:02:03 or 12:47.
    static func position(_ seconds: TimeInterval) -> String {
        let all = Int(max(0, seconds))
        let (h, m, s) = (all / 3600, all / 60 % 60, all % 60)
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }

    static func length(_ ms: Int64) -> String {
        let minutes = Int((Double(ms) / 60_000).rounded())
        if ms < 60_000 { return "\(ms / 1000) s" }
        return minutes < 60 ? "\(minutes) min" : "\(minutes / 60) h \(minutes % 60) min"
    }

    static func day(_ date: Date) -> String {
        let calendar = Calendar.current
        if calendar.isDateInToday(date) { return "Today" }
        if calendar.isDateInYesterday(date) { return "Yesterday" }
        return date.formatted(.dateTime.weekday(.wide).day().month(.wide).year())
    }
}
