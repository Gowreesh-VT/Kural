/** Made-up meetings, to look at the pages in a browser. Only for development. */
import type { Download, Line, Live, Meeting, News, Person, Settings, Speaker, State, Term } from "./api.ts";

const hour = 3_600_000;
const today = new Date().setHours(16, 0, 0, 0);
const look = typeof location === "undefined" ? new URLSearchParams() : new URLSearchParams(location.search);

const settings: Settings = {
  maxHours: 2, consentGiven: !look.has("welcome"), letters: "tamil", shortcut: "Control+Alt+K", keepAudioDays: 0, backupFolder: null, backupAudio: false,
  showUnclear: true, detectCalls: false, autoStart: false, neverAsk: [], calendar: false, starShortcut: "",
};
let state: State = { settings, prefs: { name: "Arun", microphone: null, theme: look.has("dark") ? "dark" : "light", textSize: 15 }, canTranscribe: !look.has("welcome"), shortcutTaken: false, folder: "C:\\Users\\Arun\\AppData\\Local\\Kural Library" };

const meeting = (id: string, title: string, at: number, minutes: number, more: Partial<Meeting> = {}): Meeting => ({
  id, title, sourceApp: "Zoom", mode: "app", startedAt: at, endedAt: at + minutes * 60_000, durationMs: minutes * 60_000, state: "ready", errorCode: null, deletedAt: null, hasAudio: true,
  people: ["You", "Priya", "Karthik"], unnamed: 0, folderId: null, tags: [], invited: [], lostEdits: 0, ...more,
});
let meetings = look.has("empty")
  ? []
  : [
      meeting("m1", "Project sync", today, 48, { people: ["You", "Priya"], unnamed: 1 }),
      meeting("m2", "Release plan", today - 2 * hour, 32, { state: "processing", people: [] }),
      meeting("m3", "In-person meeting", today - 25 * hour, 18, { mode: "mic_only", people: ["You"], unnamed: 2 }),
      meeting("m4", "College group call", today - 27 * hour, 64, { people: ["You", "Priya", "Karthik", "Meena", "Divya"] }),
      meeting("m5", "Untitled meeting", today - 52 * hour, 7, { state: "failed", errorCode: "interrupted", people: [] }),
    ];
const people: Person[] = [
  { id: "you", name: "Arun", note: null, isYou: true, meetings: 4, hasVoice: true },
  { id: "p1", name: "Priya", note: null, isYou: false, meetings: 3, hasVoice: true },
  { id: "p2", name: "Karthik", note: "college", isYou: false, meetings: 1, hasVoice: false },
  { id: "p3", name: "Meena", note: null, isYou: false, meetings: 1, hasVoice: false },
];
const speaker = (id: string, label: string, talkedMs: number, more: Partial<Speaker> = {}): Speaker => ({ id, name: label, label, personId: null, isYou: false, source: null, likeness: null, talkedMs, remembered: false, suggestions: [], ...more });
const speakers = [
  speaker("s0", "You", 900_000, { isYou: true, personId: "you" }),
  speaker("s1", "Speaker 1", 700_000, { name: "Priya", personId: "p1", source: "voice", likeness: 0.86 }),
  speaker("s2", "Speaker 2", 240_000, { suggestions: [{ personId: "p2", likeness: 0.64 }] }),
  speaker("s3", "Speaker 3", 4_000),
];
const said: [number, string][] = [
  [1, "Okay, எல்லாரும் join பண்ணிட்டாங்களா? Let's start with the release plan."],
  [0, "Yes. நேத்து build ready ஆயிடுச்சு, but testing இன்னும் முடியல."],
  [0, "I think we need two more days."],
  [1, "சரி, two days okay தான். ஆனா client கிட்ட Friday-க்குள்ள demo காட்டணும்."],
  [2, "Demo-க்கு என்னென்ன features வேணும்னு ஒரு list அனுப்பறேன்."],
  [0, "Perfect. அந்த list வந்ததும் நான் priority set பண்றேன்."],
  [1, "Budget பத்தி அடுத்த meeting-ல பேசலாம். இப்போ timeline மட்டும் final பண்ணலாம்."],
  [2, "Okay, noted."],
];
let lines: Line[] = Array.from({ length: 40 }, (_, i) => {
  const [who, text] = said[i % said.length]!;
  return { id: `l${i}`, speaker: speakers[who]!.name, speakerId: speakers[who]!.id, startMs: i * 11_000 + 2000, endMs: i * 11_000 + 11_000, text, failed: i === 12, overlap: i === 5, changed: i === 3, unclear: i === 1 ? [2] : [] };
});
let terms: Term[] = [
  { id: "t1", term: "Kural", misheard: ["kural", "குரல்"], learned: false },
  { id: "t2", term: "Priya", misheard: ["Prea"], learned: true },
];
let live: Live | null = null;
let download: Download = { state: look.has("welcome") ? "waiting" : "done", done: 0, total: 3_190_000_000, problem: null };
const heard = new Set<(news: News) => void>();
const tell = (news: News) => heard.forEach((one) => one(news));
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

export function listen(one: (news: News) => void) {
  heard.add(one);
  if (heard.size > 1) return;
  let written = 0.35;
  setInterval(() => {
    if (live && !live.paused) tell({ kind: "level", mic: -45 + Math.random() * 35, call: -50 + Math.random() * 40 });
  }, 100);
  setInterval(() => tell({ kind: "progress", meetingId: "m2", done: Math.min(0.99, (written += 0.005)) }), 1000);
  if (look.has("live")) void record({ from: { kind: look.get("live") === "all" ? "everything" : "app", id: "zoom", name: "Zoom", isBrowser: false } });
}

