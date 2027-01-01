import Foundation
import KuralEngine

/// Turns dictated text into sentences, lists and paragraphs, in a program of its own that ends
/// afterwards. Kural's engine then checks that the words are still the user's.
enum Tidier {
    /// Longer than this isn't worth waiting for.
    private static let patience = 8.0

    /// Nil if the text should stay as it was said.
    static func tidy(_ said: String) async -> String? {
        let said = takeBack(said: said)
        guard let answer = await run([], said), answer.status == 0 else { return nil }
        return tidied(said: said, byModel: answer.text)
    }

    /// macOS has the model, and the user has turned on Apple Intelligence.
    static func works() async -> Bool { await run(["check"], "")?.status == 0 }

    private static func run(_ arguments: [String], _ text: String) async -> (status: Int32, text: String)? {
        guard let program = Models.tidy else { return nil }
        let process = Process()
        let (input, output) = (Pipe(), Pipe())
        (process.executableURL, process.arguments) = (URL(filePath: program), arguments)
        (process.standardInput, process.standardOutput, process.standardError) = (input, output, FileHandle.nullDevice)
        process.qualityOfService = .userInitiated
        _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        return await withTaskCancellationHandler {
            await withCheckedContinuation { answer in
                DispatchQueue.global(qos: .userInitiated).async {
                    guard !Task.isCancelled, (try? process.run()) != nil else { return answer.resume(returning: nil) }
                    let late = DispatchWorkItem { process.terminate() }
                    DispatchQueue.global().asyncAfter(deadline: .now() + patience, execute: late)
                    try? input.fileHandleForWriting.write(contentsOf: Data(text.utf8))
                    try? input.fileHandleForWriting.close()
                    let data = output.fileHandleForReading.readDataToEndOfFile()
                    process.waitUntilExit()
                    late.cancel()
                    answer.resume(returning: (process.terminationStatus, String(decoding: data, as: UTF8.self)))
                }
            }
        } onCancel: {
            if process.isRunning { process.terminate() }
        }
    }
}
