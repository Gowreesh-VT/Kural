"use client";

import { type ReactNode, useEffect, useRef, useState } from "react";
import { api, type BackupCheck, type Prefs, type Settings, type Theme } from "../api.ts";
import { shortcut } from "../lib/keys.ts";
import { clock, count, day, keys, size } from "../lib/show.ts";
import { attempt, forGood, get, usualSpeed, useShown } from "../lib/store.ts";
import { Button, Choices, Field, Head, type Item, Menu, Select, Switch, useAsk } from "../ui/controls.tsx";
import { useAnswer } from "../ui/hooks.ts";
import { DownloadPart } from "./download.tsx";
import { chooseBackupFolder } from "./meetings.tsx";
import { VoiceSample } from "./people.tsx";

const change = (new_: Partial<Settings>) => attempt(() => api.saveSettings({ ...get().state!.settings, ...new_ }));
const prefer = (new_: Partial<Prefs>) => attempt(() => api.savePrefs({ ...get().state!.prefs, ...new_ }));

function Part({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  return (
    <section className="mb-7">
      <h2 className="px-1 pb-2 font-semibold">{title}</h2>
      <div className="divide-y divide-hairline rounded-xl bg-group px-4">{children}</div>
      {note && <p className="px-1 pt-2 text-small text-quiet">{note}</p>}
    </section>
  );
}

function Line({ name, note, children }: { name: string; note?: string | undefined; children: ReactNode }) {
  return (
    <div className="flex min-h-12 items-center gap-4 py-2">
      <div className="min-w-0 flex-1">
        <p>{name}</p>
        {note && <p className="text-small text-quiet">{note}</p>}
      </div>
      <div className="flex max-w-[65%] min-w-0 items-center gap-3">{children}</div>
    </div>
  );
}

export function SettingsPage() {
  return (
    <>
      <Head title="Settings" />
      <div className="min-h-0 flex-1 overflow-y-auto px-8 pb-6">
        <div className="mx-auto max-w-160">
          <General />
          <Files />
          <About />
        </div>
      </div>
    </>
  );
}

function General() {
  const { settings, prefs, canTranscribe, shortcutTaken } = useShown((x) => x.state!);
  const recording = useShown((x) => x.live !== null);
  const pc = useShown((x) => x.pc);
  const microphones = useAnswer(api.microphones);
  const missing = prefs.microphone && microphones && !microphones.some((x) => x.id === prefs.microphone);
  return (
    <>
      <Part title="You">
        <Line name="Your name">
          <NameField name={prefs.name} />
        </Line>
        <Line name="Your voice" note="Helps Kural tell which lines are yours when people share this PC's microphone">
          <VoiceSample off={recording || !canTranscribe} />
        </Line>
      </Part>
      <Part title="Recording" note={pc?.windows11 === false ? "This PC has Windows 10, which can't record one app alone. Kural records everything this PC plays during a call, also music and notifications." : ""}>
        <Line name="Microphone">
          <Select
            label="Microphone"
            value={prefs.microphone ?? ""}
            change={(x) => void prefer({ microphone: x || null })}
            options={[["", "Same as Windows"], ...(microphones ?? []).map((x): [string, string] => [x.id, x.name]), ...(missing ? [[prefs.microphone!, "Not connected"] as [string, string]] : [])]}
          />
        </Line>
        <Line name="Shortcut" note={shortcutTaken ? "Another program uses these keys. Choose other ones." : "Starts and stops a recording from any program"}>
          <Shortcut keys_={settings.shortcut} />
        </Line>
        <Line name="Stop after">
          <Select label="Stop after" value={String(settings.maxHours)} change={(x) => void change({ maxHours: Number(x) })} options={[["1", "1 hour"], ["2", "2 hours"], ["3", "3 hours"], ["4", "4 hours"]]} />
        </Line>
      </Part>
      <Part title="Transcripts">
        <Line name="Text size">
          <span style={{ fontSize: prefs.textSize }} className="truncate leading-8">
            வணக்கம் Hello
          </span>
          <TextSize value={prefs.textSize} />
        </Line>
        <Line name="Show words Kural isn't sure of in grey">
          <Switch label="Show words Kural isn't sure of in grey" on={settings.showUnclear} change={(x) => void change({ showUnclear: x })} />
        </Line>
        <Line name="Appearance">
          <Choices<Theme> label="Appearance" value={prefs.theme} change={(theme) => void prefer({ theme })} options={[["system", "Same as Windows"], ["light", "Light"], ["dark", "Dark"]]} />
        </Line>
      </Part>
    </>
  );
}

function NameField({ name }: { name: string }) {
  const [text, setText] = useState(name);
  return <Field label="Your name" className="w-56!" value={text} onChange={(e) => setText(e.target.value)} onBlur={() => text.trim() !== name && void prefer({ name: text.trim() })} />;
}

function TextSize({ value }: { value: number }) {
  const [now, setNow] = useState(value);
  const save = () => now !== value && void prefer({ textSize: now });
  return <input type="range" aria-label="Text size" min={12} max={24} step={1} value={now} onChange={(e) => setNow(Number(e.target.value))} onPointerUp={save} onKeyUp={save} className="w-32 accent-kural" />;
}

/** Click, then press the new keys. */
function Shortcut({ keys_ }: { keys_: string }) {
  const [listening, listen] = useState(false);
  useEffect(() => {
    if (!listening) return;
    const press = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      const new_ = event.key === "Escape" ? null : shortcut(event);
      if (new_) void change({ shortcut: new_ });
      if (new_ || event.key === "Escape") listen(false);
    };
    window.addEventListener("keydown", press, true);
    return () => window.removeEventListener("keydown", press, true);
  }, [listening]);
  return (
    <>
      {keys_ && !listening && (
        <Button look="quiet" onClick={() => void change({ shortcut: "" })}>
          Turn Off
        </Button>
      )}
      <Button aria-label={`Shortcut, ${keys_ ? keys(keys_) : "off"}`} onClick={() => listen(!listening)} onBlur={() => listen(false)}>
        {listening ? "Press keys…" : keys_ ? keys(keys_) : "Off"}
      </Button>
    </>
  );
}

