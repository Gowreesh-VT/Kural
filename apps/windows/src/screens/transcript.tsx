"use client";

import { ArrowLeft, AudioLines, Check, ChevronDown, ChevronUp, CircleHelp, Copy, Ellipsis, FileX, Pause, Play, Search, TriangleAlert, Users } from "lucide-react";
import { Popover } from "radix-ui";
import { memo, type MouseEvent, type ReactNode, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { api, type Gap, type Letters, type Line, type Meeting, type Speaker } from "../api.ts";
import { type Player, usePlayer, usePlaying } from "../lib/player.ts";
import { hardlySpoke, onePerPerson, rows, shares } from "../lib/rows.ts";
import { clock, day, length, names, position } from "../lib/show.ts";
import { about, left } from "../lib/speed.ts";
import { act, attempt, forGood, get, go, recording, set, usualSpeed, useShown } from "../lib/store.ts";
import { Banner, Button, Choices, Empty, IconButton, Initial, join, Menu, SearchField, useAsk, type Item } from "../ui/controls.tsx";
import { typing, useAnswer, useFocus, useKeys, useNow } from "../ui/hooks.ts";
import { Voices } from "../ui/voices.tsx";
import { Marked } from "./marked.tsx";
import { Who } from "./who.tsx";

/** "Who is this?" for this speaker, beside this turn or in the row of voices at the top. */
type Asked = { speaker: string; turn: string };
const ROW = "voices";

const back = () => set({ open: null, goTo: null });
const pickLetters = (letters: Letters) => attempt(() => api.saveSettings({ ...get().state!.settings, letters }));

/** The last line that began before this moment. */
function lineAt(lines: Line[], ms: number): string | null {
  let [low, high] = [0, lines.length];
  while (low < high) {
    const middle = (low + high) >> 1;
    if (lines[middle]!.startMs <= ms) low = middle + 1;
    else high = middle;
  }
  return lines[low - 1]?.id ?? null;
}

export function Transcript({ meeting }: { meeting: Meeting }) {
  const { settings, prefs, canTranscribe } = useShown((x) => x.state!);
  const { letters } = settings;
  const live = useShown((x) => x.live);
  const goTo = useShown((x) => x.goTo);
  const all = useAnswer(() => Promise.all([api.transcript(meeting.id, letters), api.gaps(meeting.id), api.speakers(meeting.id)]), letters);
  const [lines, gaps, speakers] = all ?? [[], [], []];
  const player = usePlayer();
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [editing, setEditing] = useState<string | null>(null);
  const [asking, setAsking] = useState<Asked | null>(null);
  const [finding, setFinding] = useState(false);
  const [find, setFind] = useState("");
  const [found, setFound] = useState<string[]>([]);
  const [place, setPlace] = useState(0);
  const [target, setTarget] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const page = useRef<HTMLDivElement>(null);
  const { ask, asked } = useAsk();

  const current = useSyncExternalStore(
    player.watch,
    () => (player.playing || player.positionMs > 0 ? lineAt(lines, player.positionMs) : null),
    () => null,
  );
  const turns = useMemo(() => rows(lines, gaps, speakers), [lines, gaps, speakers]);
  const canPlay = meeting.hasAudio && meeting.durationMs > 0 && live === null;

  // Kural makes no sound while recording (REC-15).
  useEffect(() => {
    if (live) player.stop();
  }, [live, player]);

  const scrollTo = useCallback((line: string) => {
    setTarget(line);
    document.getElementById(line)?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, []);

  // A search result opened this meeting.
  useEffect(() => {
    if (goTo && lines.length > 0) {
      scrollTo(goTo);
      set({ goTo: null });
    }
  }, [goTo, lines, scrollTo]);

  useEffect(() => {
    if (!finding || !find.trim()) return setFound([]);
    let old = false;
    const timer = setTimeout(() => {
      void api.findInMeeting(meeting.id, find.trim(), letters).then((ids) => {
        if (old) return;
        setFound(ids);
        setPlace(0);
        if (ids[0]) scrollTo(ids[0]);
      }, () => {});
    }, 120);
    return () => {
      old = true;
      clearTimeout(timer);
    };
  }, [finding, find, letters, meeting.id, lines, scrollTo]);

  const next = (by: number) => {
    if (found.length === 0) return;
    const to = (place + by + found.length) % found.length;
    setPlace(to);
    scrollTo(found[to]!);
  };
  const stopFinding = () => {
    setFinding(false);
    setFind("");
    setTarget(null);
  };

  const copy = async () => {
    await attempt(async () => {
      const ids = lines.filter((x) => chosen.size === 0 || chosen.has(x.id)).map((x) => x.id);
      await navigator.clipboard.writeText(await api.copyText(meeting.id, ids, letters));
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    });
  };

  const press = useCallback(
    (line: Line, event: MouseEvent) => {
      if (event.ctrlKey) {
        setChosen((old) => {
          const now = new Set(old);
          if (!now.delete(line.id)) now.add(line.id);
          return now;
        });
        return;
      }
      setChosen(new Set());
      if (canPlay && !window.getSelection()?.toString()) void player.play(meeting, line.startMs);
    },
    [canPlay, meeting, player],
  );

  const toggle = () => {
    if (player.playing) player.stop();
    else void player.play(meeting, player.positionMs >= meeting.durationMs ? 0 : player.positionMs);
  };

  useKeys((event) => {
    if (event.ctrlKey && event.key === "f" && lines.length > 0) {
      setFinding(true);
      return true;
    }
    if (event.key === "Escape" && !editing) {
      if (finding) stopFinding();
      else if (chosen.size > 0) setChosen(new Set());
      else back();
      return true;
    }
    if (typing(event)) return;
    if (event.altKey && event.key === "ArrowLeft") {
      back();
      return true;
    }
    if (event.key === " " && canPlay && !(event.target instanceof HTMLButtonElement)) {
      toggle();
      return true;
    }
    if (event.ctrlKey && event.key === "c" && chosen.size > 0) {
      void copy();
      return true;
    }
  });

  const settled = meeting.state === "ready" || meeting.state === "failed";
  const more: Item[] = [
    { text: "Save as Markdown…", off: lines.length === 0, do: () => void attempt(() => api.exportMeeting(meeting.id, "md")) },
    { text: "Save as Plain Text…", off: lines.length === 0, do: () => void attempt(() => api.exportMeeting(meeting.id, "txt")) },
    "line",
    { text: "Continue Recording This Meeting", off: live !== null || meeting.state !== "ready" || !meeting.hasAudio, do: () => void recording(() => api.recordMore(meeting.id)).then(() => get().live && go("meetings")) },
    { text: "Transcribe Again", off: meeting.state !== "ready" || !meeting.hasAudio || !canTranscribe, do: () => void forGood(() => api.transcribeAgain(meeting.id)) },
    "line",
    {
      text: "Delete Recording…",
      off: !meeting.hasAudio || !settled,
      do: () => ask({ title: "Delete this recording?", text: "The transcript stays. You won't be able to play it or transcribe it again. This can't be undone.", yes: "Delete Recording", danger: true, do: () => void forGood(() => api.deleteRecording(meeting.id)) }),
    },
    {
      text: "Move to Trash",
      off: live?.id === meeting.id,
      do: () => {
        back();
        void act(`Moved “${meeting.title}” to Trash`, () => api.deleteMeeting(meeting.id));
      },
    },
  ];
  const copyName = copied ? "Copied" : chosen.size === 0 ? "Copy" : `Copy ${chosen.size === 1 ? "1 line" : `${chosen.size} lines`}`;

  return (
    <div className="flex min-h-0 flex-1 animate-page flex-col">
      {asked}
      <div className="flex shrink-0 flex-col gap-2 px-4 pt-3 pb-2">
        <div className="flex items-center gap-1.5">
          <IconButton icon={ArrowLeft} name="Back" onClick={back} />
          <div className="flex-1" />
          {lines.length > 0 && (
            <>
              <Choices label="Letters for Tamil words" value={letters} change={(x) => void pickLetters(x)} options={[["tamil", "Tamil"], ["tanglish", "Tanglish"]]} />
              {chosen.size > 0 && (
                <Button className="ml-1" onClick={() => void copy()}>
                  {copyName}
                </Button>
              )}
              {chosen.size === 0 && <IconButton icon={copied ? Check : Copy} name={copyName} onClick={() => void copy()} />}
              <IconButton icon={Search} name="Find in this meeting" onClick={() => setFinding(true)} />
            </>
          )}
          <Menu items={more}>
            <IconButton icon={Ellipsis} name="More" />
          </Menu>
        </div>
        {finding && (
          <div className="flex animate-rise items-center gap-1.5">
            <FindField value={find} change={setFind} next={next} />
            <span role="status" className="mx-2 whitespace-nowrap text-quiet tabular-nums">
              {find.trim() && (found.length === 0 ? "Not found" : `${place + 1} of ${found.length}`)}
            </span>
            <IconButton icon={ChevronUp} name="Previous" disabled={found.length === 0} onClick={() => next(-1)} />
            <IconButton icon={ChevronDown} name="Next" disabled={found.length === 0} onClick={() => next(1)} />
            <div className="flex-1" />
            <Button onClick={stopFinding}>Done</Button>
          </div>
        )}
        {meeting.lostEdits > 0 && (
          <Banner serious text={meeting.lostEdits === 1 ? "The new transcript has no place for one of your edits." : `The new transcript has no place for ${meeting.lostEdits} of your edits.`}>
            <Button look="quiet" onClick={() => void forGood(() => api.useNewTranscript(meeting.id, false))}>
              Keep This One
            </Button>
            <Button onClick={() => void forGood(() => api.useNewTranscript(meeting.id, true))}>Use the New One</Button>
          </Banner>
        )}
      </div>
      <div ref={page} className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        <div className="mx-auto flex w-full max-w-[860px] flex-col gap-3.5 px-8 pt-1 pb-7">
          <Title meeting={meeting} />
          <VoicesRow meeting={meeting} speakers={speakers} player={player} asking={asking} ask={setAsking} />
        </div>
        {lines.length > 0 ? (
          <div className="@container mx-auto flex w-full max-w-[860px] flex-col gap-5 px-8 pb-8" style={{ fontSize: prefs.textSize }}>
            {turns.map((row) =>
              row.kind === "gap" ? (
                <Lost key={row.id} gap={row.gap} />
              ) : (
                <Turn
                  key={row.id}
                  id={row.id}
                  meeting={meeting}
                  lines={row.lines}
                  time={clock(meeting.startedAt + row.startMs)}
                  speakers={speakers}
                  player={player}
                  current={row.lines.some((x) => x.id === current) ? current : null}
                  target={row.lines.some((x) => x.id === target) ? target : null}
                  editing={row.lines.some((x) => x.id === editing) ? editing : null}
                  chosen={row.lines.some((x) => chosen.has(x.id)) ? chosen : none}
                  asking={asking?.turn === row.id ? asking : null}
                  find={finding ? find.trim() : ""}
                  unclear={settings.showUnclear}
                  press={press}
                  edit={setEditing}
                  ask={setAsking}
                />
              ),
            )}
          </div>
        ) : (
          all && <Nothing meeting={meeting} />
        )}
      </div>
      {canPlay && <PlayerBar player={player} meeting={meeting} lines={lines} speakers={speakers} toggle={toggle} />}
    </div>
  );
}

const none: ReadonlySet<string> = new Set();

function FindField({ value, change, next }: { value: string; change: (text: string) => void; next: (by: number) => void }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => box.current?.querySelector("input")?.focus(), []);
  return (
    <div ref={box} className="w-70">
      <SearchField label="Find in this meeting" value={value} change={change} onKeyDown={(e) => e.key === "Enter" && next(e.shiftKey ? -1 : 1)} />
    </div>
  );
}

/** The meeting's name, which can be changed in place, and when it was. */
function Title({ meeting }: { meeting: Meeting }) {
  const [title, setTitle] = useState(meeting.title);
  const cancelled = useRef(false);
  useEffect(() => setTitle(meeting.title), [meeting.title]);
  const save = () => {
    const text = title.split(/\s+/).filter(Boolean).join(" ");
    if (cancelled.current || !text || text === meeting.title) setTitle(meeting.title);
    else void act("Renamed the meeting", () => api.renameMeeting(meeting.id, text));
    cancelled.current = false;
  };
  return (
    <div>
      <input
        aria-label="Meeting title"
        title="Click to rename"
        value={title}
        spellCheck={false}
        onChange={(e) => setTitle(e.target.value)}
        onBlur={save}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== "Escape") return;
          e.stopPropagation();
          e.preventDefault();
          cancelled.current = e.key === "Escape";
          e.currentTarget.blur();
        }}
        className="-mx-2 w-[calc(100%+1rem)] rounded-lg bg-transparent px-2 py-0.5 text-title font-semibold text-ellipsis select-text hover:bg-hover focus:bg-hover"
      />
      <p className="mt-0.5 text-quiet">{[day(meeting.startedAt), clock(meeting.startedAt), length(meeting.durationMs), names(meeting.people)].filter(Boolean).join(" · ")}</p>
    </div>
  );
}

