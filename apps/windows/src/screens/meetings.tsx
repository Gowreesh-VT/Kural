"use client";

import { ChevronDown, CircleDot, CirclePause, Search, TextQuote, TriangleAlert } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, type Choice, type Hit, type Live, type Meeting } from "../api.ts";
import { shownName } from "../lib/rows.ts";
import { clock, count, day, keys, length, names, position } from "../lib/show.ts";
import { about, left } from "../lib/speed.ts";
import { act, attempt, forGood, get, recording, set, show, usualSpeed, useShown } from "../lib/store.ts";
import { Banner, Button, Empty, Head, Initial, join, Menu, SearchField, type Item } from "../ui/controls.tsx";
import { typing, useKeys, useNow } from "../ui/hooks.ts";
import { Voices } from "../ui/voices.tsx";
import { DownloadBanner } from "./download.tsx";
import { Marked } from "./marked.tsx";

const chip = "h-7 shrink-0 rounded-full px-3 text-small font-medium transition-colors duration-150";

export function Meetings() {
  const { meetings, live, query, who, people } = {
    meetings: useShown((x) => x.meetings),
    live: useShown((x) => x.live),
    query: useShown((x) => x.query),
    who: useShown((x) => x.who),
    people: useShown((x) => x.people),
  };
  const shortcut = useShown((x) => (x.state!.shortcutTaken ? "" : x.state!.settings.shortcut));
  const search = useRef<HTMLDivElement>(null);
  const [chosen, choose] = useState<string | null>(null);
  const shown = meetings.filter((x) => x.id !== live?.id);
  const searching = who !== null || query.trim() !== "";
  const known = people.filter((x) => x.meetings > 0);

  useKeys((event) => {
    if (event.ctrlKey && event.key === "f") {
      search.current?.querySelector("input")?.focus();
      return true;
    }
    if (event.key === "Escape" && searching) {
      set({ query: "", who: null });
      return true;
    }
    if (typing(event) || searching || shown.length === 0) return;
    const place = shown.findIndex((x) => x.id === chosen);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const next = place < 0 ? 0 : Math.min(shown.length - 1, Math.max(0, place + (event.key === "ArrowDown" ? 1 : -1)));
      choose(shown[next]!.id);
      document.getElementById(shown[next]!.id)?.scrollIntoView({ block: "nearest" });
      return true;
    }
    const one = shown[place];
    if (event.key === "Enter" && one && !(event.target instanceof HTMLButtonElement)) {
      show(one.id);
      return true;
    }
    if (event.key === "Delete" && one) {
      void trash(one);
      return true;
    }
  });

  const days: [string, Meeting[]][] = [];
  for (const meeting of shown) {
    const name = day(meeting.startedAt);
    if (days.at(-1)?.[0] === name) days.at(-1)![1].push(meeting);
    else days.push([name, [meeting]]);
  }
  return (
    <>
      <Head title="Meetings">
        <div ref={search} className="w-60">
          <SearchField label="Search meetings" value={query} change={(query) => set({ query })} title="Ctrl + F" />
        </div>
        {!live && <Record />}
      </Head>
      <div className="flex flex-col gap-2 px-5 pb-2 empty:hidden">
        {live && <LiveStrip live={live} />}
        <Banners />
      </div>
      {searching && known.length > 0 && (
        <div className="flex shrink-0 gap-1.5 overflow-x-auto px-8 pb-2" style={{ scrollbarWidth: "none" }}>
          {known.map((one) => (
            <button key={one.id} type="button" aria-pressed={who === one.id} onClick={() => set({ who: who === one.id ? null : one.id })} className={join(chip, who === one.id ? "bg-fill text-white" : "bg-hover hover:bg-hairline")}>
              {shownName(one)}
            </button>
          ))}
        </div>
      )}
      {searching ? (
        <Results query={query.trim()} who={who} />
      ) : days.length > 0 ? (
        <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
          {days.map(([name, meetings]) => (
            <section key={name} aria-label={name}>
              <h2 className="px-3 pt-3 pb-2 text-small font-medium text-quiet">{name}</h2>
              <div className="mb-3 flex flex-col gap-0.5 rounded-xl bg-group p-1">
                {meetings.map((x) => (
                  <Row key={x.id} meeting={x} chosen={chosen === x.id} />
                ))}
              </div>
            </section>
          ))}
        </div>
      ) : (
        !live && <Empty icon={TextQuote} title="No meetings yet" text={`Join a call, then press Record${shortcut ? ` or ${keys(shortcut)}` : ""}.`} />
      )}
    </>
  );
}

const trash = (meeting: Meeting) => act(`Moved “${meeting.title}” to Trash`, () => api.deleteMeeting(meeting.id));

