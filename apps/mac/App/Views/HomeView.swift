import KuralEngine
import SwiftUI
import UniformTypeIdentifiers

struct HomeView: View {
    @Environment(AppModel.self) private var model
    @FocusState private var searching: Bool
    @FocusState private var browsing: Bool
    @State private var chosen: String?
    /// The question about a backup folder was answered.
    @AppStorage("backupAsked") private var backupAsked = false
    @AppStorage("calendarAsked") private var calendarAsked = false

    private var folder: Folder? { model.folders.first { $0.id == model.shownFolder } }
    private var showsUpcoming: Bool {
        model.settings.calendar && folder == nil && model.tag == nil
            && (!model.upcoming.isEmpty || !model.meetings.isEmpty && CalendarReader.allowed)
    }

    private var days: [(day: String, meetings: [Meeting])] {
        var days: [(day: String, meetings: [Meeting])] = []
        for meeting in model.meetings where meeting.id != model.live?.id {
            if let folder = model.shownFolder, meeting.folderId != folder { continue }
            if let tag = model.tag, !meeting.tags.contains(tag) { continue }
            let day = Show.day(Show.date(meeting.startedAt))
            if days.last?.day == day { days[days.count - 1].meetings.append(meeting) } else { days.append((day, [meeting])) }
        }
        return days
    }

    private var isSearching: Bool { model.who != nil || !model.query.trimmingCharacters(in: .whitespaces).isEmpty }

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            PageHead(title: folder?.name ?? "Meetings") {
                if let folder {
                    Menu("Folder", systemImage: "ellipsis") { FolderActions(folder: folder) }
                        .menuStyle(.button).buttonStyle(IconButton()).menuIndicator(.hidden).fixedSize()
                }
                SearchField(prompt: "Search meetings", text: $model.query).focused($searching).frame(maxWidth: 240)
                    .background { Button("Search") { searching = true }.keyboardShortcut("f").hidden() }
                if model.live == nil { BigRecordButton() }
            }
            VStack(spacing: 8) {
                if let live = model.live { LiveStrip(live: live) }
                if let file = model.importing {
                    HStack(spacing: 10) {
                        ProgressView().controlSize(.small)
                        Text("Adding “\(file)”").lineLimit(1)
                        Spacer()
                    }
                    .padding(12).background(Color.group, in: RoundedRectangle(cornerRadius: 12)).transition(Motion.enter(y: -8))
                }
                if folder == nil { banners }
            }
            .padding(.horizontal, 16).padding(.bottom, 8)
            if isSearching { people } else if !model.tags.isEmpty { tags }
            ZStack {
                if isSearching {
                    SearchResults().transition(.opacity)
                } else if days.isEmpty, !showsUpcoming {
                    if folder != nil {
                        EmptyPage("This folder is empty", "Right-click a meeting and choose Folder to put it here.", "folder")
                    } else if model.live == nil {
                        EmptyPage(
                            "No meetings yet",
                            "Join a call and Kural will offer to record it. Or press \(Shortcut.show(model.settings.shortcut)) at any time.",
                            "text.quote")
                    } else {
                        Color.clear
                    }
                } else {
                    list
                }
            }
            .animation(Motion.quick, value: isSearching)
        }
        .animation(Motion.smooth, value: model.live?.id)
        .dropDestination(for: URL.self) { files, _ in
            let sounds = files.filter { UTType(filenameExtension: $0.pathExtension).map { $0.conforms(to: .audiovisualContent) } ?? false }
            guard !sounds.isEmpty, model.live == nil, !model.busy else { return false }
            model.bringIn(sounds)
            return true
        }
    }

    private var list: some View {
        ScrollViewReader { scroller in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if showsUpcoming { UpcomingView() }
                    ForEach(days, id: \.day) { day in
                        Text(day.day).font(.tiny).foregroundStyle(.secondary).padding(.leading, 12).padding(.top, 12).padding(.bottom, 8)
                            .accessibilityAddTraits(.isHeader)
                        VStack(spacing: 2) {
                            ForEach(day.meetings, id: \.id) { MeetingRow(meeting: $0, chosen: chosen == $0.id).id($0.id) }
                        }
                        .padding(4).background(Color.group, in: RoundedRectangle(cornerRadius: 12)).padding(.bottom, 12)
                    }
                }
                .padding(.horizontal, 16).padding(.bottom, 24)
            }
            .focusable().focusEffectDisabled().focused($browsing)
            .onKeyPress(.downArrow) { move(1, scroller) }
            .onKeyPress(.upArrow) { move(-1, scroller) }
        }
        .onKeyPress(.return) {
            guard let chosen else { return .ignored }
            model.show(chosen)
            return .handled
        }
        .onDeleteCommand { if let meeting = model.meetings.first(where: { $0.id == chosen }) { model.delete(meeting) } }
        .onAppear { browsing = true }
        .transition(.opacity)
    }

    /// Finds only what one person said.
    @ViewBuilder private var people: some View {
        let known = model.people.filter { $0.meetings > 0 }
        if !known.isEmpty {
            ScrollView(.horizontal) {
                HStack(spacing: 6) {
                    ForEach(known) { person in
                        Button(person.shown) { withAnimation(Motion.quick) { model.who = model.who == person.id ? nil : person.id } }
                            .buttonStyle(.plain).modifier(ChipBack(on: model.who == person.id))
                            .accessibilityAddTraits(model.who == person.id ? .isSelected : [])
                    }
                }
                .font(.small).padding(.horizontal, 28)
            }
            .scrollIndicators(.never).padding(.bottom, 8)
        }
    }

    /// Shows only the meetings with one tag.
    private var tags: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 6) {
                ForEach(model.tags, id: \.self) { tag in
                    Button("#\(tag)") { withAnimation(Motion.smooth) { model.tag = model.tag == tag ? nil : tag } }
                        .buttonStyle(.plain).modifier(ChipBack(on: model.tag == tag))
                        .accessibilityAddTraits(model.tag == tag ? .isSelected : [])
                }
            }
            .font(.small).padding(.horizontal, 28)
        }
        .scrollIndicators(.never).padding(.bottom, 8)
    }

    private func move(_ by: Int, _ scroller: ScrollViewProxy) -> KeyPress.Result {
        let ids = days.flatMap(\.meetings).map(\.id)
        guard !ids.isEmpty else { return .ignored }
        let next = chosen.flatMap(ids.firstIndex).map { min(ids.count - 1, max(0, $0 + by)) } ?? 0
        chosen = ids[next]
        withAnimation(Motion.quick) { scroller.scrollTo(ids[next]) }
        return .handled
    }

    @ViewBuilder private var banners: some View {
        if model.microphoneDenied {
            Banner(text: "Kural isn't allowed to use your microphone, so it can't record.", serious: true) {
                Button("Open System Settings") { SettingsPage.microphone.open() }
            }
        }
        if !model.canTranscribe {
            Banner(text: "The speech model isn't installed. Kural will record, but can't write transcripts yet.") {}
        }
        if !calendarAsked, !model.settings.calendar, model.live == nil {
            Banner(text: "Show your next calls here, from the calendars on this Mac. Google Calendar works too.") {
                Button("Not Now") { withAnimation(Motion.smooth) { calendarAsked = true } }
                Button("Use Calendar") {
                    calendarAsked = true
                    Task { await model.useCalendar() }
                }
            }
        }
        if !backupAsked, model.meetings.count >= 3, model.settings.backupFolder == nil {
            Banner(text: "Your meetings are only on this Mac. Choose a folder for daily backups, best on another disk.") {
                Button("Not Now") { withAnimation(Motion.smooth) { backupAsked = true } }
                Button("Choose Folder…") { model.chooseBackupFolder() }
            }
        }
    }
}