/** Beside what was clicked. */
function WhoPopup({ open, close, children, who, side }: { open: boolean; close: () => void; children: ReactNode; who: ReactNode; side: "right" | "bottom" }) {
  return (
    <Popover.Root open={open} onOpenChange={(open) => !open && close()}>
      <Popover.Anchor asChild>{children}</Popover.Anchor>
      <Popover.Portal>
        <Popover.Content aria-label="Who is this?" side={side} align="start" sideOffset={8} collisionPadding={12} className="z-40 w-80 rounded-2xl bg-raised p-4 text-plain shadow-raised outline-none data-[state=open]:animate-pop">
          {who}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** Everyone who spoke, the most talkative first (NAM-15). */
function VoicesRow({ meeting, speakers, player, asking, ask }: { meeting: Meeting; speakers: Speaker[]; player: Player; asking: Asked | null; ask: (asked: Asked | null) => void }) {
  const all = useMemo(() => onePerPerson(speakers), [speakers]);
  const main = all.filter((x) => !hardlySpoke(x));
  const brief = all.length - main.length;
  if (all.length === 0) return null;
  const look = "flex h-7 max-w-60 items-center gap-1.5 rounded-full bg-group pr-3 pl-1.5 text-small";
  const inside = (one: Speaker) => (
    <>
      {one.personId || one.isYou ? <Initial name={one.name} size={18} /> : <CircleHelp size={18} strokeWidth={1.75} className="text-warning" aria-hidden />}
      <span className="truncate font-medium">{one.name}</span>
      <span className="shrink-0 text-quiet tabular-nums">{length(one.talkedMs)}</span>
    </>
  );
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {main.map((one) => {
        if (one.isYou) {
          return (
            <span key={one.id} className={look}>
              {inside(one)}
            </span>
          );
        }
        const voices = one.personId ? speakers.filter((x) => x.personId === one.personId).map((x) => x.id) : [one.id];
        const close = () => ask(null);
        return (
          <WhoPopup key={one.id} side="bottom" open={asking?.turn === ROW && asking.speaker === one.id} close={close} who={<Who meeting={meeting} speaker={one} voices={voices} player={player} close={close} />}>
            <button type="button" title={why(one)} aria-label={`Who is ${one.name}?`} onClick={() => ask({ speaker: one.id, turn: ROW })} className={join(look, "transition-colors duration-150 hover:bg-hairline")}>
              {inside(one)}
            </button>
          </WhoPopup>
        );
      })}
      {brief > 0 && (
        <span className="pl-1 text-small text-quiet" title="Too short to tell who it was">
          {brief === 1 ? "1 short voice" : `${brief} short voices`}
        </span>
      )}
    </div>
  );
}

/** Why they have this name (NAM-7). */
function why(x: Speaker): string {
  switch (x.source) {
    case "user":
      return x.personId ? "You chose this name" : "You removed this name";
    case "voice":
      return `Kural recognised this voice${x.likeness === null ? "" : ` (${Math.round(x.likeness * 100)}% alike)`}`;
    case "window":
      return "The call window showed this name";
    case "remaining":
      return "The only person left on the call";
    case null:
      return x.suggestions.length === 0 ? "Kural doesn't know this voice" : "Kural isn't sure who this is";
  }
}

type TurnProps = {
  id: string;
  meeting: Meeting;
  lines: Line[];
  time: string;
  speakers: Speaker[];
  player: Player;
  current: string | null;
  target: string | null;
  editing: string | null;
  chosen: ReadonlySet<string>;
  asking: Asked | null;
  find: string;
  unclear: boolean;
  press: (line: Line, event: MouseEvent) => void;
  edit: (line: string | null) => void;
  ask: (asked: Asked | null) => void;
};

/** Lines by one speaker, one after another (VIEW-1). Names and times stand in the margin. */
const Turn = memo(function Turn({ id, meeting, lines, time, speakers, player, current, target, editing, chosen, asking, find, unclear, press, edit, ask }: TurnProps) {
  const speaker = speakers.find((x) => x.id === lines[0]!.speakerId);
  const name = speaker?.name ?? lines[0]!.speaker;
  const others = speakers.filter((x) => x.id !== speaker?.id);
  const close = () => ask(null);
  const items: Item[] = speaker
    ? [
        { text: speaker.personId ? "Change Name…" : "Who Is This?", do: () => setTimeout(() => ask({ speaker: speaker.id, turn: id })) },
        ...(speaker.personId ? [{ text: "Remove Name", do: () => void act(`Removed the name ${name}`, () => api.assignSpeakers([speaker.id], { kind: "nobody" }, false, false)) }] : []),
        ...(others.length > 0 ? [{ text: "Same Person As", items: others.map((x) => ({ text: x.name, do: () => void act(`Joined ${name} and ${x.name}`, () => api.mergeSpeakers(speaker.id, x.id)) })) }] : []),
      ]
    : [];
  const asked = asking && speaker && <Who meeting={meeting} speaker={speaker} voices={[speaker.id]} player={player} close={close} />;
  return (
    <article className="flex flex-col gap-1 [contain-intrinsic-size:auto_60px] [content-visibility:auto] @xl:flex-row @xl:gap-5">
      <header className="flex shrink-0 items-baseline gap-2 text-plain @xl:w-28 @xl:flex-col @xl:gap-0.5 @xl:pt-1">
        <WhoPopup side="right" open={asked !== null && asked !== undefined} close={close} who={asked}>
          {!speaker || speaker.label === "You" ? (
            <span className="max-w-full truncate font-medium text-kural">{name}</span>
          ) : (
            <span className="max-w-full">
              <Menu align="start" items={items}>
                <button type="button" title={why(speaker)} className={join("block max-w-full truncate rounded font-medium hover:underline", speaker.isYou && "text-kural")}>
                  {name}
                </button>
              </Menu>
            </span>
          )}
        </WhoPopup>
        <span className="text-small text-quiet tabular-nums">{time}</span>
        {speaker && !speaker.personId && !speaker.isYou && !hardlySpoke(speaker) && (
          <button type="button" aria-label={`Who is ${name}?`} onClick={() => ask({ speaker: speaker.id, turn: id })} className="text-small text-kural hover:underline">
            Who is this?
          </button>
        )}
      </header>
      <div className="min-w-0 flex-1">
        {lines.map((line) =>
          editing === line.id ? (
            <EditLine key={line.id} line={line} close={() => edit(null)} />
          ) : (
            <div
              key={line.id}
              id={line.id}
              className={join(
                "group relative -mx-2.5 rounded-lg py-1 pr-9 pl-2.5 leading-[1.65] transition-colors duration-150 select-text",
                chosen.has(line.id) ? "bg-kural/20" : target === line.id ? "bg-found/35" : current === line.id ? "bg-kural/10" : "hover:bg-hover",
              )}
              onClick={(e) => press(line, e)}
              onDoubleClick={() => edit(line.id)}
            >
              {line.failed ? <span className="text-quiet">Couldn't make out this part</span> : <Marked text={line.text} find={find} unclear={unclear ? line.unclear : []} />}
              {line.overlap && <Users size={12} className="ml-2 inline text-quiet" aria-label="People were talking at the same time" />}
              <div className="absolute top-0.5 right-1 opacity-0 group-hover:opacity-100 focus-within:opacity-100 has-data-[state=open]:opacity-100" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
                <Menu
                  items={[
                    { text: "Edit", do: () => setTimeout(() => edit(line.id)) },
                    ...(line.changed ? [{ text: "Restore Original", do: () => void act("Restored a line", () => api.restoreLine(line.id)) }] : []),
                    { text: "Delete Line", do: () => void act("Deleted a line", () => api.deleteLine(line.id)) },
                    "line",
                    {
                      text: "Someone Else Said This",
                      items: [
                        ...speakers.filter((x) => x.id !== line.speakerId).map((x) => ({ text: x.name, do: () => void act(`Moved a line to ${x.name}`, () => api.moveLine(line.id, x.id)) })),
                        "line",
                        { text: "Someone New", do: () => void act("Moved a line to someone new", () => api.moveLine(line.id, null)) },
                      ],
                    },
                  ]}
                >
                  <IconButton icon={Ellipsis} name="Change this line" size={14} className="size-7!" />
                </Menu>
              </div>
            </div>
          ),
        )}
      </div>
    </article>
  );
});

/** Edits one line where it stands, always in the letters it is saved in (VIEW-3). */
function EditLine({ line, close }: { line: Line; close: () => void }) {
  const [saved, setSaved] = useState({ text: "", original: "" });
  const [text, setText] = useState("");
  const focus = useFocus<HTMLTextAreaElement>();
  useEffect(() => {
    void attempt(async () => {
      const now = await api.lineText(line.id);
      setSaved(now);
      setText(now.text);
    });
  }, [line.id]);
  const canSave = text.trim() !== "" && text !== saved.text;
  const save = async () => {
    if (!canSave) return close();
    const done = await act("Edited a line", () => api.editLine(line.id, text.trim()));
    if (!done) return;
    close();
    const learn = await api.changedWord(saved.text, text.trim());
    const { toast } = get();
    if (learn && toast) set({ toast: { ...toast, learn } });
  };
  return (
    <div className="-mx-2.5 my-1 rounded-xl bg-raised p-2.5 shadow-[0_0_0_1.5px_var(--kural)]">
      <textarea
        ref={focus}
        aria-label="Text of this line"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
          else if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) void save();
          else return;
          e.preventDefault();
          e.stopPropagation();
        }}
        className="field-sizing-content block w-full resize-none bg-transparent leading-[1.65] select-text"
      />
      <div className="mt-2 flex items-center gap-2 text-small">
        <p className="line-clamp-3 flex-1 text-quiet select-text">{saved.original && saved.original !== saved.text && `Kural first wrote: ${saved.original}`}</p>
        <Button look="quiet" className="h-7 text-small" onClick={close}>
          Cancel
        </Button>
        <Button look="main" className="h-7 text-small" disabled={!canSave} onClick={() => void save()}>
          Save
        </Button>
      </div>
    </div>
  );
}

