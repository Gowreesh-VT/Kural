"use client";

import { BookA, List, Settings, Trash2, TriangleAlert, Users, type LucideIcon } from "lucide-react";
import { useEffect } from "react";
import { api } from "../api.ts";
import { act, go, type Page, set, start, undo, useShown } from "../lib/store.ts";
import { Ask, Button, Empty, join } from "../ui/controls.tsx";
import { typing, useKeys, useTheme } from "../ui/hooks.ts";
import { Logo } from "../ui/logo.tsx";
import { Dictionary } from "./dictionary.tsx";
import { Meetings } from "./meetings.tsx";
import { People } from "./people.tsx";
import { SettingsPage } from "./settings.tsx";
import { Transcript } from "./transcript.tsx";
import { Trash } from "./trash.tsx";
import { Welcome } from "./welcome.tsx";

const pages: [Page, string, LucideIcon][] = [
  ["meetings", "Meetings", List],
  ["people", "People", Users],
  ["dictionary", "Dictionary", BookA],
  ["trash", "Trash", Trash2],
  ["settings", "Settings", Settings],
];

export function Root() {
  useEffect(start, []);
  useTheme();
  const { state, problem, message, trying } = {
    state: useShown((x) => x.state),
    problem: useShown((x) => x.problem),
    message: useShown((x) => x.message),
    trying: useShown((x) => x.trying),
  };
  useKeys((event) => {
    if (event.ctrlKey && event.key === "z" && !typing(event)) {
      void undo();
      return true;
    }
  });
  if (problem) {
    return (
      <main className="flex h-full bg-page">
        <Empty icon={TriangleAlert} title="Kural couldn't open" text={problem} />
      </main>
    );
  }
  if (!state) return null;
  return (
    <>
      {!state.settings.consentGiven || trying ? (
        <Welcome state={state} />
      ) : (
        <div className="flex h-full">
          <Sidebar />
          <main className="relative my-2 mr-2 flex min-w-0 flex-1 flex-col overflow-hidden rounded-xl bg-page shadow-[0_0_0_1px_var(--hairline)]">
            <Shown />
            <UndoToast />
          </main>
        </div>
      )}
      <Ask
        question={message === null ? null : { title: "Kural", text: message, yes: "OK", do: () => set({ message: null }) }}
        close={() => set({ message: null })}
        only
      />
    </>
  );
}

function Shown() {
  const open = useShown((x) => x.meetings.find((one) => one.id === x.open));
  const page = useShown((x) => x.page);
  if (open) return <Transcript key={open.id} meeting={open} />;
  return (
    <div key={page} className="flex min-h-0 flex-1 animate-rise flex-col">
      {page === "meetings" && <Meetings />}
      {page === "people" && <People />}
      {page === "dictionary" && <Dictionary />}
      {page === "trash" && <Trash />}
      {page === "settings" && <SettingsPage />}
    </div>
  );
}

function Sidebar() {
  const page = useShown((x) => x.page);
  return (
    <nav aria-label="Pages" className="flex w-52 shrink-0 flex-col gap-0.5 px-2.5 pt-5 pb-3">
      <div className="mb-4 flex items-center gap-2.5 px-2.5" aria-hidden>
        <Logo size={20} />
        <span className="text-[16px] font-semibold">Kural</span>
      </div>
      {pages.map(([one, name, Icon]) => (
        <button
          key={one}
          type="button"
          onClick={() => go(one)}
          aria-current={page === one ? "page" : undefined}
          className={join(
            "flex h-[34px] items-center gap-2.5 rounded-lg px-2.5 text-left font-medium transition-colors duration-150",
            page === one ? "bg-side-row" : "hover:bg-hover",
            one === "settings" && "mt-auto",
          )}
        >
          <Icon size={16} strokeWidth={1.75} className={join("w-5", page === one ? "text-kural" : "text-quiet")} aria-hidden />
          {name}
        </button>
      ))}
    </nav>
  );
}

/** Takes the last change back, for a while after it. */
function UndoToast() {
  const toast = useShown((x) => x.toast);
  const open = useShown((x) => x.open);
  if (!toast) return null;
  const { learn } = toast;
  return (
    <div className={join("pointer-events-none absolute inset-x-6 z-30 flex justify-center", open ? "bottom-21" : "bottom-5")}>
      <div key={toast.id} role="status" className="pointer-events-auto flex h-9 min-w-0 animate-rise items-center gap-1 rounded-full bg-raised pr-1 pl-4 shadow-raised">
        <span className="mr-2 truncate">{toast.text}</span>
        {learn && (
          <Button look="text" className="h-7" onClick={() => void act(`Kural will write “${learn.to}”`, () => api.learnTerm(learn.to, learn.from))}>
            Always write “{learn.to}” for “{learn.from}”
          </Button>
        )}
        <Button look="text" className="h-7" title="Ctrl + Z" onClick={() => void undo()}>
          Undo
        </Button>
      </div>
    </div>
  );
}
