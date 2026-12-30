import CoreAudio
import Foundation
import KuralEngine

/// What to record besides the microphone.
public enum Source: Equatable, Sendable {
    case app(CallApp)
    case everything
    /// Talking in person (REC-13).
    case nothing
}

/// Gives the engine two tracks. The app uses `Recorder`; tests can play files instead.
public protocol SoundInput: AnyObject {
    func start(_ source: Source, microphone: String?)
    func change(_ source: Source)
    func change(microphone: String?)
    func restart(_ track: Track, reason: String)
    func stop()
}

/// Where the sound goes. Called from a background queue, never from the audio thread.
public struct Outlet: Sendable {
    let sound: @Sendable (Track, Double, [Int16]) -> Void
    let interrupted: @Sendable (Track, String) -> Void
    /// What is really being recorded, which may be more than was asked for.
    let using: @Sendable (Source) -> Void
    /// A fixed code, or nil when it works again.
    let broken: @Sendable (Track, String?) -> Void
    /// How the call's sound is played out (speakers vs. headphones).
    let output: @Sendable (OutputKind) -> Void

    public init(
        sound: @escaping @Sendable (Track, Double, [Int16]) -> Void,
        interrupted: @escaping @Sendable (Track, String) -> Void,
        using: @escaping @Sendable (Source) -> Void,
        broken: @escaping @Sendable (Track, String?) -> Void,
        output: @escaping @Sendable (OutputKind) -> Void = { _ in }
    ) {
        (self.sound, self.interrupted, self.using, self.broken, self.output) = (sound, interrupted, using, broken, output)
    }

    public func give(_ track: Track, _ endMs: Double, _ audio: [Int16]) { sound(track, endMs, audio) }
    public func report(using source: Source) { using(source) }
}

/// Records the microphone and the call, and starts either again when devices or apps change.
public final class Recorder: SoundInput, @unchecked Sendable {
    /// Everything below is used only on this queue.
    private let queue = DispatchQueue(label: "kural.capture", qos: .userInitiated)
    private let outlet: Outlet
    private var source = Source.nothing
    private var microphone: String?
    private var running = false

    private var mic: DeviceReader?
    private var micDevice: AudioObjectID?
    private var micWatch: [Watch] = []
    private var call: DeviceReader?
    private var tap: Tap?
    private var target: Tap.Target?
    private var watches: [Watch] = []
    private var outputWatch: [Watch] = []
    private var lastOutput: OutputKind?
    private var waiting: [Track: DispatchWorkItem] = [:]
    private var watchdog: DispatchSourceTimer?
    private var lastTick: (mono: Double, wall: Double)?

    /// Let quick changes settle, such as a Bluetooth headset connecting (REC-22).
    private static let settle = 0.75
    /// A device that gives nothing at all for this long has stopped.
    private static let stuckMs = 3000.0
    /// A watchdog gap this large means the system slept or stalled rather than the mic dying.
    private static let sleepJumpMs = 2500.0

    public init(_ outlet: Outlet) { self.outlet = outlet }

    public func start(_ source: Source, microphone: String?) {
        queue.async { [self] in
            (self.source, self.microphone, running) = (source, microphone, true)
            // The microphone first, so that macOS knows Kural's process and can leave it out.
            openMic()
            openCall()
            watchOutput()
            watches = [
                Watch(systemObject, kAudioHardwarePropertyDefaultInputDevice, on: queue) { [weak self] in self?.micChanged() },
                Watch(systemObject, kAudioHardwarePropertyDefaultOutputDevice, on: queue) { [weak self] in self?.watchOutput() },
                Watch(systemObject, kAudioHardwarePropertyDevices, on: queue) { [weak self] in self?.micChanged() },
                Watch(systemObject, kAudioHardwarePropertyProcessObjectList, on: queue) { [weak self] in self?.appsChanged() },
            ]
            lastTick = (continuousMs(), Date().timeIntervalSince1970 * 1000)
            let timer = DispatchSource.makeTimerSource(queue: queue)
            timer.schedule(deadline: .now() + 1, repeating: 1)
            timer.setEventHandler { [weak self] in self?.lookForStuck() }
            timer.resume()
            watchdog = timer
        }
    }

    /// Returns once the last sound has been handed over.
    public func stop() {
        queue.sync {
            running = false
            watchdog?.cancel()
            watchdog = nil
            lastTick = nil
            waiting.values.forEach { $0.cancel() }
            waiting = [:]
            watches = []
            outputWatch = []
            lastOutput = nil
            micWatch = []
            mic?.drain()
            call?.drain()
            (mic, micDevice, call, tap, target) = (nil, nil, nil, nil, nil)
        }
    }

