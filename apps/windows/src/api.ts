// Made from src-tauri/src/api.rs by its test. Don't change it by hand.
import { call } from "./call";

export type Track = "mic" | "system";
export type CaptureMode = "app" | "browser" | "all" | "mic_only";
export type MeetingState = "recording" | "paused" | "stopping" | "processing" | "ready" | "failed";
export type Letters = "tamil" | "tanglish";
export type NameSource = "user" | "window" | "voice" | "remaining";
export type ExportFormat = "md" | "txt" | "srt";
export type Meeting = { id: string, title: string, sourceApp: string | null, mode: CaptureMode | null, startedAt: number, endedAt: number | null, durationMs: number, state: MeetingState, errorCode: string | null, 
/**
 * In Trash since then.
 */
deletedAt: number | null, 
/**
 * False once its recording was deleted.
 */
hasAudio: boolean, 
/**
 * Those who spoke and have a name, the user first.
 */
people: Array<string>, 
/**
 * How many speakers have no name yet, without those who hardly spoke (NAM-15).
 */
unnamed: number, folderId: string | null, tags: Array<string>, 
/**
 * From the calendar. Only to suggest names.
 */
invited: Array<string>, 
/**
 * Edits that don't fit the newest transcript. It isn't used until the user answers with
 * `use_new_transcript`.
 */
lostEdits: number, };
export type Settings = { 
/**
 * 1 to 4.
 */
maxHours: number, consentGiven: boolean, letters: Letters, shortcut: string, 
/**
 * Delete recordings after this many days. 0 keeps them.
 */
keepAudioDays: number, 
/**
 * `None` means the "backups" folder beside the database.
 */
backupFolder: string | null, backupAudio: boolean, 
/**
 * Mark words the model wasn't sure of (VIEW-9).
 */
showUnclear: boolean, 
/**
 * Offer to record when a call starts.
 */
detectCalls: boolean, autoStart: boolean, 
/**
 * Apps that are never offered (DET-7), by the system's id for them.
 */
neverAsk: Array<string>, 
/**
 * Show meetings from this computer's calendars.
 */
calendar: boolean, 
/**
 * Stars what was just said. Works only while recording.
 */
starShortcut: string, };
export type Gap = { track: Track, 
/**
 * A fixed code, such as "sleep" or "device".
 */
reason: string, startMs: number, endMs: number, };
export type Speaker = { id: string, 
/**
 * The person's name, or `label` if nobody knows it.
 */
name: string, 
/**
 * "You" or "Speaker 2".
 */
label: string, personId: string | null, isYou: boolean, source: NameSource | null, 
/**
 * 0 to 1, if the name came from a saved voice.
 */
likeness: number | null, talkedMs: number, 
/**
 * The user asked to remember this voice from this meeting.
 */
remembered: boolean, 
/**
 * Up to two people with a similar voice.
 */
suggestions: Array<Suggestion>, };
export type Suggestion = { personId: string, likeness: number, };
export type Person = { id: string, name: string, 
/**
 * Tells apart people with the same name, such as "college".
 */
note: string | null, isYou: boolean, meetings: number, hasVoice: boolean, };
export type WhoIs = { "kind": "known", personId: string, } | { "kind": "new", name: string, note: string | null, } | { "kind": "me" } | { "kind": "nobody" };
export type Clip = { startMs: number, endMs: number, };
export type Line = { id: string, 
/**
 * A person's name, "You" or "Speaker 2".
 */
speaker: string, speakerId: string, startMs: number, endMs: number, text: string, 
/**
 * The model couldn't make sense of this part, so `text` is empty.
 */
failed: boolean, 
/**
 * Someone else was talking at the same time.
 */
overlap: boolean, 
/**
 * Not what the model wrote: edited, corrected by the dictionary, or partly hidden echo.
 */
changed: boolean, 
/**
 * The words the model wasn't sure of, counted between spaces from 0.
 */
unclear: Array<number>, };
export type LineText = { text: string, 
/**
 * What the model wrote.
 */
original: string, };
export type Hit = { meetingId: string, title: string, startedAt: number, 
/**
 * `None` when the meeting's title, folder, a tag, a person in it or the notes matched.
 */
lineId: string | null, 
/**
 * `text` is from the user's notes.
 */
inNotes: boolean, speaker: string | null, startMs: number, text: string, };
export type Term = { id: string, term: string, misheard: Array<string>, 
/**
 * It came from an edit the user made.
 */
learned: boolean, };
export type WordChange = { from: string, to: string, };
export type Backup = { path: string, 
/**
 * The day it was made, such as "2026-12-30".
 */
day: string, };
export type BackupCheck = { meetings: number, lines: number, };
export type Storage = { recordings: number, database: number, models: number, lastBackup: number | null, 
/**
 * The last try didn't work, for example because the disk isn't connected.
 */
backupFailed: boolean, };
export type State = { settings: Settings, prefs: Prefs, canTranscribe: boolean, 
/**
 * Another program has the shortcut.
 */
shortcutTaken: boolean, folder: string, };
export type Prefs = { name: string, 
/**
 * `null` uses the one Windows uses for calls.
 */
microphone: string | null, theme: Theme, textSize: number, };
export type Theme = "system" | "light" | "dark";
export type Pc = { 
/**
 * Windows 10 can only record everything it plays (REC-14).
 */
windows11: boolean, memoryGb: number, };
export type Choice = { "kind": "app", id: string, name: string, isBrowser: boolean, } | { "kind": "everything" } | { "kind": "nothing" };
export type Mic = { id: string, name: string, };
export type Live = { id: string, title: string, paused: boolean, 
/**
 * What is really being recorded besides the microphone.
 */
using: Choice, 
/**
 * What the user or Kural chose. If it can't be recorded, `using` is everything.
 */
asked: Choice, 
/**
 * Recorded before `since`, which is a time like `Date.now()`.
 */
beforeMs: number, since: number, notices: Array<Notice>, };
export type Notice = { kind: NoticeKind, text: string, serious: boolean, };
export type NoticeKind = "mic" | "call" | "disk" | "time";
export type Download = { state: DownloadState, done: number, 
/**
 * Bytes in all. Before the first start, those still to come.
 */
total: number, problem: string | null, };
export type DownloadState = "waiting" | "running" | "preparing" | "done";
export type News = { "kind": "changed" } | { "kind": "live", live: Live | null, } | { "kind": "level", mic: number, call: number, } | { "kind": "progress", meetingId: string, done: number, } | { "kind": "ready", meetingId: string, } | { "kind": "stopped", meeting: Meeting, } | { "kind": "download" } | { "kind": "message", text: string, };

