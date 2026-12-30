import AVFoundation

/// Reads the sound of an audio or video file (IMP-1).
enum SoundFile {
    struct Unreadable: Swift.Error {}

    /// 16 kHz, one channel, in the pieces the file gives. Not for the main thread.
    static func read(_ url: URL, _ take: ([Int16]) -> Void) async throws {
        let asset = AVURLAsset(url: url)
        let tracks = try await asset.loadTracks(withMediaType: .audio)
        guard !tracks.isEmpty else { throw Unreadable() }
        let output = AVAssetReaderAudioMixOutput(
            audioTracks: tracks,
            audioSettings: [
                AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16_000, AVNumberOfChannelsKey: 1, AVLinearPCMBitDepthKey: 16,
                AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false,
            ])
        let reader = try AVAssetReader(asset: asset)
        guard reader.canAdd(output) else { throw Unreadable() }
        reader.add(output)
        guard reader.startReading() else { throw reader.error ?? Unreadable() }
        while let piece = output.copyNextSampleBuffer() {
            guard let block = CMSampleBufferGetDataBuffer(piece) else { continue }
            var sound = [Int16](repeating: 0, count: CMBlockBufferGetDataLength(block) / 2)
            let status = sound.withUnsafeMutableBytes {
                CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: $0.count, destination: $0.baseAddress!)
            }
            guard status == noErr else { throw Unreadable() }
            take(sound)
        }
        guard reader.status == .completed else { throw reader.error ?? Unreadable() }
    }

    /// When it was recorded, as far as the file knows.
    static func date(_ url: URL) async -> Date {
        let asset = AVURLAsset(url: url)
        let said = try? await asset.load(.creationDate)?.load(.dateValue)
        let file = try? url.resourceValues(forKeys: [.creationDateKey, .contentModificationDateKey])
        let known = [file?.creationDate, file?.contentModificationDate].compactMap { $0 }.min()
        return min(said ?? known ?? Date(), Date())
    }
}
