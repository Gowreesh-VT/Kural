import CoreAudio
import Foundation

/// A Core Audio call that failed. `step` is a fixed word, safe to log.
public struct AudioError: Error, CustomStringConvertible {
    public let step: String
    public let status: OSStatus
    public var description: String { "\(step) failed (\(status))" }
}

func check(_ status: OSStatus, _ step: String) throws {
    guard status == noErr else { throw AudioError(step: step, status: status) }
}

func address(_ selector: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal)
    -> AudioObjectPropertyAddress
{
    AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
}

let systemObject = AudioObjectID(kAudioObjectSystemObject)

extension AudioObjectID {
    /// Reads a plain value, such as a number or a struct of numbers.
    func read<T>(
        _ selector: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal, as empty: T
    ) -> T? {
        var where_ = address(selector, scope)
        var size = UInt32(MemoryLayout<T>.size)
        var value = empty
        let status = withUnsafeMutablePointer(to: &value) { AudioObjectGetPropertyData(self, &where_, 0, nil, &size, $0) }
        return status == noErr ? value : nil
    }

    func readString(_ selector: AudioObjectPropertySelector) -> String? {
        var where_ = address(selector)
        var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        var value: Unmanaged<CFString>?
        let status = withUnsafeMutablePointer(to: &value) { AudioObjectGetPropertyData(self, &where_, 0, nil, &size, $0) }
        return status == noErr ? value?.takeRetainedValue() as String? : nil
    }

    func readObjects(_ selector: AudioObjectPropertySelector) -> [AudioObjectID] {
        var where_ = address(selector)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(self, &where_, 0, nil, &size) == noErr, size > 0 else { return [] }
        var ids = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(self, &where_, 0, nil, &size, &ids) == noErr else { return [] }
        return Array(ids.prefix(Int(size) / MemoryLayout<AudioObjectID>.size))
    }

    /// How many channels it can record. 0 for a speaker.
    var inputChannels: Int {
        var where_ = address(kAudioDevicePropertyStreamConfiguration, kAudioObjectPropertyScopeInput)
        var size: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(self, &where_, 0, nil, &size) == noErr, size > 0 else { return 0 }
        let raw = UnsafeMutableRawPointer.allocate(byteCount: Int(size), alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { raw.deallocate() }
        guard AudioObjectGetPropertyData(self, &where_, 0, nil, &size, raw) == noErr else { return 0 }
        let list = UnsafeMutableAudioBufferListPointer(raw.assumingMemoryBound(to: AudioBufferList.self))
        return list.reduce(0) { $0 + Int($1.mNumberChannels) }
    }
}

/// Calls back when a property changes, until it is released.
final class Watch {
    private let object: AudioObjectID
    private var where_: AudioObjectPropertyAddress
    private let queue: DispatchQueue
    private let block: AudioObjectPropertyListenerBlock

    init(
        _ object: AudioObjectID, _ selector: AudioObjectPropertySelector,
        _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal,
        on queue: DispatchQueue, _ changed: @escaping () -> Void
    ) {
        self.object = object
        where_ = address(selector, scope)
        self.queue = queue
        block = { _, _ in changed() }
        AudioObjectAddPropertyListenerBlock(object, &where_, queue, block)
    }

    deinit { AudioObjectRemovePropertyListenerBlock(object, &where_, queue, block) }
}