/// The recording that is going on, with everything the small pill has no room for.
private struct LiveStrip: View {
    @Environment(AppModel.self) private var model
    let live: Live

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 14) {
                LiveVoices().frame(width: 72, height: 36)
                VStack(alignment: .leading, spacing: 2) {
                    Text(live.title).font(.heading).lineLimit(1)
                    HStack(spacing: 6) {
                        if live.paused { Text("Paused at") }
                        Clock(live: live)
                    }
                    .foregroundStyle(.secondary)
                }
                Spacer()
                StarButton()
                Button(live.paused ? "Resume" : "Pause") { model.pauseOrResume() }
                Button("Stop") { model.stop() }.buttonStyle(.borderedProminent).tint(.live)
            }
            .disabled(model.busy)
            HStack(spacing: 14) {
                Menu(SourceItems.text(live.using)) { SourceItems(using: live.using) }.menuStyle(.button).buttonStyle(.plain).fixedSize()
                    .disabled(live.using == .nothing)
            }
            .font(.small).foregroundStyle(.secondary)
            NotesView(meeting: live.id)
            ForEach(model.notices) { notice in
                Banner(text: notice.text, serious: notice.serious) {
                    if let fix = notice.fix { Button("Open System Settings") { fix.open() } }
                }
            }
        }
        .padding(16).background(Color.group, in: RoundedRectangle(cornerRadius: 14))
        .animation(Motion.smooth, value: model.notices).animation(Motion.quick, value: live.paused)
        .transition(Motion.enter(y: -8))
    }
}