const holds = (x: BackupCheck) => `${count(x.meetings, "meeting")} with ${count(x.lines, "line")}`;

function Files() {
  const { settings, folder, canTranscribe } = useShown((x) => x.state!);
  const recording = useShown((x) => x.live !== null);
  const used = useAnswer(api.storage);
  const backups = useAnswer(api.listBackups) ?? [];
  const [working, setWorking] = useState(false);
  const [result, setResult] = useState("");
  const { ask, asked } = useAsk();
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => void (alive.current = false);
  }, []);
  const work = async (action: () => Promise<string | void>) => {
    setWorking(true);
    setResult("");
    await attempt(async () => {
      const text = await action();
      if (alive.current) setResult(text ?? "");
    });
    if (alive.current) setWorking(false);
  };
  const restore = (path: string) =>
    work(async () => {
      const check = await api.checkBackup(path);
      ask({ title: "Restore this backup?", text: `It holds ${holds(check)}. They replace everything that is in Kural now.`, yes: "Restore", danger: true, do: () => void forGood(() => api.restoreBackup(path)) });
    });
  const keep = (days: number) => {
    if (days === 0) return void change({ keepAudioDays: 0 });
    ask({ title: "Delete older recordings?", text: `Recordings older than ${days === 365 ? "1 year" : `${days} days`} will be deleted, now and from now on. Transcripts stay.`, yes: "Delete Them", danger: true, do: () => void change({ keepAudioDays: days }) });
  };
  const last = used?.lastBackup ? `${day(used.lastBackup)}, ${clock(used.lastBackup)}` : "Not yet";
  const choices: Item[] = [...backups.map((x): Item => ({ text: x.day, do: () => void restore(x.path) })), ...(backups.length > 0 ? (["line"] as const) : []), { text: "Other File…", do: () => void api.chooseBackup().then((path) => (path ? restore(path) : undefined)) }];
  return (
    <>
      {asked}
      <Part title="Storage" note="Everything stays on this PC and isn't encrypted by Kural. Turn on device encryption or BitLocker in Windows to protect it.">
        <Line name="Recordings">
          <span className="text-quiet tabular-nums">{used && size(used.recordings)}</span>
          <Button
            disabled={recording || !used?.recordings}
            onClick={() => ask({ title: "Delete the recordings of all meetings?", text: "Transcripts stay. You won't be able to play them or transcribe them again. This can't be undone.", yes: "Delete All Recordings", danger: true, do: () => void forGood(api.deleteAllRecordings) })}
          >
            Delete All…
          </Button>
        </Line>
        <Line name="Keep recordings">
          <Select label="Keep recordings" value={String(settings.keepAudioDays)} change={(x) => keep(Number(x))} options={[["0", "Forever"], ["30", "For 30 days"], ["365", "For 1 year"]]} />
        </Line>
        <Line name="Transcripts">
          <span className="text-quiet tabular-nums">{used && size(used.database)}</span>
        </Line>
        {canTranscribe ? (
          <Line name="Speech model">
            <span className="text-quiet tabular-nums">{used && size(used.models)}</span>
          </Line>
        ) : (
          <div className="py-3">
            <p className="mb-2">Speech model</p>
            <DownloadPart />
          </div>
        )}
        <Line name="Folder">
          <span className="truncate text-small text-quiet select-text" title={folder}>
            {folder}
          </span>
        </Line>
      </Part>
      <Part title="Backups" note="Kural backs up every day and keeps the last 14 copies. A backup isn't encrypted, so keep it somewhere safe.">
        <Line name="Folder">
          <span className="truncate text-small text-quiet" title={settings.backupFolder ?? undefined}>
            {settings.backupFolder ?? "On this PC only"}
          </span>
          <Button disabled={working} onClick={() => void chooseBackupFolder()}>
            Choose…
          </Button>
        </Line>
        <Line name="Include recordings">
          <Switch label="Include recordings" on={settings.backupAudio} change={(x) => void change({ backupAudio: x })} />
        </Line>
        <Line name="Last backup" note={result || (used?.backupFailed ? "The last try failed. Is the disk connected?" : undefined)}>
          <span className="text-quiet">{last}</span>
          <Button disabled={working} onClick={() => void work(() => api.backUpNow().then(() => "Backed up."))}>
            Back Up Now
          </Button>
        </Line>
        <Line name="Restore">
          <Button look="quiet" disabled={working || backups.length === 0} onClick={() => void work(async () => `The backup of ${backups[0]!.day} works. It holds ${holds(await api.checkBackup(backups[0]!.path))}.`)}>
            Test Latest
          </Button>
          <Menu items={choices}>
            <Button disabled={working || recording}>Restore…</Button>
          </Menu>
        </Line>
      </Part>
      <Part title="Files">
        <Line name="All transcripts">
          <Button disabled={working} onClick={() => void work(() => api.chooseFolder("Choose a folder for the transcripts").then(async (to) => (to ? `Saved ${count(await api.exportAll(to), "transcript")}.` : undefined)))}>
            Save as Markdown…
          </Button>
        </Line>
        <Line name="Facts for solving problems" note="No names, words or sound">
          <Button onClick={() => void attempt(api.exportDiagnostics)}>Save Diagnostics…</Button>
        </Line>
      </Part>
    </>
  );
}

function About() {
  const speed = usualSpeed();
  const pc = useShown((x) => x.pc);
  return (
    <Part title="About">
      <Line name="Speed on this PC" note={pc && pc.memoryGb > 0 && pc.memoryGb <= 8 ? "This PC has 8 GB of memory. Close other programs if it gets slow." : undefined}>
        <span className="text-quiet">{speed ? `An hour of talk takes about ${count(Math.max(1, Math.round(60 / speed)), "minute")}` : "Known after your first transcript"}</span>
      </Line>
      <div className="py-3 text-small text-quiet select-text">
        <p>Built with Indic-Transcribe-Flex from Bodhan AI / AI4Bharat, under the Indic Open Model License v1.0.</p>
        <p>NVIDIA Canary-1B-v2, under CC BY 4.0. Voice separation and voice prints: pyannote segmentation (MIT) and WeSpeaker (CC BY 4.0).</p>
        <p>ONNX Runtime (MIT) and sherpa-onnx (Apache 2.0). Inter and Noto Sans Tamil, under the SIL Open Font License 1.1.</p>
      </div>
    </Part>
  );
}
