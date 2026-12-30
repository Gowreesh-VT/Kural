import KuralEngine
import SwiftUI

/// The user's own notes for a meeting, saved while they type (ORG-4).
struct NotesView: View {
    @Environment(AppModel.self) private var model
    let meeting: String
    var least: CGFloat = 40
    @State private var text = ""
    @State private var saved: String?
    @FocusState private var typing: Bool

    var body: some View {
        // The hidden text gives the editor its height.
        Text(text + " ").padding(.horizontal, 5).frame(maxWidth: .infinity, minHeight: least, alignment: .topLeading).hidden()
            .overlay {
                TextEditor(text: $text).scrollContentBackground(.hidden).scrollDisabled(true).focused($typing).accessibilityLabel(
                    "My notes")
            }
            .overlay(alignment: .topLeading) {
                if text.isEmpty {
                    Text("My notes").foregroundStyle(.secondary).padding(.leading, 5).allowsHitTesting(false).accessibilityHidden(true)
                }
            }
            .font(.reading(14)).lineSpacing(3)
            .padding(.horizontal, 10).padding(.vertical, 10)
            .background(Color.group, in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(typing ? Color.kural.opacity(0.6) : .clear))
            .contentShape(Rectangle()).onTapGesture { typing = true }
            .task(id: meeting) {
                let old = (try? model.engine?.notes(meetingId: meeting)) ?? ""
                (text, saved) = (old, old)
            }
            .task(id: text) {
                try? await Task.sleep(for: .milliseconds(400))
                if !Task.isCancelled { save() }
            }
            .onDisappear(perform: save)
    }

    private func save() {
        guard let saved, text != saved else { return }
        if model.tryTo({ try $0.saveNotes(meetingId: meeting, text: text) }) { self.saved = text }
    }
}

/// The folder and tags of a meeting, to see and to change.
struct Labels: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting
    @State private var tagging = false

    var body: some View {
        HStack(spacing: 6) {
            Menu {
                FolderItems(meeting: meeting)
            } label: {
                Label(model.folders.first { $0.id == meeting.folderId }?.name ?? "Folder", systemImage: "folder").modifier(ChipBack())
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize().accessibilityLabel("Folder")
            ForEach(meeting.tags, id: \.self) { tag in
                Button("#\(tag)") { tagging = true }.modifier(ChipBack())
            }
            Button("Tag", systemImage: "plus") { tagging = true }.modifier(ChipBack())
                .popover(isPresented: $tagging, arrowEdge: .bottom) { TagsView(meeting: meeting).environment(model) }
        }
        .buttonStyle(.plain).font(.small).foregroundStyle(.secondary).lineLimit(1)
    }
}

struct ChipBack: ViewModifier {
    var on = false
    @State private var over = false

    func body(content: Content) -> some View {
        content.padding(.horizontal, 10).frame(height: 24)
            .background(on ? Color.kural.opacity(0.14) : over ? .hover : .group, in: Capsule()).contentShape(Capsule())
            .onHover { over = $0 }.animation(Motion.quick, value: over)
    }
}

/// Folders to move a meeting to, as menu items.
struct FolderItems: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting

    var body: some View {
        ForEach(model.folders, id: \.id) { folder in
            Toggle(
                folder.name,
                isOn: Binding {
                    meeting.folderId == folder.id
                } set: { on in
                    model.put(meeting, in: on ? folder : nil)
                })
        }
        if !model.folders.isEmpty { Divider() }
        Button("New Folder…") { model.folderDraft = FolderDraft(meeting: meeting.id) }
    }
}

/// Adds and removes tags.
private struct TagsView: View {
    @Environment(AppModel.self) private var model
    let meeting: Meeting
    @State private var typed = ""
    @FocusState private var typing: Bool

    private var now: Meeting { model.meetings.first { $0.id == meeting.id } ?? meeting }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("New tag", text: $typed).textFieldStyle(.roundedBorder).focused($typing).onSubmit(add)
            let all = Array(Set(model.tags).union(now.tags)).sorted()
            if !all.isEmpty {
                ScrollView {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(all, id: \.self) { tag in
                            Toggle(
                                "#\(tag)",
                                isOn: Binding {
                                    now.tags.contains(tag)
                                } set: { on in
                                    model.set(on ? now.tags + [tag] : now.tags.filter { $0 != tag }, on: now)
                                })
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 180).fixedSize(horizontal: false, vertical: true)
            }
        }
        .font(.plain).tint(.kural).padding(14).frame(width: 220).onAppear { typing = true }
    }

    private func add() {
        let new = typed.trimmingCharacters(in: .whitespaces)
        guard !new.isEmpty else { return }
        model.set(now.tags + [new], on: now)
        typed = ""
    }
}