function Lost({ gap }: { gap: Gap }) {
  const lost = position(gap.endMs - gap.startMs);
  return (
    <p className="flex items-center gap-2 text-small text-quiet @xl:pl-33">
      <AudioLines size={14} aria-hidden />
      {gap.reason === "sleep" ? `This PC was asleep for ${lost}` : `${gap.track === "mic" ? "Your microphone" : "The call's sound"} was lost for ${lost}`}
    </p>
  );
}

/** What there is to say while there are no lines. */
function Nothing({ meeting }: { meeting: Meeting }) {
  const works = useShown((x) => x.state!.canTranscribe);
  const track = useShown((x) => x.progress[meeting.id]);
  const usual = usualSpeed();
  const now = useNow(track !== undefined);
  const retry = () => void forGood(() => api.retryMeeting(meeting.id));
  if (meeting.state === "failed") {
    const cut = meeting.errorCode === "interrupted";
    return (
      <Empty
        icon={TriangleAlert}
        title={cut ? "This recording was cut short" : "The transcript didn't finish"}
        text={!meeting.hasAudio ? "Its recording isn't on this PC, so it can't be transcribed." : cut ? "Kural closed while recording. Everything up to then is saved." : "Your recording is safe. You can play it below."}
      >
        {meeting.hasAudio && (
          <Button look="main" onClick={retry}>
            {cut && works ? "Finish Transcript" : "Try Again"}
          </Button>
        )}
      </Empty>
    );
  }
  if (meeting.state !== "ready" && !works) {
    return <Empty icon={FileX} title="Waiting for the speech model" text="Your recording is safe. Kural writes the transcript once its speech model is here." />;
  }
  if (meeting.state !== "ready") {
    const rest = track && left(track, meeting.durationMs, usual, now);
    // Before anything is written, this PC's usual speed is the best guess there is.
    const guess = rest ?? (usual ? meeting.durationMs / usual : null);
    return (
      <div className="flex flex-1 animate-rise flex-col items-center justify-center gap-3 pb-20" role="status">
        <div className="h-1.5 w-60 overflow-hidden rounded-full bg-hairline">
          <div className="h-full origin-left rounded-full bg-kural transition-transform duration-300" style={{ transform: `scaleX(${track?.last.done ?? 0})` }} />
        </div>
        <h2 className="text-heading font-semibold tabular-nums">
          Writing the transcript{track && ` ${Math.round(track.last.done * 100)}%`}
        </h2>
        <p className="text-quiet">{guess ? about(guess) : "Kural will know how long this takes after the first part."}</p>
        <p className="text-quiet">You can close this window. Kural keeps working.</p>
      </div>
    );
  }
  if (!works) return <Empty icon={FileX} title="No transcript" text="The speech model isn't here yet. You can still play the recording." />;
  return (
    <Empty icon={AudioLines} title="No speech found" text={meeting.hasAudio ? "The recording is kept. You can play it below." : "The recording was deleted."}>
      {meeting.hasAudio && <Button onClick={retry}>Transcribe</Button>}
    </Empty>
  );
}

