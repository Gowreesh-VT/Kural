import CoreAudio
import Foundation

/// How the call's sound is played out. Only `.headphones` is treated as echo-free, so anything unsure is `.unknown`.
public enum OutputKind: Equatable, Sendable {
    case speakers
    case headphones
    case unknown
}

public enum OutputDevices {
    /// FourCC `'ispk'` (built-in speaker) and `'hdpn'` (wired headphones).
    static let internalSpeaker: UInt32 = 0x6973_706B
    static let wiredHeadphones: UInt32 = 0x6864_706E

    static let speakerphones = [
        "speaker", "poly sync", "powerconf", "jbl charge", "jbl flip", "jbl clip", "jbl go", "soundlink", "officecore",
    ]
    /// Bluetooth headphones whose names don't say so.
    static let headphones = ["beats", "wh-1000", "wf-1000", "wh-ch", "quietcomfort", "bose qc", "momentum", "rockerz", "airdopes"]

    static func defaultDevice() -> AudioObjectID? {
        let device = systemObject.read(kAudioHardwarePropertyDefaultOutputDevice, as: AudioObjectID(0))
        return (device == nil || device == kAudioObjectUnknown) ? nil : device
    }

    /// Reads the current default output route from Core Audio.
    public static func current() -> OutputKind {
        guard let device = defaultDevice() else { return .unknown }
        let transport = device.read(kAudioDevicePropertyTransportType, as: UInt32(0)) ?? 0
        let source = device.read(kAudioDevicePropertyDataSource, kAudioObjectPropertyScopeOutput, as: UInt32(0))
        let name = device.readString(kAudioObjectPropertyName)
        return classify(transport: transport, dataSource: source, name: name)
    }

    static func classify(transport: UInt32, dataSource: UInt32?, name: String?) -> OutputKind {
        if dataSource == wiredHeadphones { return .headphones }
        if dataSource == internalSpeaker { return .speakers }

        let lowered = name?.lowercased() ?? ""
        // Some of these are sold as headsets, or call themselves one to the Mac (REC-20).
        if speakerphones.contains(where: lowered.contains) { return .speakers }
        let soundsLikeHeadset =
            lowered.contains("headphone") || lowered.contains("headset")
            || lowered.contains("airpods") || lowered.contains("earbuds")
            || lowered.contains("earphone") || lowered.contains("buds")

        switch transport {
        case kAudioDeviceTransportTypeBuiltIn:
            return .speakers
        case kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE:
            return soundsLikeHeadset || headphones.contains(where: lowered.contains) ? .headphones : .unknown
        default:
            return soundsLikeHeadset ? .headphones : .unknown
        }
    }
}
