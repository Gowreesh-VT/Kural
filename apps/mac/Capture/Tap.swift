import CoreAudio
import Foundation

/// A tap on the sound of some apps, readable like a microphone. macOS gives zeros, not an error,
/// when the user hasn't allowed it. See SystemSoundCheck.
final class Tap {
    enum Target: Equatable {
        case only([AudioObjectID])
        /// Everything but these.
        case allExcept([AudioObjectID])
    }

    let device: AudioObjectID
    let rate: Double
    private let tap: AudioObjectID

    init(_ target: Target) throws {
        let description: CATapDescription
        switch target {
        case .only(let processes): description = CATapDescription(monoMixdownOfProcesses: processes)
        case .allExcept(let processes): description = CATapDescription(monoGlobalTapButExcludeProcesses: processes)
        }
        description.name = "Kural"
        description.isPrivate = true
        description.muteBehavior = .unmuted
        var tap = AudioObjectID(kAudioObjectUnknown)
        try check(AudioHardwareCreateProcessTap(description, &tap), "tap")
        // Only the tap, with no real device in it, so changing headphones doesn't disturb it.
        let settings: [String: Any] = [
            kAudioAggregateDeviceNameKey: "Kural",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceTapAutoStartKey: false,
            kAudioAggregateDeviceTapListKey: [
                [kAudioSubTapUIDKey: description.uuid.uuidString, kAudioSubTapDriftCompensationKey: false]
            ],
        ]
        var device = AudioObjectID(kAudioObjectUnknown)
        let status = AudioHardwareCreateAggregateDevice(settings as CFDictionary, &device)
        let format = tap.read(kAudioTapPropertyFormat, as: AudioStreamBasicDescription())
        guard status == noErr, let format, format.mSampleRate > 0 else {
            if status == noErr { AudioHardwareDestroyAggregateDevice(device) }
            AudioHardwareDestroyProcessTap(tap)
            throw AudioError(step: "tap device", status: status)
        }
        (self.tap, self.device, rate) = (tap, device, format.mSampleRate)
    }

    deinit {
        AudioHardwareDestroyAggregateDevice(device)
        AudioHardwareDestroyProcessTap(tap)
    }

    /// Kural's own process, once it has used sound.
    static func own() -> AudioObjectID? {
        var where_ = address(kAudioHardwarePropertyTranslatePIDToProcessObject)
        var pid = getpid()
        var object = AudioObjectID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioObjectID>.size)
        let status = AudioObjectGetPropertyData(systemObject, &where_, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &object)
        return status == noErr && object != kAudioObjectUnknown ? object : nil
    }
}
