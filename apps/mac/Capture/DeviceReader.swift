import CoreAudio
import Foundation
import Realtime

/// Milliseconds on the clock that keeps counting during sleep.
func continuousMs(_ ticks: UInt64 = mach_continuous_time()) -> Double {
    Double(ticks) * msPerTick
}

private let msPerTick: Double = {
    var base = mach_timebase_info_data_t()
    mach_timebase_info(&base)
    return Double(base.numer) / Double(base.denom) / 1e6
}()

/// Reads one input device: the real-time callback fills a ring, and `queue` empties it.
final class DeviceReader {
    /// 16 kHz sound, and when its last sample was captured.
    typealias OnSound = (Double, [Int16]) -> Void

    private let device: AudioObjectID
    private let reader: OpaquePointer
    private let resampler: Resampler
    private let onSound: OnSound
    private let onDropped: (() -> Void)?
    private let timer: DispatchSourceTimer
    private var proc: AudioDeviceIOProcID?
    private var block = [Float](repeating: 0, count: Int(KURAL_READER_BLOCK))
    private var lastDropped: UInt64 = 0
    /// When sound last came, or when reading started.
    private(set) var heardAt = continuousMs()

    init(
        device: AudioObjectID, rate: Double, queue: DispatchQueue,
        onSound: @escaping OnSound, onDropped: (() -> Void)? = nil
    ) throws {
        guard rate > 0, let resampler = Resampler(rate: rate) else { throw AudioError(step: "format", status: 0) }
        self.device = device
        self.resampler = resampler
        self.onSound = onSound
        self.onDropped = onDropped
        reader = kural_reader_new(rate)
        timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(50), leeway: .milliseconds(10))
        timer.setEventHandler { [weak self] in self?.drain() }
        timer.resume()
        try check(AudioDeviceCreateIOProcID(device, kural_reader_io, UnsafeMutableRawPointer(reader), &proc), "callback")
        try check(AudioDeviceStart(device, proc), "start")
    }

    deinit {
        timer.cancel()
        if let proc {
            // After Stop returns, the callback isn't running and won't run again.
            AudioDeviceStop(device, proc)
            AudioDeviceDestroyIOProcID(device, proc)
        }
        kural_reader_free(reader)
    }

    /// Resets the silence clock, e.g. right after waking from sleep.
    func noteHeard(at ms: Double) { heardAt = ms }

    /// On `queue`.
    func drain() {
        // Before reading on, so that the gap which comes next gets the right reason.
        let dropped = kural_reader_dropped(reader)
        if dropped > lastDropped {
            lastDropped = dropped
            onDropped?()
        }
        var info = KuralBlock()
        while kural_reader_pop(reader, &block, UInt(block.count), &info) {
            heardAt = continuousMs()
            let done = block.withUnsafeBufferPointer {
                resampler.convert(UnsafeBufferPointer(rebasing: $0[..<Int(info.samples)]), endMs: continuousMs(info.time))
            }
            if let done { onSound(done.endMs, done.audio) }
        }
    }
}
