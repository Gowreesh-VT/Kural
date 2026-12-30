"use client";

import { listen } from "@tauri-apps/api/event";
import { useSyncExternalStore } from "react";
import { api, type Download, type Live, type Meeting, type News, type Pc, type Person, type State, type WordChange } from "../api.ts";
import { demo } from "../call.ts";
import { add, measured, type Track } from "./speed.ts";

export type Page = "meetings" | "people" | "dictionary" | "trash" | "settings";
/** A change that can still be taken back. */
export type Toast = { id: number; change: number; text: string; learn?: WordChange };

type Shown = {
  state: State | null;
  /** Why the library can't be opened. */
  problem: string | null;
  pc: Pc | null;
  meetings: Meeting[];
  people: Person[];
  live: Live | null;
  /** The last few seconds of sound. */
  wave: { you: number; others: number }[];
  progress: Record<string, Track>;
  download: Download | null;
  page: Page;
  /** The meeting on screen, and the line to show in it. */
  open: string | null;
  goTo: string | null;
  query: string;
  /** Only what this person said is searched. */
  who: string | null;
  toast: Toast | null;
  message: string | null;
  /** Just ended, and perhaps not worth keeping. */
  doubt: Meeting | null;
  /** The welcome pages are making a test recording. */
  trying: boolean;
  busy: boolean;
  /** Counts up when anything may have changed. */
  changes: number;
};

const flat = Array.from({ length: 16 }, () => ({ you: 0, others: 0 }));

let now: Shown = {
  state: null,
  problem: null,
  pc: null,
  meetings: [],
  people: [],
  live: null,
  wave: flat,
  progress: {},
  download: null,
  page: "meetings",
  open: null,
  goTo: null,
  query: "",
  who: null,
  toast: null,
  message: null,
  doubt: null,
  trying: false,
  busy: false,
  changes: 0,
};
const first = now;
const watchers = new Set<() => void>();

export const get = () => now;

export function set(new_: Partial<Shown>) {
  now = { ...now, ...new_ };
  watchers.forEach((tell) => tell());
}

/** `pick` must return something that was already there, not something new. */
export function useShown<T>(pick: (shown: Shown) => T): T {
  const watch = (tell: () => void) => {
    watchers.add(tell);
    return () => void watchers.delete(tell);
  };
  return useSyncExternalStore(
    watch,
    () => pick(now),
    () => pick(first),
  );
}

export const say = (error: unknown) => set({ message: String(error) });

/** Does something that may go wrong. False if it did, and then the user has been told. */
export async function attempt(action: () => Promise<unknown>): Promise<boolean> {
  try {
    await action();
    return true;
  } catch (error) {
    say(error);
    return false;
  } finally {
    void refresh();
  }
}

let toasts = 0;

/** Changes something, and offers to take it back for a while. */
export async function act(text: string, action: () => Promise<number>): Promise<boolean> {
  return attempt(async () => {
    const id = ++toasts;
    set({ toast: { id, change: await action(), text } });
    setTimeout(() => get().toast?.id === id && set({ toast: null }), 20_000);
  });
}

export async function undo() {
  const { toast } = now;
  set({ toast: null });
  if (toast) await attempt(() => api.undo(toast.change));
}

/** For what can't be undone. An older "Undo" would then no longer fit. */
export function forGood(action: () => Promise<unknown>) {
  set({ toast: null });
  return attempt(action);
}

/** One recording action at a time. */
export async function recording(action: () => Promise<unknown>) {
  if (now.busy) return;
  set({ busy: true });
  await attempt(action);
  set({ busy: false });
}

export const show = (meeting: string, line: string | null = null) => set({ open: meeting, goTo: line, page: "meetings" });
export const go = (page: Page) => set({ page, open: null, who: null, query: "" });

/** This PC's usual speed, from the transcripts it has written so far. */
export const usualSpeed = () => Number(localStorage.getItem("speed")) || null;

let asking = 0;

export async function refresh() {
  const mine = ++asking;
  try {
    const [state, meetings, people] = await Promise.all([api.state(), api.listMeetings(), api.listPeople()]);
    if (mine === asking) set({ state, meetings, people, problem: null, changes: now.changes + 1 });
  } catch (error) {
    if (mine === asking) set(now.state ? { message: String(error) } : { problem: String(error) });
  }
}

const height = (loud: number) => Math.max(0, Math.min(1, (loud + 55) / 40));

function heard(news: News) {
  switch (news.kind) {
    case "changed":
      return void refresh();
    case "live":
      return set({ live: news.live, ...(news.live && news.live.id === now.live?.id ? {} : { wave: flat }) });
    case "level":
      return set({ wave: [...now.wave.slice(1), { you: height(news.mic), others: height(news.call) }] });
    case "progress":
      return set({
        progress: { ...now.progress, [news.meetingId]: add(now.progress[news.meetingId], { at: Date.now(), done: news.done }) },
      });
    case "ready": {
      const { [news.meetingId]: track, ...progress } = now.progress;
      const meeting = now.meetings.find((x) => x.id === news.meetingId);
      const speed = track && meeting && measured(track, meeting.durationMs);
      if (speed) localStorage.setItem("speed", String((usualSpeed() ?? speed) * 0.5 + speed * 0.5));
      set({ progress });
      return void refresh();
    }
    case "stopped":
      // A slip of a few seconds may not be worth keeping (REC-23).
      if (!now.trying) set(news.meeting.durationMs < 10_000 ? { doubt: news.meeting } : { open: news.meeting.id, page: "meetings" });
      return void refresh();
    case "download":
      return void api.download().then((download) => set({ download }), say);
    case "message":
      return set({ message: news.text });
  }
}

let started = false;

function hear(tell: (news: News) => void) {
  // The first part keeps the made-up meetings out of the real app.
  if (process.env.NODE_ENV === "development" && demo) void import("../demo").then((x) => x.listen(tell));
  else void listen<News>("kural", (event) => tell(event.payload));
}

/** Only what the small pill shows. */
export function startPill() {
  if (started) return;
  started = true;
  const some = (news: News) => {
    if (news.kind === "live" || news.kind === "level") heard(news);
    if (news.kind === "live" && news.live) set({ doubt: null });
    if (news.kind === "stopped") set({ doubt: news.meeting });
  };
  hear(some);
  void Promise.all([api.live(), api.state()]).then(([live, state]) => set({ live, state }), () => {});
}

/** Listens to Kural, and gets everything once. */
export function start() {
  if (started) return;
  started = true;
  hear(heard);
  void refresh();
  void Promise.all([api.live(), api.thisPc(), api.download()]).then(([live, pc, download]) => set({ live, pc, download }), say);
}