/// Stars what was just said, and shows how many there are.
private struct StarButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Button {
            model.star()
        } label: {
            Label(model.stars == 0 ? "Star" : "\(model.stars)", systemImage: model.stars == 0 ? "star" : "star.fill")
                .contentTransition(.symbolEffect(.replace))
        }
        .help("Star what was just said (\(Shortcut.show(model.settings.starShortcut)))").accessibilityLabel("Star what was just said")
        .accessibilityValue("\(model.stars) starred")
    }
}

struct SearchField: View {
    let prompt: String
    @Binding var text: String

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField(prompt, text: $text).textFieldStyle(.plain).font(.plain).onExitCommand { text = "" }
            if !text.isEmpty {
                Button("Clear", systemImage: "xmark.circle.fill") { text = "" }
                    .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(.secondary).transition(.opacity)
            }
        }
        .padding(.horizontal, 12).frame(height: 30)
        .background(Color.hover, in: Capsule()).animation(Motion.quick, value: text.isEmpty)
    }
}

private struct MeetingRow: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting
    let chosen: Bool

    private var detail: String {
        let folder = model.shownFolder == nil ? model.folders.first { $0.id == meeting.folderId }?.name : nil
        let tags = meeting.tags.isEmpty ? nil : meeting.tags.map { "#\($0)" }.joined(separator: " ")
        return [Show.length(meeting.durationMs), meeting.shownPeople, folder, tags].compactMap { $0 }.joined(separator: " · ")
    }

    var body: some View {
        HStack(spacing: 16) {
            Text(Show.clock(meeting.startedAt)).font(.small).monospacedDigit().foregroundStyle(.secondary)
                .frame(width: 60, alignment: .leading)
            VStack(alignment: .leading, spacing: 3) {
                Text(meeting.title).font(.strong).lineLimit(1)
                HStack(spacing: 6) {
                    Text(detail)
                    if meeting.unnamed > 0 {
                        Text("· \(meeting.unnamed) unnamed").foregroundStyle(Color.warning).help("Open the meeting to say who they are")
                    }
                }
                .font(.small).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            MeetingStatus(meeting: meeting)
            let others = meeting.people.filter { $0 != "You" }
            if !others.isEmpty { Initials(names: others) }
        }
        .padding(.vertical, 11).padding(.horizontal, 12).modifier(RowBack(chosen: chosen))
        .simultaneousGesture(TapGesture().onEnded { model.show(meeting.id) })
        .contextMenu {
            Button("Open") { model.show(meeting.id) }
            Menu("Folder") { FolderItems(meeting: meeting) }
            Button("Move to Trash") { model.delete(meeting) }
        }
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isButton)
        .accessibilityAction { model.show(meeting.id) }
        .accessibilityAction(named: "Move to Trash") { model.delete(meeting) }
    }
}

struct MeetingStatus: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting

    var body: some View {
        Group {
            switch meeting.state {
            case .recording where model.importing != nil: Text("Adding")
            case .recording: Label("Recording", systemImage: "record.circle").foregroundStyle(Color.live)
            case .paused: Label("Paused", systemImage: "pause.circle")
            case .stopping, .processing:
                if let done = model.progress[meeting.id] {
                    ProgressView(value: done).frame(width: 90).animation(Motion.smooth, value: done)
                        .accessibilityLabel("Writing the transcript")
                } else {
                    Text(model.canTranscribe ? "Writing the transcript" : "Saving")
                }
            case .failed:
                Label(meeting.errorCode == "interrupted" ? "Cut short" : "Not finished", systemImage: "exclamationmark.triangle")
                    .foregroundStyle(Color.warning)
            case .ready: EmptyView()
            }
        }
        .font(.small).foregroundStyle(.secondary).transition(.opacity)
    }
}

/// The main thing to do on this page.
private struct BigRecordButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        HStack(spacing: 0) {
            Button {
                model.record()
            } label: {
                Label("Record", systemImage: "record.circle").padding(.leading, 14).padding(.trailing, 10).frame(height: 30)
                    .contentShape(Rectangle())
            }
            .buttonStyle(Pressed()).help("Record (\(Shortcut.show(model.settings.shortcut)))")
            Rectangle().fill(Color.page.opacity(0.3)).frame(width: 1, height: 16)
            Menu {
                Button("Record in Person") { model.record(inPerson: true) }
                Button("Add a Sound File…") { model.chooseSound() }
            } label: {
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold)).frame(width: 30, height: 30)
                    .contentShape(Rectangle())
            }
            .menuStyle(.button).buttonStyle(Pressed()).menuIndicator(.hidden).fixedSize().accessibilityLabel("More ways to record")
        }
        .font(.strong).foregroundStyle(Color.page).background(Color.kural, in: Capsule())
        .opacity(model.busy ? 0.5 : 1).disabled(model.busy).fixedSize().transition(.opacity)
    }
}