    public func change(_ source: Source) {
        queue.async { [self] in
            guard running, source != self.source else { return }
            self.source = source
            outlet.interrupted(.system, "source_changed")
            openCall()
        }
    }

    public func change(microphone: String?) {
        queue.async { [self] in
            self.microphone = microphone
            if running { micChanged() }
        }
    }

    public func restart(_ track: Track, reason: String) {
        queue.async { [self] in
            guard running else { return }
            outlet.interrupted(track, reason)
            track == .mic ? openMic() : openCall()
        }
    }

    // MARK: Microphone

    private func openMic() {
        (mic, micDevice, micWatch) = (nil, nil, [])
        guard let device = Microphones.find(microphone) else { return outlet.broken(.mic, "no_microphone") }
        micDevice = device
        let format = device.read(kAudioDevicePropertyStreamFormat, kAudioObjectPropertyScopeInput, as: AudioStreamBasicDescription())
        do {
            mic = try DeviceReader(
                device: device, rate: format?.mSampleRate ?? 0, queue: queue,
                onSound: { [outlet] end, audio in outlet.sound(.mic, end, audio) },
                onDropped: { [outlet] in outlet.interrupted(.mic, "dropped") })
            outlet.broken(.mic, nil)
        } catch {
            outlet.broken(.mic, "microphone_failed")
        }
        micWatch = [
            Watch(device, kAudioDevicePropertyNominalSampleRate, on: queue) { [weak self] in self?.settle(.mic, "device") },
            Watch(device, kAudioDevicePropertyDeviceIsAlive, on: queue) { [weak self] in self?.settle(.mic, "device") },
        ]
    }

    private func micChanged() {
        if Microphones.find(microphone) != micDevice { settle(.mic, "device") }
    }

    // MARK: Output

    private func watchOutput() {
        outputWatch = []
        if let device = OutputDevices.defaultDevice() {
            outputWatch = [
                Watch(device, kAudioDevicePropertyDataSource, kAudioObjectPropertyScopeOutput, on: queue) { [weak self] in
                    self?.reportOutput()
                }
            ]
        }
        reportOutput()
    }

    private func reportOutput() {
        let kind = OutputDevices.current()
        if kind != lastOutput {
            lastOutput = kind
            outlet.output(kind)
        }
    }

    // MARK: Call

    /// The processes to record now. Everything if the app has no sound yet.
    private func wanted() -> (Tap.Target, Source)? {
        let own = [Tap.own()].compactMap { $0 }
        switch source {
        case .nothing: return nil
        case .everything: return (.allExcept(own), .everything)
        case .app(let app):
            let processes = CallApps.processes().filter(app.owns).map(\.object).sorted()
            return processes.isEmpty ? (.allExcept(own), .everything) : (.only(processes), source)
        }
    }

    private func openCall() {
        (call, tap, target) = (nil, nil, nil)
        guard let (target, using) = wanted() else {
            outlet.using(.nothing)
            return
        }
        self.target = target
        do {
            let tap = try Tap(target)
            call = try DeviceReader(
                device: tap.device, rate: tap.rate, queue: queue,
                onSound: { [outlet] end, audio in outlet.sound(.system, end, audio) },
                onDropped: { [outlet] in outlet.interrupted(.system, "dropped") })
            self.tap = tap
            outlet.using(using)
            outlet.broken(.system, nil)
        } catch {
            outlet.broken(.system, "system_sound_failed")
        }
    }

    /// Call apps replace their helper processes, sometimes during a call.
    private func appsChanged() {
        if wanted()?.0 != target { settle(.system, "app_restarted") }
    }

    // MARK: Trouble

    private func settle(_ track: Track, _ reason: String) {
        guard running else { return }
        waiting[track]?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.running else { return }
            self.waiting[track] = nil
            self.outlet.interrupted(track, reason)
            track == .mic ? self.openMic() : self.openCall()
        }
        waiting[track] = work
        queue.asyncAfter(deadline: .now() + Self.settle, execute: work)
    }

    private func lookForStuck() {
        let mono = continuousMs()
        let wall = Date().timeIntervalSince1970 * 1000
        if let last = lastTick {
            let monoDelta = mono - last.mono
            let wallDelta = wall - last.wall
            if monoDelta > Self.sleepJumpMs || wallDelta - monoDelta > Self.sleepJumpMs {
                lastTick = (mono, wall)
                mic?.noteHeard(at: mono)
                return
            }
        }
        lastTick = (mono, wall)
        if waiting[.mic] == nil, mic.map({ mono - $0.heardAt > Self.stuckMs }) ?? true { settle(.mic, "device") }
        // A tap may give nothing while its app is silent, so only one that failed to open is stuck.
        if waiting[.system] == nil, call == nil, source != .nothing { settle(.system, "device") }
    }
}