export const api = {
  state: () => call<State>("state"),
  saveSettings: (settings: Settings) => call<void>("save_settings", { settings }),
  savePrefs: (prefs: Prefs) => call<void>("save_prefs", { prefs }),
  thisPc: () => call<Pc>("this_pc"),
  showWindow: () => call<void>("show_window"),
  closePill: () => call<void>("close_pill"),
  live: () => call<Live | null>("live"),
  record: (from: Choice | null) => call<void>("record", { from }),
  recordMore: (meetingId: string) => call<void>("record_more", { meetingId }),
  pauseOrResume: () => call<void>("pause_or_resume"),
  stop: () => call<Meeting | null>("stop"),
  changeSource: (to: Choice) => call<void>("change_source", { to }),
  callApps: () => call<Array<Choice>>("call_apps"),
  microphones: () => call<Array<Mic>>("microphones"),
  sampleMyVoice: () => call<void>("sample_my_voice"),
  download: () => call<Download>("download"),
  startDownload: () => call<void>("start_download"),
  pauseDownload: () => call<void>("pause_download"),
  listMeetings: () => call<Array<Meeting>>("list_meetings"),
  renameMeeting: (meetingId: string, title: string) => call<number>("rename_meeting", { meetingId, title }),
  deleteMeeting: (meetingId: string) => call<number>("delete_meeting", { meetingId }),
  listTrash: () => call<Array<Meeting>>("list_trash"),
  restoreMeeting: (meetingId: string) => call<void>("restore_meeting", { meetingId }),
  deleteMeetingNow: (meetingId: string) => call<void>("delete_meeting_now", { meetingId }),
  discardShortRecording: (meetingId: string) => call<void>("discard_short_recording", { meetingId }),
  deleteRecording: (meetingId: string) => call<void>("delete_recording", { meetingId }),
  deleteAllRecordings: () => call<number>("delete_all_recordings"),
  retryMeeting: (meetingId: string) => call<void>("retry_meeting", { meetingId }),
  transcribeAgain: (meetingId: string) => call<void>("transcribe_again", { meetingId }),
  useNewTranscript: (meetingId: string, useIt: boolean) => call<void>("use_new_transcript", { meetingId, useIt }),
  transcript: (meetingId: string, letters: Letters) => call<Array<Line>>("transcript", { meetingId, letters }),
  gaps: (meetingId: string) => call<Array<Gap>>("gaps", { meetingId }),
  copyText: (meetingId: string, lineIds: Array<string>, letters: Letters) => call<string>("copy_text", { meetingId, lineIds, letters }),
  findInMeeting: (meetingId: string, query: string, letters: Letters) => call<Array<string>>("find_in_meeting", { meetingId, query, letters }),
  lineText: (lineId: string) => call<LineText>("line_text", { lineId }),
  editLine: (lineId: string, text: string) => call<number>("edit_line", { lineId, text }),
  restoreLine: (lineId: string) => call<number>("restore_line", { lineId }),
  deleteLine: (lineId: string) => call<number>("delete_line", { lineId }),
  moveLine: (lineId: string, speakerId: string | null) => call<number>("move_line", { lineId, speakerId }),
  changedWord: (before: string, after: string) => call<WordChange | null>("changed_word", { before, after }),
  undo: (change: number) => call<void>("undo", { change }),
  search: (query: string, letters: Letters) => call<Array<Hit>>("search", { query, letters }),
  searchPerson: (personId: string, query: string, letters: Letters) => call<Array<Hit>>("search_person", { personId, query, letters }),
  speakers: (meetingId: string) => call<Array<Speaker>>("speakers", { meetingId }),
  speakerClips: (speakerId: string) => call<Array<Clip>>("speaker_clips", { speakerId }),
  assignSpeakers: (speakerIds: Array<string>, who: WhoIs, remember: boolean, agreed: boolean) => call<number>("assign_speakers", { speakerIds, who, remember, agreed }),
  mergeSpeakers: (from: string, into: string) => call<number>("merge_speakers", { from, into }),
  listPeople: () => call<Array<Person>>("list_people"),
  renamePerson: (personId: string, name: string, note: string | null) => call<number>("rename_person", { personId, name, note }),
  mergePeople: (from: string, into: string) => call<number>("merge_people", { from, into }),
  deleteVoice: (personId: string) => call<void>("delete_voice", { personId }),
  deletePerson: (personId: string) => call<void>("delete_person", { personId }),
  listTerms: () => call<Array<Term>>("list_terms"),
  saveTerm: (id: string | null, term: string, misheard: Array<string>) => call<number>("save_term", { id, term, misheard }),
  learnTerm: (term: string, misheard: string) => call<number>("learn_term", { term, misheard }),
  deleteTerm: (id: string) => call<number>("delete_term", { id }),
  storage: () => call<Storage>("storage"),
  listBackups: () => call<Array<Backup>>("list_backups"),
  checkBackup: (path: string) => call<BackupCheck>("check_backup", { path }),
  backUpNow: () => call<void>("back_up_now"),
  restoreBackup: (path: string) => call<void>("restore_backup", { path }),
  chooseFolder: (title: string) => call<string | null>("choose_folder", { title }),
  chooseBackup: () => call<string | null>("choose_backup"),
  exportMeeting: (meetingId: string, format: ExportFormat) => call<boolean>("export_meeting", { meetingId, format }),
  exportAll: (folder: string) => call<number>("export_all", { folder }),
  exportDiagnostics: () => call<boolean>("export_diagnostics"),
};
