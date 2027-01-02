import CryptoKit
import Foundation
import Security

/// Hardware-backed iOS / iPadOS / tvOS Keychain + AES-GCM 256 implementation of `FfiSecretVault`.
/// A single 256-bit symmetric master key is generated via `SymmetricKey(size: .bits256)` and stored
/// inside the Apple Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`), sealing all
/// Emby/Jellyfin tokens, WebDAV credentials, and E2E Cloud Sync passphrases persisted by `lumina-core`.
final class KeychainSecretVault: FfiSecretVault, @unchecked Sendable {
    private let serviceName = "com.lumina.player.vault.v1"
    private let accountName = "master-aes-gcm-256-key"
    private let fallbackKeyFileURL: URL?
    private let lock = NSLock()
    private var cachedKey: SymmetricKey?

    init(fallbackKeyFileURL: URL? = nil) {
        self.fallbackKeyFileURL = fallbackKeyFileURL
    }

    private func vaultError(_ msg: String) -> NSError {
        NSError(domain: "com.lumina.player.vault", code: -1, userInfo: [NSLocalizedDescriptionKey: msg])
    }

    func sealSecret(plaintext: String) throws -> String {
        let key = try loadOrCreateMasterKey()
        let plainData = Data(plaintext.utf8)
        let sealedBox = try AES.GCM.seal(plainData, using: key)
        guard let combined = sealedBox.combined else {
            throw vaultError("AES-GCM combined payload unavailable")
        }
        return "apple_gcm_v1:" + combined.base64EncodedString()
    }

    func openSecret(ciphertext: String) throws -> String {
        let trimmed = ciphertext.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("apple_gcm_v1:") else {
            throw vaultError("Unsupported Apple Keychain token prefix")
        }
        let b64 = String(trimmed.dropFirst("apple_gcm_v1:".count))
        guard let combined = Data(base64Encoded: b64) else {
            throw vaultError("Invalid base64 ciphertext")
        }
        let key = try loadOrCreateMasterKey()
        let box = try AES.GCM.SealedBox(combined: combined)
        let opened = try AES.GCM.open(box, using: key)
        guard let str = String(data: opened, encoding: .utf8) else {
            throw vaultError("Decrypted secret is not valid UTF-8")
        }
        return str
    }

    private func loadOrCreateMasterKey() throws -> SymmetricKey {
        lock.lock()
        defer { lock.unlock() }

        if let existing = cachedKey {
            return existing
        }

        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: accountName,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]

        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecSuccess, let keyData = item as? Data, keyData.count == 32 {
            let key = SymmetricKey(data: keyData)
            cachedKey = key
            return key
        }
        if status == errSecInteractionNotAllowed {
            throw vaultError("设备钥匙串尚未解锁 (errSecInteractionNotAllowed)，已拒绝生成临时密钥以保护既有凭证")
        }
        if status != errSecItemNotFound {
            #if targetEnvironment(simulator)
            if status == -34018 {
                let simKey = try loadOrPersistSimulatorFallbackKey()
                cachedKey = simKey
                return simKey
            }
            #endif
            throw vaultError("读取 Apple Keychain 主密钥失败 (OSStatus \(status))")
        }

        let freshKey = SymmetricKey(size: .bits256)
        let rawBytes = freshKey.withUnsafeBytes { Data($0) }

        let addAttrs: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: serviceName,
            kSecAttrAccount as String: accountName,
            kSecValueData as String: rawBytes,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        let addStatus = SecItemAdd(addAttrs as CFDictionary, nil)
        if addStatus == errSecSuccess {
            cachedKey = freshKey
            return freshKey
        }
        if addStatus == errSecDuplicateItem {
            var retryItem: CFTypeRef?
            let retryStatus = SecItemCopyMatching(query as CFDictionary, &retryItem)
            guard retryStatus == errSecSuccess,
                  let retryData = retryItem as? Data,
                  retryData.count == 32
            else {
                throw vaultError("并发读取已存在的 Apple Keychain 主密钥失败 (OSStatus \(retryStatus))")
            }
            let existingKey = SymmetricKey(data: retryData)
            cachedKey = existingKey
            return existingKey
        }

        #if targetEnvironment(simulator)
        if addStatus == -34018 {
            let simKey = try loadOrPersistSimulatorFallbackKey()
            cachedKey = simKey
            return simKey
        }
        #endif

        throw vaultError("写入 Apple Keychain 主密钥失败 (OSStatus \(addStatus))")
    }

    #if targetEnvironment(simulator)
    private func loadOrPersistSimulatorFallbackKey() throws -> SymmetricKey {
        if let fileURL = fallbackKeyFileURL {
            if let existing = try? Data(contentsOf: fileURL), existing.count == 32 {
                return SymmetricKey(data: existing)
            }
            let fresh = SymmetricKey(size: .bits256)
            let raw = fresh.withUnsafeBytes { Data($0) }
            try? raw.write(to: fileURL, options: .atomic)
            return fresh
        }
        return SymmetricKey(size: .bits256)
    }
    #endif
}

final class CoreEventBridge: FfiEventListener, @unchecked Sendable {
    var onDownloadsUpdated: (@Sendable () -> Void)?

    func onEvent(eventName: String, payloadJson: String) {
        if eventName == "downloads-updated" {
            onDownloadsUpdated?()
        }
    }
}