/** Plays the meeting. The picture shows who talked when: you above, the others below. */
function PlayerBar({ player, meeting, lines, speakers, toggle }: { player: Player; meeting: Meeting; lines: Line[]; speakers: Speaker[]; toggle: () => void }) {
  usePlaying(player);
  const [parts, setParts] = useState(120);
  const box = useRef<HTMLDivElement>(null);
  const wasPlaying = useRef<boolean | null>(null);
  useEffect(() => {
    const watch = new ResizeObserver(([x]) => setParts(Math.max(20, Math.floor(x!.contentRect.width / 4))));
    watch.observe(box.current!);
    return () => watch.disconnect();
  }, []);
  const picture = useMemo(() => shares(lines, new Set(speakers.filter((x) => x.isYou).map((x) => x.id)), meeting.durationMs, parts), [lines, speakers, meeting.durationMs, parts]);
  const done = Math.min(1, player.positionMs / meeting.durationMs);
  const moveTo = (clientX: number) => {
    const { left, width } = box.current!.getBoundingClientRect();
    player.move(Math.max(0, Math.min(1, (clientX - left) / width)) * meeting.durationMs);
  };
  return (
    <div className="shrink-0 px-8 pt-1 pb-3.5">
      <div className="mx-auto flex h-12 max-w-[804px] animate-rise items-center gap-3.5 rounded-full bg-raised pr-4 pl-2 shadow-raised">
        <button type="button" aria-label={player.playing ? "Pause" : "Play"} title="Space" onClick={toggle} className="grid size-8 shrink-0 place-items-center rounded-full bg-fill text-white transition-transform duration-150 active:scale-95">
          {player.playing ? <Pause size={14} fill="currentColor" aria-hidden /> : <Play size={14} fill="currentColor" className="ml-0.5" aria-hidden />}
        </button>
        <div
          ref={box}
          role="slider"
          tabIndex={0}
          aria-label="Position"
          aria-valuemin={0}
          aria-valuemax={Math.round(meeting.durationMs / 1000)}
          aria-valuenow={Math.round(player.positionMs / 1000)}
          aria-valuetext={`${position(player.positionMs)} of ${position(meeting.durationMs)}`}
          className="h-8 flex-1 touch-none"
          onPointerDown={(e) => {
            e.currentTarget.setPointerCapture(e.pointerId);
            wasPlaying.current = player.playing;
            moveTo(e.clientX);
          }}
          onPointerMove={(e) => wasPlaying.current !== null && moveTo(e.clientX)}
          onPointerUp={() => {
            if (wasPlaying.current) void player.play(meeting, player.positionMs);
            wasPlaying.current = null;
          }}
          onKeyDown={(e) => {
            const by = e.key === "ArrowRight" ? 10_000 : e.key === "ArrowLeft" ? -10_000 : 0;
            if (by) player.move(Math.max(0, Math.min(meeting.durationMs, player.positionMs + by)));
          }}
        >
          <Voices parts={picture} done={done} className="size-full" />
        </div>
        <span className="shrink-0 text-small text-quiet tabular-nums">{player.failed ? "Can't play this recording" : `${position(player.positionMs)} / ${position(meeting.durationMs)}`}</span>
      </div>
    </div>
  );
}
