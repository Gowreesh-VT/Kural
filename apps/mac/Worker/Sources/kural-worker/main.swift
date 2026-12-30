// Runs the speech model outside the main app. It opens no network connection and no database.
// usage: kural-worker <Indic-Transcribe Flex folder>
import Bodhan
import Foundation
import WorkerCore

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("usage: kural-worker <model folder>\n".utf8))
    exit(2)
}

func say(_ line: String) { FileHandle.standardOutput.write(Data((line + "\n").utf8)) }

let flex: Flex
do {
    flex = try Flex(folder: URL(fileURLWithPath: CommandLine.arguments[1]), model: .flex)
} catch {
    say(#"{"ready":false,"error":"model_failed"}"#)
    exit(1)
}
say(#"{"ready":true,"protocol":1,"engine":"indic-transcribe-flex-coreml-int8","words":false}"#)

while let line = readLine() {
    autoreleasepool {
        let reply = answer(line: Data(line.utf8)) { samples in
            do {
                return try flex.transcribe(samples, letters: .mixed)
            } catch Flex.Failure.tokenLimit {
                throw Problem.tokenLimit
            }
        }
        FileHandle.standardOutput.write(reply)
    }
}
