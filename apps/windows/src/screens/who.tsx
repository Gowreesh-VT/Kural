"use client";

import { AudioLines, Check, Play, Plus, Square, User } from "lucide-react";
import { Checkbox } from "radix-ui";
import { type ReactNode, useEffect, useState } from "react";
import { api, type Clip, type Meeting, type Speaker, type WhoIs } from "../api.ts";
import { type Player, usePlaying } from "../lib/player.ts";
import { candidates, shownName } from "../lib/rows.ts";
import { length, position } from "../lib/show.ts";
import { act, useShown } from "../lib/store.ts";
import { Button, Field, Initial, join, Switch } from "../ui/controls.tsx";
import { useFocus } from "../ui/hooks.ts";

type Picked = { kind: "person"; id: string } | { kind: "new" } | { kind: "me" } | null;

const same = (a: Picked, b: Picked) => a?.kind === b?.kind && (a?.kind !== "person" || (b?.kind === "person" && a.id === b.id));
const row = "flex h-8 w-full items-center gap-2 rounded-lg pr-2 pl-1 text-left transition-colors duration-150 disabled:opacity-40";
const dot = "grid size-5.5 shrink-0 place-items-center rounded-full";

/** Names a voice, and perhaps remembers it (8.4). `voices` are all of this person's in the meeting. */
export function Who({ meeting, speaker, voices, player, close }: { meeting: Meeting; speaker: Speaker; voices: string[]; player: Player; close: () => void }) {
  const people = useShown((x) => x.people);
  const letters = useShown((x) => x.state!.settings.letters);
  const recording = useShown((x) => x.live !== null);
  const focus = useFocus<HTMLInputElement>();
  const [clips, setClips] = useState<(Clip & { words: string })[] | null>(null);
  const [playing, setPlaying] = useState<number | null>(null);
  const [typed, setTyped] = useState("");
  const [note, setNote] = useState("");
  const [picked, setPicked] = useState<Picked>(speaker.personId ? { kind: "person", id: speaker.personId } : null);
  const [remember, setRemember] = useState(speaker.remembered);
  const [agreed, setAgreed] = useState(speaker.remembered);
  usePlaying(player);

  useEffect(() => {
    let old = false;
    void Promise.all([api.speakerClips(speaker.id), api.transcript(meeting.id, letters)]).then(([clips, lines]) => {
      const words = (clip: Clip) => lines.filter((x) => x.speakerId === speaker.id && x.startMs < clip.endMs && x.endMs > clip.startMs).map((x) => x.text).join(" ");
      if (!old) setClips(clips.map((x) => ({ ...x, words: words(x) })));
    }, () => old || setClips([]));
    return () => {
      old = true;
      player.stop();
    };
  }, [speaker.id, meeting.id, letters, player]);

  const pick = (next: Picked) => {
    // What one person agreed to says nothing about another.
    if (!same(next, picked)) setAgreed(false);
    setPicked(next);
  };
  const offered = candidates(typed, people, speaker.suggestions.map((x) => x.personId));
  const type = (text: string) => {
    setTyped(text);
    const now = candidates(text, people, speaker.suggestions.map((x) => x.personId));
    pick(!text.trim() ? null : now.taken ? { kind: "person", id: now.people[0]!.id } : { kind: "new" });
  };

  const inPerson = meeting.mode === "mic_only";
  const person = picked?.kind === "person" ? people.find((x) => x.id === picked.id) : undefined;
  const who: WhoIs | null = !picked ? null : picked.kind === "person" ? { kind: "known", personId: picked.id } : picked.kind === "me" ? { kind: "me" } : { kind: "new", name: typed.trim(), note: note.trim() || null };
  const ready = who !== null && (!remember || agreed || who.kind === "me");
  const save = async () => {
    if (!who || !ready) return;
    const name = who.kind === "me" ? "you" : person ? shownName(person) : typed.trim();
    if (await act(`${speaker.name} is ${name}`, () => api.assignSpeakers(voices, who, remember, agreed))) close();
  };

  const choice = (value: Exclude<Picked, null>, text: string, icon: ReactNode, hint?: string) => {
    const on = same(value, picked);
    return (
      <button key={value.kind === "person" ? value.id : value.kind} type="button" aria-pressed={on} onClick={() => pick(value)} className={join(row, on ? "bg-hover" : "hover:bg-hover")}>
        {icon}
        <span className="truncate">{text}</span>
        {hint && <span className="shrink-0 text-small text-quiet">{hint}</span>}
        <span className="flex-1" />
        {on && <Check size={14} className="shrink-0 text-kural" aria-hidden />}
      </button>
    );
  };
  const mark = (Icon: typeof Plus) => (
    <span className={join(dot, "bg-kural/15 text-kural")}>
      <Icon size={12} strokeWidth={2.25} aria-hidden />
    </span>
  );

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <div className="flex items-center gap-2.5">
        {speaker.personId ? (
          <Initial name={speaker.name} size={32} />
        ) : (
          <span className="grid size-8 shrink-0 place-items-center rounded-full bg-kural/15 text-kural">
            <AudioLines size={16} aria-hidden />
          </span>
        )}
        <div className="min-w-0">
          <h2 className="truncate text-heading font-semibold">{speaker.personId ? speaker.name : "Who is this?"}</h2>
          <p className="text-small text-quiet">
            {speaker.label} · talked {length(speaker.talkedMs)}
          </p>
        </div>
      </div>

      <div className="min-h-10 rounded-xl bg-hover p-1" title={recording ? "You can listen after this recording" : undefined}>
        {clips === null && <p className="grid h-24 place-items-center text-small text-quiet">Finding clips</p>}
        {clips?.length === 0 && <p className="grid h-8 place-items-center text-small text-quiet">No clear clip to play</p>}
        {clips?.map((clip, i) => {
          const on = playing === i && player.playing;
          return (
            <button
              key={clip.startMs}
              type="button"
              disabled={recording || !meeting.hasAudio}
              aria-label={`${on ? "Stop" : "Play"} clip ${i + 1}: ${clip.words}`}
              onClick={() => {
                if (on) return player.stop();
                setPlaying(i);
                void player.play(meeting, clip.startMs, clip.endMs);
              }}
              className={join(row, "hover:bg-hover")}
            >
              <span className={join(dot, on ? "bg-fill text-white" : "bg-kural/15 text-kural")}>{on ? <Square size={9} fill="currentColor" aria-hidden /> : <Play size={10} fill="currentColor" className="ml-px" aria-hidden />}</span>
              <span className="flex-1 truncate">{clip.words || `Clip ${i + 1}`}</span>
              <span className="text-small text-quiet tabular-nums">{position(clip.startMs)}</span>
            </button>
          );
        })}
      </div>

      <div className="flex flex-col gap-1">
        <Field ref={focus} label="Type a name" value={typed} onChange={(e) => type(e.target.value)} />
        <div className="flex max-h-36 flex-col overflow-y-auto empty:hidden">
          {inPerson && !typed && choice({ kind: "me" }, "This is me", mark(User))}
          {offered.people.map((x) => choice({ kind: "person", id: x.id }, shownName(x), <Initial name={shownName(x)} size={22} />, speaker.suggestions.some((y) => y.personId === x.id) ? "sounds similar" : undefined))}
          {typed.trim() && choice({ kind: "new" }, offered.taken ? "This is someone else" : `Add “${typed.trim()}”`, mark(Plus))}
        </div>
        {picked?.kind === "new" && offered.taken && <Field label="Note to tell them apart, such as “college”" value={note} onChange={(e) => setNote(e.target.value)} />}
      </div>

      <div className="flex flex-col gap-2.5">
        <div className="flex items-center" title="Kural keeps a set of numbers on this PC, not the recording">
          <div className="flex-1" aria-hidden>
            <p>Remember this voice</p>
            <p className="text-small text-quiet">Names them by itself next time</p>
          </div>
          <Switch label="Remember this voice" on={remember} change={setRemember} />
        </div>
        {remember && picked?.kind !== "me" && (
          <label className="flex animate-rise items-center gap-2 text-small">
            <Checkbox.Root checked={agreed} onCheckedChange={(x) => setAgreed(x === true)} className="grid size-4 shrink-0 place-items-center rounded bg-hover shadow-[0_0_0_1px_var(--quiet)] data-[state=checked]:bg-fill data-[state=checked]:shadow-none">
              <Checkbox.Indicator>
                <Check size={12} strokeWidth={3} className="text-white" aria-hidden />
              </Checkbox.Indicator>
            </Checkbox.Root>
            I asked them, and they agreed
          </label>
        )}
      </div>

      <div className="flex justify-end gap-2">
        <Button look="quiet" onClick={close}>
          Cancel
        </Button>
        <Button look="main" type="submit" disabled={!ready}>
          Save
        </Button>
      </div>
    </form>
  );
}
