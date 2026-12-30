# Kural

Local meeting transcriber for macOS and Windows. The spec is docs/PRD.md.

## Rules
- Work from the current file in docs/phases/. Use docs/PRD.md for details.
- Work on one phase at a time. Don't build anything from a later phase.
- Section 4 of the PRD lists non-goals. Don't add them, even as stubs.
- Everything is local. No network calls except model downloads and the optional update check.
- Never log or commit audio, transcripts, names, tokens or voice prints. The GitHub repo is public.
- Models run only in kural-worker, never in the main process. On the Mac it may be a Swift program.
- The audio writer must never wait on processing.
- original_text is never changed after processing.
- If a name is uncertain, show "Speaker N".
- The Mac app is Swift and SwiftUI. The Windows app is Tauri, and starts in Phase 6.
- Shared logic goes in engine/kural-engine, which has no UI or platform app code.
- Never call the engine from the real-time audio thread. Only kural-ring may run there.
- Test every [VERIFY] item with a small experiment before relying on it,
  and record the result in docs/decisions/.

## Before saying a phase is done
- Run formatting, linting, type checks and tests for every language touched.
- Go through that phase's "Done when" list and show evidence for each item.
- List anything only the owner can check on a real call.
