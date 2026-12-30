import KuralEngine
import SwiftUI

extension Line: Identifiable {}

/// Edits one line where it stands, always in the letters it is saved in (VIEW-3).
struct EditLineView: View {
    @Environment(AppModel.self) private var model
    let line: Line
    let size: Double
    let done: () -> Void
    @State private var saved = LineText(text: "", original: "")
    @State private var text = ""
    @FocusState private var typing: Bool

    private var canSave: Bool { text != saved.text && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Text", text: $text, axis: .vertical).textFieldStyle(.plain).font(.reading(size)).lineSpacing(size * 0.3)
                .focused($typing).onSubmit(save).onExitCommand(perform: done).accessibilityLabel("Text of this line")
            HStack(spacing: 8) {
                if saved.text != saved.original, !saved.original.isEmpty {
                    Text("Kural first wrote: \(saved.original)").foregroundStyle(.secondary).textSelection(.enabled).lineLimit(3)
                }
                Spacer()
                Button("Cancel", action: done)
                Button("Save", action: save).buttonStyle(.borderedProminent).tint(.kuralFill).disabled(!canSave)
            }
            .font(.small).controlSize(.small)
        }
        .padding(10).background(Color.raised, in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.kural.opacity(0.7), lineWidth: 1.5)).padding(.leading, -10)
        .onAppear {
            saved = (try? model.engine?.lineText(lineId: line.id)) ?? saved
            (text, typing) = (saved.text, true)
        }
    }

    private func save() {
        if !canSave || model.edit(line, from: saved.text, to: text) { done() }
    }
}
