"use client";

import { TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { api, type State } from "../api.ts";
import { attempt, forGood, get, recording, set, useShown } from "../lib/store.ts";
import { Button, Field, Select } from "../ui/controls.tsx";
import { useAnswer, useFocus, useNow } from "../ui/hooks.ts";
import { Logo } from "../ui/logo.tsx";
import { Voices } from "../ui/voices.tsx";
import { DownloadPart } from "./download.tsx";
import { VoiceSample } from "./people.tsx";

type Step = "hello" | "model" | "try" | "voice";
const steps: Step[] = ["hello", "model", "try", "voice"];
const TEST_MS = 15_000;

/** The first launch, up to the first transcript (PRD 7.1). */
export function Welcome({ state }: { state: State }) {
  const [step, go] = useState<Step>("hello");
  const finish = () => set({ trying: false });
  return (
    <main className="flex h-full items-center justify-center bg-page">
      <div className="flex w-105 flex-col gap-8">
        <Logo size={72} />
        <div key={step} className="flex min-h-64 animate-page flex-col items-start gap-4">
          {step === "hello" && <Hello state={state} next={() => go("model")} />}
          {step === "model" && <Model next={() => go("try")} />}
          {step === "try" && <Try next={() => (get().state!.canTranscribe ? go("voice") : finish())} />}
          {step === "voice" && <Voice finish={finish} />}
        </div>
        <div role="img" aria-label={`Step ${steps.indexOf(step) + 1} of ${steps.length}`} className="flex gap-1.5">
          {steps.map((one) => (
            <span key={one} className={one === step ? "h-1.5 w-4.5 rounded-full bg-kural" : "size-1.5 rounded-full bg-hairline"} />
          ))}
        </div>
      </div>
    </main>
  );
}

function Title({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div>
      <h1 className="text-title font-semibold">{title}</h1>
      <p className="mt-2 text-[14px] leading-6 text-quiet">{children}</p>
    </div>
  );
}

function Hello({ state, next }: { state: State; next: () => void }) {
  const focus = useFocus<HTMLInputElement>();
  const [name, setName] = useState(state.prefs.name);
  const [microphone, setMicrophone] = useState(state.prefs.microphone);
  const microphones = useAnswer(api.microphones);
  const save = async () => {
    if (await attempt(() => api.savePrefs({ ...state.prefs, name: name.trim(), microphone }))) next();
  };
  return (
    <form
      className="contents"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <Title title="Welcome to Kural">Kural records your meetings and writes them down. Everything stays on this PC. Nothing is uploaded.</Title>
      <Field ref={focus} label="Your name" value={name} onChange={(e) => setName(e.target.value)} className="w-66!" />
      {microphones && microphones.length > 1 && (
        <Select label="Microphone" className="w-66" value={microphone ?? ""} change={(x) => setMicrophone(x || null)} options={[["", "Same microphone as Windows"], ...microphones.map((x): [string, string] => [x.id, x.name])]} />
      )}
      <Button look="main" type="submit">
        Continue
      </Button>
    </form>
  );
}

function Model({ next }: { next: () => void }) {
  const now = useShown((x) => x.download);
  const pc = useShown((x) => x.pc);
  return (
    <>
      <Title title="The speech model">Kural needs it to write down Tamil and English on this PC. After this download, Kural works without the internet.</Title>
      <div className="w-full">
        <DownloadPart />
      </div>
      {pc && pc.memoryGb > 0 && pc.memoryGb <= 8 && (
        <p className="flex items-start gap-2 text-small text-warning">
          <TriangleAlert size={14} className="mt-px shrink-0" aria-hidden /> This PC has {pc.memoryGb} GB of memory. Kural works, but slowly while other programs are open.
        </p>
      )}
      <Button look={now?.state === "done" ? "main" : "text"} disabled={now?.state === "preparing"} onClick={next}>
        {now?.state === "done" ? "Continue" : now?.state === "running" ? "Continue While It Downloads" : "Continue Without It"}
      </Button>
    </>
  );
}

/** Records for 15 seconds and shows what it heard (step 8). The recording then goes to Trash. */
function Try({ next }: { next: () => void }) {
  const live = useShown((x) => x.live);
  const wave = useShown((x) => x.wave);
  const pc = useShown((x) => x.pc);
  const [test, setTest] = useState<string | null>(null);
  const [loud, setLoud] = useState(false);
  const meeting = useShown((x) => x.meetings.find((one) => one.id === test));
  const now = useNow(live !== null);
  const text = useAnswer(async () => (test ? (await api.transcript(test, "tamil")).map((x) => x.text).join(" ") : ""), test);
  const works = useShown((x) => x.state!.canTranscribe);
  const heard = wave.some((x) => x.you > 0.1);
  useEffect(() => {
    if (heard && live) setLoud(true);
  }, [heard, live]);
  useEffect(() => {
    if (live) setTest(live.id);
  }, [live]);
  const over = live !== null && now - live.since >= TEST_MS;
  useEffect(() => {
    if (over) void recording(api.stop);
  }, [over]);

  const start = async () => {
    set({ trying: true });
    setLoud(false);
    if (test) await attempt(() => api.deleteMeeting(test));
    await attempt(() => api.saveSettings({ ...get().state!.settings, consentGiven: true }));
    await recording(() => api.record(null));
  };
  const leave = async () => {
    if (!get().state!.settings.consentGiven) {
      set({ trying: true });
      await attempt(() => api.saveSettings({ ...get().state!.settings, consentGiven: true }));
    }
    if (test) await forGood(() => api.deleteMeeting(test));
    next();
  };
  const problem = live?.notices.find((x) => x.serious)?.text ?? (test && !live && !loud ? "Kural didn't hear you. Is the right microphone connected and switched on? Windows Settings, Privacy & security, Microphone must allow desktop apps." : null);
  const writing = test && !live && works && meeting && meeting.state !== "ready" && meeting.state !== "failed";
  return (
    <>
      <Title title="Try it">
        Play a video with someone talking, and say something yourself. Kural records both for 15 seconds.
        {pc?.windows11 === false && " On Windows 10 it records everything this PC plays, also music and notifications."}
      </Title>
      {live && (
        <div className="flex h-14 w-full items-center gap-4 rounded-xl bg-group px-4">
          <Voices parts={wave} className="h-9 w-18" />
          <p className="flex-1 text-quiet">You above, this PC's sound below</p>
          <span className="tabular-nums">{Math.max(0, Math.ceil((TEST_MS - (now - live.since)) / 1000))} s</span>
        </div>
      )}
      {writing && (
        <p role="status" className="text-quiet">
          Writing it down…
        </p>
      )}
      {test && !live && loud && !writing && (
        <p className="max-h-40 w-full overflow-y-auto rounded-xl bg-group px-4 py-3 text-[14px] leading-6 select-text">{text || (works ? "Kural heard sound, but no clear words." : "Kural heard you. It can write this down once the speech model is here.")}</p>
      )}
      {problem && (
        <p role="alert" className="text-warning">
          {problem}
        </p>
      )}
      <div className="flex items-center gap-2">
        {test && !live && !writing ? (
          <>
            <Button look="main" onClick={() => void leave()}>
              Continue
            </Button>
            <Button look="quiet" onClick={() => void start()}>
              Try Again
            </Button>
          </>
        ) : (
          <>
            <Button look="main" disabled={live !== null || !!writing} onClick={() => void start()}>
              {live ? "Recording…" : "Record 15 Seconds"}
            </Button>
            {!live && !writing && (
              <Button look="text" onClick={() => void leave()}>
                Skip
              </Button>
            )}
          </>
        )}
      </div>
    </>
  );
}

function Voice({ finish }: { finish: () => void }) {
  return (
    <>
      <Title title="Your voice">When people share this PC's microphone, Kural can tell which lines are yours. Press Record and talk for 10 seconds about anything. Kural keeps a set of numbers that describes your voice, not the recording.</Title>
      <VoiceSample />
      <Button look="main" onClick={finish}>
        Done
      </Button>
    </>
  );
}
