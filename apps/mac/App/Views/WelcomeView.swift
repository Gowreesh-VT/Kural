import AVFoundation
import Capture
import SwiftUI

/// The first launch, up to the point where a recording can be made (PRD 7.1, steps 1 to 4 and 7).
struct WelcomeView: View {
    private enum Step: Int, CaseIterable { case hello, microphone, system, voice }
    @Environment(AppModel.self) private var model
    @State private var step = Step.hello
    @State private var works: Bool?
    @State private var checking = false
    @AppStorage("name") private var name = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 32) {
            Logo().fill(Color.kural).frame(width: 72, height: 62).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 16) { page }.id(step).transition(Motion.enter(x: 32))
                .frame(minHeight: 190, alignment: .top)
            HStack(spacing: 6) {
                ForEach(steps, id: \.self) { one in
                    Capsule().fill(one == step ? Color.kural : Color.primary.opacity(0.15)).frame(width: one == step ? 18 : 6, height: 6)
                }
            }
            .accessibilityElement().accessibilityLabel("Step \((steps.firstIndex(of: step) ?? 0) + 1) of \(steps.count)")
        }
        .animation(Motion.smooth, value: step).animation(Motion.smooth, value: works)
        .frame(width: 420, alignment: .leading).frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.page)
    }

    private var steps: [Step] { Step.allCases.filter { $0 != .voice || model.canTranscribe } }

    @ViewBuilder private var page: some View {
        switch step {
        case .hello:
            title(
                "Welcome to Kural",
                "Kural records your meetings and writes them down. Everything stays on this Mac. Nothing is uploaded.")
            TextField("Your name", text: $name).textFieldStyle(.roundedBorder).frame(width: 260)
            next("Continue") { step = .microphone }
        case .microphone:
            title("Your side of the call", "Kural needs your microphone. macOS will ask you to allow it.")
            if works == false {
                problem("The microphone is turned off for Kural.", .microphone)
            }
            next("Allow Microphone") {
                Task {
                    works = await AVCaptureDevice.requestAccess(for: .audio)
                    if works == true { (step, works) = (.system, nil) }
                }
            }
            skip { (step, works) = (.system, nil) }
        case .system:
            title(
                "The other people",
                "Kural also needs to record sound from your call apps. macOS will ask you to allow it. Then you'll hear a short chime, which tests that it works."
            )
            if works == false {
                problem("Kural couldn't hear its own chime. Allow it to record system audio, then test again.", .systemSound)
            }
            next(checking ? "Testing…" : works == false ? "Test Again" : "Allow and Test") {
                checking = true
                Task {
                    works = await SystemSoundCheck.run(audible: true)
                    checking = false
                    if works == true { afterSystem() }
                }
            }
            .disabled(checking)
            skip { afterSystem() }
        case .voice:
            title(
                "Your voice",
                "When people share this Mac's microphone, Kural can tell which lines are yours. Press Record and talk for 10 seconds about anything. Kural keeps a set of numbers that describes your voice, not the recording."
            )
            VoiceSample()
            next("Continue") { finish() }.disabled(model.sampling)
        }
    }

    private func afterSystem() { if model.canTranscribe { step = .voice } else { finish() } }

    /// The engine only records once the welcome screens are done.
    private func finish() { model.set(\.consentGiven, true) }

    private func title(_ title: String, _ text: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(.pageTitle).accessibilityAddTraits(.isHeader)
            Text(text).font(.reading(14)).lineSpacing(3).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        }
    }

    private func next(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(title, action: action).buttonStyle(.borderedProminent).tint(.kuralFill).controlSize(.large).keyboardShortcut(.defaultAction)
    }

    @ViewBuilder private func skip(_ action: @escaping () -> Void) -> some View {
        if works == false { Button("Continue Without It", action: action).buttonStyle(.link) }
    }

    private func problem(_ text: String, _ page: SettingsPage) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(text, systemImage: "exclamationmark.triangle").foregroundStyle(Color.warning)
            Button("Open System Settings") { page.open() }.buttonStyle(.link)
        }
    }
}