function Row({ meeting, chosen }: { meeting: Meeting; chosen: boolean }) {
  const others = meeting.people.filter((x) => x !== "You");
  const detail = [length(meeting.durationMs), names(meeting.people)].filter(Boolean).join(" · ");
  return (
    <button id={meeting.id} type="button" onClick={() => show(meeting.id)} className={join("flex min-h-14 items-center gap-4 rounded-lg px-3 py-2 text-left transition-colors duration-150", chosen ? "bg-hairline" : "hover:bg-hover")}>
      <span className="w-16 shrink-0 text-small text-quiet tabular-nums">{clock(meeting.startedAt)}</span>
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium">{meeting.title}</span>
        <span className="block truncate text-small text-quiet">
          {detail}
          {meeting.unnamed > 0 && <span className="text-warning"> · {meeting.unnamed} unnamed</span>}
        </span>
      </span>
      <Status meeting={meeting} />
      {others.length > 0 && (
        <span className="flex -space-x-1.5" aria-hidden>
          {others.slice(0, 3).map((x) => (
            <span key={x} className="rounded-full ring-2 ring-group">
              <Initial name={x} size={26} />
            </span>
          ))}
        </span>
      )}
    </button>
  );
}

function Status({ meeting }: { meeting: Meeting }) {
  const track = useShown((x) => x.progress[meeting.id]);
  const works = useShown((x) => x.state!.canTranscribe);
  const now = useNow(track !== undefined);
  const style = "flex shrink-0 items-center gap-1.5 text-small text-quiet";
  switch (meeting.state) {
    case "ready":
      return null;
    case "failed":
      return (
        <span className={join(style, "text-warning")}>
          <TriangleAlert size={13} aria-hidden /> {meeting.errorCode === "interrupted" ? "Cut short" : "Not finished"}
        </span>
      );
    case "recording":
    case "paused":
      return (
        <span className={style}>
          {meeting.state === "paused" ? <CirclePause size={13} aria-hidden /> : <CircleDot size={13} className="text-live" aria-hidden />}
          {meeting.state === "paused" ? "Paused" : "Recording"}
        </span>
      );
    default: {
      const rest = track && left(track, meeting.durationMs, usualSpeed(), now);
      return (
        <span className={style}>
          {works ? (rest ? about(rest) : "Writing the transcript") : "Waiting for the speech model"}
          {track && <progress value={track.last.done} aria-label="Writing the transcript" className="h-1 w-20 appearance-none overflow-hidden rounded-full [&::-webkit-progress-bar]:bg-hairline [&::-webkit-progress-value]:bg-kural" />}
        </span>
      );
    }
  }
}

function Record() {
  const busy = useShown((x) => x.busy);
  const shortcut = useShown((x) => (x.state!.shortcutTaken ? "" : x.state!.settings.shortcut));
  const part = "flex h-8 items-center transition-opacity duration-150 hover:opacity-85";
  return (
    <div className={join("flex shrink-0 items-center rounded-full bg-fill font-medium text-white", busy && "pointer-events-none opacity-50")}>
      <button type="button" title={keys(shortcut)} onClick={() => void recording(() => api.record(null))} className={join(part, "gap-2 pr-3 pl-4")}>
        <CircleDot size={15} strokeWidth={2} aria-hidden /> Record
      </button>
      <span className="h-4 w-px bg-white/30" />
      <Menu items={[{ text: "Record in Person", do: () => void recording(() => api.record({ kind: "nothing" })) }]}>
        <button type="button" aria-label="More ways to record" className={join(part, "pr-3 pl-2")}>
          <ChevronDown size={14} strokeWidth={2} aria-hidden />
        </button>
      </Menu>
    </div>
  );
}

// The recording that is going on

const sourceName = (from: Choice) => (from.kind === "app" ? `Your microphone and ${from.name}` : from.kind === "everything" ? "Your microphone and all sound from this PC" : "Only your microphone");

export function Clock({ live }: { live: Live }) {
  const now = useNow(!live.paused);
  return <span className="tabular-nums">{position(live.beforeMs + (live.paused ? 0 : now - live.since))}</span>;
}