function record({ from }: Record<string, unknown>) {
  const using = (from ?? { kind: "everything" }) as Live["using"];
  live = { id: "new", title: "Untitled meeting", paused: false, using, asked: using, beforeMs: 0, since: Date.now(), notices: [] };
  meetings = [meeting("new", live.title, Date.now(), 0, { state: "recording", people: [] }), ...meetings];
  tell({ kind: "live", live });
  tell({ kind: "changed" });
}

const answers: Record<string, (values: Record<string, unknown>) => unknown> = {
  state: () => state,
  save_settings: ({ settings }) => void ((state = { ...state, settings: settings as Settings }), tell({ kind: "changed" })),
  save_prefs: ({ prefs }) => void ((state = { ...state, prefs: prefs as State["prefs"] }), tell({ kind: "changed" })),
  this_pc: () => ({ windows11: !look.has("windows10"), memoryGb: look.has("windows10") ? 8 : 16 }),
  live: () => live,
  record,
  stop: () => {
    if (!live) return null;
    const durationMs = Date.now() - live.since;
    meetings = meetings.map((x) => (x.id === "new" ? { ...x, id: `new${Date.now()}`, durationMs, state: "ready" } : x));
    live = null;
    tell({ kind: "live", live });
    tell({ kind: "stopped", meeting: meetings[0]! });
    return meetings[0];
  },
  pause_or_resume: () => {
    live = live && { ...live, paused: !live.paused, beforeMs: live.paused ? live.beforeMs : live.beforeMs + Date.now() - live.since, since: Date.now() };
    tell({ kind: "live", live });
  },
  change_source: ({ to }) => {
    live = live && { ...live, using: to as Live["using"] };
    tell({ kind: "live", live });
  },
  call_apps: () => [{ kind: "app", id: "zoom", name: "Zoom", isBrowser: false }, { kind: "app", id: "chrome", name: "Google Chrome", isBrowser: true }],
  microphones: () => [{ id: "a", name: "Microphone Array (Realtek)" }, { id: "b", name: "Headset (Bluetooth)" }],
  sample_my_voice: () => wait(3000),
  download: () => download,
  start_download: () => {
    download = { ...download, state: "running" };
    const timer = setInterval(() => {
      if (download.state !== "running") return clearInterval(timer);
      download = { ...download, done: download.done + 90_000_000 };
      if (download.done >= download.total) {
        download = { ...download, done: download.total, state: "done" };
        state = { ...state, canTranscribe: true };
        tell({ kind: "changed" });
      }
      tell({ kind: "download" });
    }, 200);
    tell({ kind: "download" });
  },
  pause_download: () => void ((download = { ...download, state: "waiting" }), tell({ kind: "download" })),
  list_meetings: () => meetings,
  list_trash: () => [meeting("d1", "Old call", today - 200 * hour, 12, { deletedAt: today - 100 * hour })],
  delete_meeting: ({ meetingId }) => ((meetings = meetings.filter((x) => x.id !== meetingId)), 1),
  discard_short_recording: ({ meetingId }) => void (meetings = meetings.filter((x) => x.id !== meetingId)),
  rename_meeting: ({ meetingId, title }) => ((meetings = meetings.map((x) => (x.id === meetingId ? { ...x, title: String(title) } : x))), 1),
  transcript: ({ meetingId }) => (["m1", "m3", "m4"].includes(String(meetingId)) ? lines : []),
  gaps: () => [{ track: "system", reason: "device", startMs: 100_000, endMs: 107_000 }],
  copy_text: () => "…",
  find_in_meeting: ({ query }) => lines.filter((x) => x.text.toLowerCase().includes(String(query).toLowerCase())).map((x) => x.id),
  line_text: ({ lineId }) => ({ text: lines.find((x) => x.id === lineId)!.text, original: said[Number(String(lineId).slice(1)) % said.length]![1] }),
  edit_line: ({ lineId, text }) => ((lines = lines.map((x) => (x.id === lineId ? { ...x, text: String(text), changed: true } : x))), 1),
  delete_line: ({ lineId }) => ((lines = lines.filter((x) => x.id !== lineId)), 1),
  changed_word: () => ({ from: "bild", to: "build" }),
  search: ({ query }) => lines.filter((x) => x.text.toLowerCase().includes(String(query).toLowerCase())).slice(0, 12).map((x) => ({ meetingId: "m1", title: "Project sync", startedAt: today, lineId: x.id, inNotes: false, speaker: x.speaker, startMs: x.startMs, text: x.text })),
  search_person: () => [],
  speakers: ({ meetingId }) => (["m1", "m3", "m4"].includes(String(meetingId)) ? speakers : []),
  speaker_clips: ({ speakerId }) => lines.filter((x) => x.speakerId === speakerId).slice(0, 3).map(({ startMs, endMs }) => ({ startMs, endMs })),
  list_people: () => (look.has("empty") ? [] : people),
  list_terms: () => (look.has("empty") ? [] : terms),
  delete_term: ({ id }) => ((terms = terms.filter((x) => x.id !== id)), 1),
  storage: () => ({ recordings: 1_240_000_000, database: 4_100_000, models: 3_190_000_000, lastBackup: today - 20 * hour, backupFailed: false }),
  list_backups: () => [{ path: "b", day: "2026-12-29" }],
  check_backup: () => ({ meetings: 24, lines: 9120 }),
  back_up_now: () => wait(800),
};

export async function answer(command: string, values: Record<string, unknown>): Promise<unknown> {
  await wait(20);
  return answers[command]?.(values) ?? null;
}
