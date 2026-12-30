/** How long a transcript will take on this PC, from how fast it is really going. */

export type Sample = { at: number; done: number };
/** The first and the newest news about one meeting. */
export type Track = { first: Sample; last: Sample };

export function add(track: Track | undefined, sample: Sample): Track {
  // It began again.
  if (!track || sample.done < track.last.done) return { first: sample, last: sample };
  return { first: track.first, last: sample };
}

/** Milliseconds of talk written each millisecond, or null while that is only a guess. */
export function measured({ first, last }: Track, lengthMs: number): number | null {
  const [time, done] = [last.at - first.at, last.done - first.done];
  return time >= 5000 && done > 0 ? (done * lengthMs) / time : null;
}

/** Milliseconds left, or null if there is nothing to go by. `usual` is this PC's speed so far. */
export function left(track: Track, lengthMs: number, usual: number | null, now: number): number | null {
  const speed = measured(track, lengthMs) ?? usual;
  if (!speed) return null;
  return Math.max(0, ((1 - track.last.done) * lengthMs) / speed - (now - track.last.at));
}

export function about(ms: number): string {
  if (ms < 60_000) return "Less than a minute left";
  const minutes = Math.ceil(ms / 60_000);
  return minutes < 60 ? `About ${minutes} min left` : `About ${Math.floor(minutes / 60)} h ${minutes % 60} min left`;
}
