"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { say, useShown } from "../lib/store.ts";

/** What the engine says, asked again when anything may have changed. */
export function useAnswer<T>(ask: () => Promise<T>, ...on: unknown[]): T | undefined {
  const changes = useShown((x) => x.changes);
  const [answer, setAnswer] = useState<T>();
  const latest = useRef(ask);
  latest.current = ask;
  useEffect(() => {
    let old = false;
    latest.current().then((new_) => old || setAnswer(new_), (error) => old || say(error));
    return () => void (old = true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [changes, ...on]);
  return answer;
}

/** The time now, a few times a second. */
export function useNow(running: boolean): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    setNow(Date.now());
    if (!running) return;
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, [running]);
  return now;
}

export const typing = (event: KeyboardEvent) => event.target instanceof HTMLElement && event.target.matches("input, textarea, select");
/** A menu, popup or question has the keyboard. */
const covered = () => document.querySelector('[role="menu"], [role="dialog"], [role="alertdialog"]') !== null;

/** Keys for a whole page. Return true for a key that was used. */
export function useKeys(press: (event: KeyboardEvent) => boolean | void) {
  const latest = useRef(press);
  latest.current = press;
  useEffect(() => {
    const listen = (event: KeyboardEvent) => {
      if (!event.defaultPrevented && !covered() && latest.current(event)) event.preventDefault();
    };
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  }, []);
}

/** Puts the keyboard in a field as soon as it appears. */
export function useFocus<T extends HTMLElement>() {
  return useCallback((field: T | null) => field?.focus(), []);
}

export function useTheme() {
  const theme = useShown((x) => x.state?.prefs.theme ?? "system");
  useEffect(() => {
    const dark = matchMedia("(prefers-color-scheme: dark)");
    const paint = () => (document.documentElement.dataset.theme = theme === "system" ? (dark.matches ? "dark" : "light") : theme);
    paint();
    dark.addEventListener("change", paint);
    return () => dark.removeEventListener("change", paint);
  }, [theme]);
}
