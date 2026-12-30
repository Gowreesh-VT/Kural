"use client";

import { api } from "../api.ts";
import { size } from "../lib/show.ts";
import { attempt, useShown } from "../lib/store.ts";
import { Banner, Button } from "../ui/controls.tsx";

function Bar({ share }: { share: number | null }) {
  return (
    <div role="progressbar" aria-label="Speech model" aria-valuenow={share === null ? undefined : Math.round(share * 100)} className="h-1.5 w-full overflow-hidden rounded-full bg-hairline">
      <div className={share === null ? "h-full w-1/3 animate-pulse rounded-full bg-kural" : "h-full origin-left rounded-full bg-kural transition-transform duration-300"} style={share === null ? undefined : { transform: `scaleX(${share})` }} />
    </div>
  );
}

const start = () => void attempt(api.startDownload);

/** The speech model on the welcome page: how big it is, how far it is, and a pause. */
export function DownloadPart() {
  const now = useShown((x) => x.download);
  if (!now) return null;
  if (now.state === "done") return <p className="text-quiet">The speech model is ready.</p>;
  const begun = now.done > 0;
  return (
    <div className="flex flex-col gap-3">
      {(begun || now.state !== "waiting") && <Bar share={now.state === "preparing" ? null : now.done / now.total} />}
      <div className="flex min-h-8 items-center gap-3">
        <p className="flex-1 text-quiet tabular-nums">
          {now.state === "preparing" ? "Getting it ready. This takes about a minute." : begun ? `${size(now.done)} of ${size(now.total)}` : `${size(now.total)}, only once`}
        </p>
        {now.state === "waiting" && <Button onClick={start}>{begun ? "Continue Download" : "Download"}</Button>}
        {now.state === "running" && <Button onClick={() => void attempt(api.pauseDownload)}>Pause</Button>}
      </div>
      {now.problem && (
        <p role="alert" className="text-warning">
          {now.problem}
        </p>
      )}
    </div>
  );
}

/** The same in one line, on the Meetings page. */
export function DownloadBanner() {
  const now = useShown((x) => x.download);
  const works = useShown((x) => x.state!.canTranscribe);
  if (!now || works || now.state === "done") return null;
  if (now.state === "preparing") return <Banner text="Getting the speech model ready…" />;
  if (now.state === "running") {
    return (
      <Banner text={`Downloading the speech model: ${size(now.done)} of ${size(now.total)}`}>
        <Button onClick={() => void attempt(api.pauseDownload)}>Pause</Button>
      </Banner>
    );
  }
  return (
    <Banner serious text={now.problem ?? `Kural can record, but needs its speech model to write transcripts (${size(now.total - now.done)}).`}>
      <Button onClick={start}>{now.done > 0 ? "Continue Download" : "Download"}</Button>
    </Banner>
  );
}
