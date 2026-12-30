import AVFoundation
import CoreAudio
import Testing

@testable import Capture
@testable import Kural
@testable import KuralEngine

private let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1)!

@Test(arguments: [16_000.0, 24_000, 44_100, 48_000])
func resamplingKeepsTimeAndPitch(rate: Double) throws {
    let resampler = try #require(Resampler(rate: rate))
    let samples = (0..<Int(rate * 2)).map { Float(sin(2 * .pi * 440 * Double($0) / rate) * 0.5) }
    var out: [Int16] = []
    var last = 0.0
    for start in stride(from: 0, to: samples.count, by: 512) {
        let part = Array(samples[start..<min(start + 512, samples.count)])
        let end = 5000 + Double(start + part.count) / rate * 1000
        if let done = part.withUnsafeBufferPointer({ resampler.convert($0, endMs: end) }) {
            out += done.audio
            last = done.endMs
            #expect(abs(last - 5000 - Double(out.count) / 16) < 0.01)
        }
    }
    #expect(last > 6950 && last <= 7000.01)
    #expect(SystemSoundCheck.contains(out, 440, level: 0.5))
    #expect(!SystemSoundCheck.contains(out, 660, level: 0.5))
}

@Test func aBreakInTheSoundStartsAgain() throws {
    let resampler = try #require(Resampler(rate: 48_000))
    let block = [Float](repeating: 0.1, count: 4800)
    _ = block.withUnsafeBufferPointer { resampler.convert($0, endMs: 100) }
    let done = try #require(block.withUnsafeBufferPointer { resampler.convert($0, endMs: 9000) })
    #expect(done.endMs > 8950 && done.endMs <= 9000)
}

@Test func theQuietToneIsHeardAndSilenceIsNot() throws {
    let tone = SystemSoundCheck.tone(80, 0.0003, format)
    let resampler = try #require(Resampler(rate: 48_000))
    let heard = try #require(
        resampler.convert(UnsafeBufferPointer(start: tone.floatChannelData![0], count: Int(tone.frameLength)), endMs: 200))
    #expect(SystemSoundCheck.contains(heard.audio, 80, level: 0.0003))
    #expect(!SystemSoundCheck.contains([Int16](repeating: 0, count: 8000), 80, level: 0.0003))
}

private func process(_ path: String, bundle: String = "", mic: Bool = false, plays: Bool = true) -> SoundProcess {
    SoundProcess(object: 1, pid: 1, bundle: bundle, path: path, usesMic: mic, playsSound: plays)
}

private let zoom = CallApp(id: "us.zoom.xos", name: "zoom.us", folder: "/Applications/zoom.us.app")
private let chrome = CallApp(id: "com.google.Chrome", name: "Google Chrome", folder: "/Applications/Google Chrome.app")
private let music = CallApp(id: "com.spotify.client", name: "Spotify", folder: "/Applications/Spotify.app")

@Test func helpersBelongToTheirApp() {
    #expect(zoom.owns(process("/Applications/zoom.us.app/Contents/Frameworks/CptHost.app/Contents/MacOS/CptHost")))
    #expect(!zoom.owns(process("/Applications/zoom.us.application/x")))
    #expect(chrome.owns(process("/elsewhere", bundle: "com.google.Chrome.helper")))
    let safari = CallApp(id: "com.apple.Safari", name: "Safari", folder: "/Applications/Safari.app")
    #expect(safari.owns(process("/System/x", bundle: "com.apple.WebKit.GPU")))
    let teams = CallApp(id: "com.microsoft.teams2", name: "Microsoft Teams", folder: "/Applications/Microsoft Teams.app")
    #expect(teams.owns(process("/elsewhere", bundle: "com.microsoft.teams2.modulehost")))
    #expect(CallApp(id: "com.cisco.webexmeetingsapp", name: "Webex", folder: "/Applications/Webex.app").isKnown)
    #expect(CallApp(id: "company.thebrowser.dia", name: "Dia", folder: "/Applications/Dia.app").isBrowser)
}

@Test func classifiesOutputDevices() {
    #expect(
        OutputDevices.classify(
            transport: kAudioDeviceTransportTypeBuiltIn, dataSource: OutputDevices.internalSpeaker, name: "MacBook Pro Speakers")
            == .speakers)
    #expect(
        OutputDevices.classify(
            transport: kAudioDeviceTransportTypeBuiltIn, dataSource: OutputDevices.wiredHeadphones, name: "External Headphones")
            == .headphones)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeBuiltIn, dataSource: nil, name: "Speakers") == .speakers)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeBluetooth, dataSource: nil, name: "AirPods Pro") == .headphones)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeBluetooth, dataSource: nil, name: "JBL Speaker") == .speakers)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeBluetooth, dataSource: nil, name: "JBL Flip 6") == .speakers)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeBluetooth, dataSource: nil, name: "Jabra Speak 510") == .unknown)
    #expect(
        OutputDevices.classify(transport: kAudioDeviceTransportTypeBluetooth, dataSource: nil, name: "Poly Sync 20 Headset") == .speakers)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeBluetooth, dataSource: nil, name: "WH-1000XM4") == .headphones)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeBluetooth, dataSource: nil, name: "Kitchen") == .unknown)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeUSB, dataSource: nil, name: "USB Headset") == .headphones)
    #expect(OutputDevices.classify(transport: kAudioDeviceTransportTypeUSB, dataSource: nil, name: "Audio Interface") == .unknown)
}

@Test func picksTheAppThatIsInACall() {
    let playing = process("/Applications/Google Chrome.app/x")
    let calling = process("/Applications/zoom.us.app/x", mic: true)
    let song = process("/Applications/Spotify.app/x")
    #expect(CallApps.pick([chrome, music, zoom], [playing, calling, song]) == zoom)
    #expect(CallApps.pick([chrome, music], [playing, song]) == nil)
    #expect(CallApps.pick([chrome], [process("/Applications/Google Chrome.app/x", mic: true)]) == chrome)
}

@MainActor @Test func shortcutsAreReadAndShown() {
    #expect(Shortcut.parse("Alt+M")?.0 == 46)
    #expect(Shortcut.parse("M") == nil)
    #expect(Shortcut.parse("Hyper+M") == nil)
    #expect(Shortcut.show("Ctrl+Alt+M") == "⌃⌥M")
}

private func line(_ id: String, _ speaker: String, _ start: Int64) -> Line {
    Line(
        id: id, speaker: speaker, speakerId: speaker, startMs: start, endMs: start + 900, text: "x", failed: false, overlap: false,
        changed: false, unclear: [])
}

@Test func groupsLinesBySpeakerAroundGaps() {
    let gap = Gap(track: .mic, reason: "device", startMs: 2500, endMs: 3000)
    let rows = TranscriptRow.rows(
        [line("a", "You", 0), line("b", "You", 1000), line("c", "You", 3000), line("d", "Speaker 1", 4000)], [gap])
    #expect(rows.map(\.id) == ["a", "gap-mic-2500", "c", "d"])
}
