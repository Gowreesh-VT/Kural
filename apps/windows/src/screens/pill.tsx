"use client";

import { Square } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "../api.ts";
import { startPill, useShown } from "../lib/store.ts";
import { useTheme } from "../ui/hooks.ts";
import { Voices } from "../ui/voices.tsx";
import { Clock } from "./meetings.tsx";

const small = "h-7 rounded-full px-3 text-small font-medium hover:bg-hover";

/** A small pill over other programs during a recording. It can be dragged anywhere. */
export function Pill() {
  useEffect(startPill, []);
  useTheme();
  const live = useShown((x) => x.live);
  const wave = useShown((x) => x.wave);
  const doubt = useShown((x) => x.doubt);
  const [stopping, setStopping] = useState(false);
  useEffect(() => setStopping(false), [live]);
  // Keeps the recording if nobody answers.
  useEffect(() => {
    if (!doubt) return;
    const timer = setTimeout(() => void api.closePill(), 8000);
    return () => clearTimeout(timer);
  }, [doubt]);
  return (
    <div data-pill className="h-full p-1">
      <div data-tauri-drag-region="deep" className="flex h-8 items-center gap-2 rounded-full bg-raised pr-1 pl-3 shadow-[0_0_0_1px_var(--hairline)]">
        {live && (
          <>
            <span className={live.paused ? "size-2 rounded-full bg-quiet" : "size-2 rounded-full bg-live"} />
            <span className="w-12 text-small font-medium">
              <Clock live={live} />
            </span>
            <Voices parts={wave.slice(-9)} className="h-4 w-9" />
            <span className="flex-1" />
            <button
              type="button"
              aria-label="Stop recording"
              title="Stop recording"
              disabled={stopping}
              onClick={() => {
                setStopping(true);
                api.stop().catch(() => setStopping(false));
              }}
              className="grid size-6 place-items-center rounded-full bg-live text-white disabled:opacity-40"
            >
              <Square size={9} fill="currentColor" aria-hidden />
            </button>
          </>
        )}
        {!live && doubt && (
          <>
            <span className="flex-1 text-small">Discard?</span>
            <button type="button" className={small} onClick={() => void api.closePill()}>
              No
            </button>
            <button type="button" className={`${small} text-live`} onClick={() => void api.discardShortRecording(doubt.id).finally(() => void api.closePill())}>
              Yes
            </button>
          </>
        )}
      </div>
    </div>
  );
}