function LiveStrip({ live }: { live: Live }) {
  const wave = useShown((x) => x.wave);
  const busy = useShown((x) => x.busy);
  const pc = useShown((x) => x.pc);
  const [apps, setApps] = useState<Choice[]>([]);
  const items: Item[] = [
    ...apps.map((one): Item => ({ text: one.kind === "app" ? one.name : "", checked: one.kind === "app" && live.using.kind === "app" && one.id === live.using.id, do: () => void recording(() => api.changeSource(one)) })),
    ...(apps.length > 0 ? (["line"] as const) : []),
    { text: "All sound from this PC", checked: live.using.kind === "everything", do: () => void recording(() => api.changeSource({ kind: "everything" })) },
  ];
  return (
    <section aria-label="Recording" className="flex animate-rise flex-col gap-2.5 rounded-xl bg-group p-4">
      <div className="flex items-center gap-3.5">
        <Voices parts={wave} className={join("h-9 w-18 shrink-0", live.paused && "opacity-30")} />
        <div className="min-w-0 flex-1">
          <div className="truncate text-heading font-semibold">{live.title}</div>
          <div className="text-quiet">
            {live.paused && "Paused at "}
            <Clock live={live} />
          </div>
        </div>
        <Button disabled={busy} onClick={() => void recording(api.pauseOrResume)}>
          {live.paused ? "Resume" : "Pause"}
        </Button>
        <Button look="live" disabled={busy} onClick={() => void recording(api.stop)}>
          Stop
        </Button>
      </div>
      {live.using.kind === "nothing" || !pc?.windows11 ? (
        <p className="text-small text-quiet">{sourceName(live.using)}</p>
      ) : (
        <Menu align="start" items={items} opened={() => void api.callApps().then(setApps, () => {})}>
          <button type="button" className="flex items-center gap-1 self-start text-small text-quiet">
            {sourceName(live.using)} <ChevronDown size={12} aria-hidden />
          </button>
        </Menu>
      )}
      {live.using.kind === "everything" && (
        <Banner text={pc?.windows11 === false ? "Windows 10 can't record one app alone. Kural records everything this PC plays, also music and notifications." : "Kural records everything this PC plays, also music and notifications."} />
      )}
      {live.notices.map((x) => (
        <Banner key={x.kind} text={x.text} serious={x.serious} />
      ))}
    </section>
  );
}

function Banners() {
  const state = useShown((x) => x.state!);
  const meetings = useShown((x) => x.meetings);
  const doubt = useShown((x) => x.doubt);
  const live = useShown((x) => x.live !== null);
  const [asked, setAsked] = useState(() => localStorage.getItem("backupAsked") !== null);
  const answer = () => {
    localStorage.setItem("backupAsked", "1");
    setAsked(true);
  };
  return (
    <>
      {doubt && meetings.some((x) => x.id === doubt.id) && (
        <Banner text={`That recording was only ${length(doubt.durationMs)} long.`}>
          <Button look="quiet" onClick={() => set({ doubt: null })}>
            Keep It
          </Button>
          <Button
            onClick={() => {
              set({ doubt: null });
              void forGood(() => api.discardShortRecording(doubt.id));
            }}
          >
            Discard
          </Button>
        </Banner>
      )}
      <DownloadBanner />
      {state.shortcutTaken && !live && (
        <Banner text={`Another program uses ${keys(state.settings.shortcut)}. Choose other keys for recording in Settings.`}>
          <Button onClick={() => set({ page: "settings" })}>Settings</Button>
        </Banner>
      )}
      {!asked && !live && meetings.length >= 3 && !state.settings.backupFolder && (
        <Banner text="Your meetings are only on this PC. Choose a folder for daily backups, best on another disk.">
          <Button look="quiet" onClick={answer}>
            Not Now
          </Button>
          <Button onClick={() => void chooseBackupFolder().then((done) => done && answer())}>Choose Folder…</Button>
        </Banner>
      )}
    </>
  );
}

export async function chooseBackupFolder(): Promise<boolean> {
  let chosen = false;
  await attempt(async () => {
    const folder = await api.chooseFolder("Choose a folder for backups");
    if (folder === null) return;
    await api.saveSettings({ ...get().state!.settings, backupFolder: folder });
    chosen = true;
  });
  return chosen;
}

// Search

function Results({ query, who }: { query: string; who: string | null }) {
  const letters = useShown((x) => x.state!.settings.letters);
  const changes = useShown((x) => x.changes);
  const [found, setFound] = useState<{ query: string; hits: Hit[] } | null>(null);
  useEffect(() => {
    let old = false;
    // Until the typing pauses.
    const timer = setTimeout(() => {
      const hits = who ? api.searchPerson(who, query, letters) : api.search(query, letters);
      hits.then((hits) => old || setFound({ query, hits }), () => {});
    }, 120);
    return () => {
      old = true;
      clearTimeout(timer);
    };
  }, [query, who, letters, changes]);
  if (!found) return <div className="flex-1" />;
  if (found.hits.length === 0) {
    return <Empty icon={Search} title="Nothing found" text={who ? "Nothing they said matches." : `No meeting, line or person matches “${found.query}”.`} />;
  }
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
      <p role="status" className="sr-only">
        {count(found.hits.length, "result")}
      </p>
      {found.hits.map((hit, i) => (
        <button key={i} type="button" onClick={() => show(hit.meetingId, hit.lineId)} className="block w-full rounded-lg px-3 py-2 text-left hover:bg-hover">
          <span className="line-clamp-3 text-[14px] leading-6">
            <Marked text={hit.lineId === null && !hit.inNotes ? hit.title : hit.text} find={found.query} />
          </span>
          <span className="mt-0.5 block truncate text-small text-quiet">
            {[hit.lineId && hit.speaker, (hit.lineId || hit.inNotes) && hit.title, `${day(hit.startedAt)}, ${clock(hit.startedAt + hit.startMs)}`].filter(Boolean).join(" · ")}
          </span>
        </button>
      ))}
    </div>
  );
}
