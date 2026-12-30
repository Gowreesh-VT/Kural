import CryptoKit
import Foundation
import KuralEngine
import Security

/// Encrypts saved voices with a key that stays in this Mac's Keychain.
final class VoiceKey: VoiceLock, @unchecked Sendable {
    private let lock = NSLock()
    private var known: SymmetricKey?
    private let service: String

    init(service: String = "Kural saved voices") { self.service = service }

    func seal(plain: Data) -> Data? {
        guard let key = key(create: true) else { return nil }
        return try? AES.GCM.seal(plain, using: key).combined
    }

    func unseal(sealed: Data) -> Data? {
        guard let key = key(create: false), let box = try? AES.GCM.SealedBox(combined: sealed) else { return nil }
        return try? AES.GCM.open(box, using: key)
    }

    private func key(create: Bool) -> SymmetricKey? {
        #if DEBUG
            // Throwaway data never touches the real key.
            if ProcessInfo.processInfo.environment["KURAL_DATA"] != nil { return SymmetricKey(data: Data(repeating: 7, count: 32)) }
        #endif
        lock.lock()
        defer { lock.unlock() }
        if let known { return known }
        let item: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: "key"]
        var found: CFTypeRef?
        switch SecItemCopyMatching(item.merging([kSecReturnData: true]) { $1 } as CFDictionary, &found) {
        case errSecSuccess:
            guard let data = found as? Data, data.count == 32 else { return nil }
            known = SymmetricKey(data: data)
        case errSecItemNotFound where create:
            let new = SymmetricKey(size: .bits256)
            let data = new.withUnsafeBytes { Data($0) }
            let added = SecItemAdd(
                item.merging([kSecValueData: data, kSecAttrLabel: service]) { $1 } as CFDictionary, nil)
            if added == errSecSuccess { known = new }
        default: return nil  // Locked or refused. A new key would make the saved voices unreadable.
        }
        return known
    }
}
