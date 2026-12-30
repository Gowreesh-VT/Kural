import CoreAudio
import Foundation

public struct Microphone: Identifiable, Hashable, Sendable {
    /// Stays the same after a restart.
    public let id: String
    public let name: String
}

public enum Microphones {
    public static func all() -> [Microphone] {
        systemObject.readObjects(kAudioHardwarePropertyDevices).compactMap { device in
            guard device.inputChannels > 0, let uid = device.readString(kAudioDevicePropertyDeviceUID),
                // Other apps' private devices, and ours.
                device.read(kAudioDevicePropertyTransportType, as: UInt32(0)) != kAudioDeviceTransportTypeAggregate
            else { return nil }
            return Microphone(id: uid, name: device.readString(kAudioObjectPropertyName) ?? uid)
        }
    }

    /// The chosen one if it is connected, or else the one macOS uses.
    static func find(_ uid: String?) -> AudioObjectID? {
        if let uid,
            let device = systemObject.readObjects(kAudioHardwarePropertyDevices)
                .first(where: { $0.inputChannels > 0 && $0.readString(kAudioDevicePropertyDeviceUID) == uid })
        {
            return device
        }
        let device = systemObject.read(kAudioHardwarePropertyDefaultInputDevice, as: AudioObjectID(0))
        return device == kAudioObjectUnknown ? nil : device
    }
}
