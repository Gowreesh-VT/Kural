"use client";

import { AudioLines, Ellipsis, Users } from "lucide-react";
import { useState } from "react";
import { api, type Person } from "../api.ts";
import { shownName } from "../lib/rows.ts";
import { count } from "../lib/show.ts";
import { act, attempt, forGood, set, useShown } from "../lib/store.ts";
import { Button, Empty, Field, Head, IconButton, Initial, type Item, Menu, Sheet, useAsk } from "../ui/controls.tsx";

/** Everyone Kural knows (PRD 8.5). */
export function People() {
  const people = useShown((x) => x.people);
  const [renaming, rename] = useState<Person | null>(null);
  const { ask, asked } = useAsk();
  const items = (one: Person): Item[] => {
    const name = shownName(one);
    const others = people.filter((x) => x.id !== one.id);
    return [
      { text: "What They Said", off: one.meetings === 0, do: () => set({ page: "meetings", who: one.id, query: "" }) },
      ...(one.isYou
        ? []
        : ([
            { text: "Rename…", do: () => setTimeout(() => rename(one)) },
            { text: "Same Person As", off: others.length === 0, items: others.map((x) => ({ text: shownName(x), do: () => void act(`Joined ${name} and ${shownName(x)}`, () => api.mergePeople(one.id, x.id)) })) },
          ] satisfies Item[])),
      ...(one.hasVoice || !one.isYou ? (["line"] as const) : []),
      ...(one.hasVoice
        ? [{ text: "Delete Saved Voice…", danger: true, do: () => ask({ title: `Delete the saved voice of ${name}?`, text: "Kural won't recognise them in new meetings. This can't be undone.", yes: "Delete Voice", danger: true, do: () => void forGood(() => api.deleteVoice(one.id)) }) }]
        : []),
      ...(one.isYou
        ? []
        : [
            {
              text: "Delete Person…",
              danger: true,
              do: () =>
                ask({
                  title: `Delete ${name}?`,
                  text: "Their name and saved voice are deleted. What they said stays, as “Speaker 1” and so on. This can't be undone.",
                  yes: "Delete Person",
                  danger: true,
                  do: () => void forGood(() => api.deletePerson(one.id)),
                }),
            },
          ]),
    ];
  };
  return (
    <>
      <Head title="People" detail={people.length > 0 ? String(people.length) : undefined} />
      {asked}
      {renaming && <Rename person={renaming} close={() => rename(null)} />}
      {people.length === 0 ? (
        <Empty icon={Users} title="No people yet" text="Open a meeting and choose “Who is this?” beside a speaker." />
      ) : (
        <ul className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
          {people.map((one) => (
            <li key={one.id} className="flex h-14 items-center gap-3 border-b border-hairline px-3 last:border-0">
              <Initial name={shownName(one)} size={32} />
              <div className="min-w-0 flex-1">
                <p className="truncate font-medium">{shownName(one)}</p>
                <p className="text-small text-quiet">{count(one.meetings, "meeting")}</p>
              </div>
              {one.hasVoice && (
                <span className="flex items-center gap-1.5 text-small text-quiet">
                  <AudioLines size={14} aria-hidden /> Voice saved
                </span>
              )}
              <Menu items={items(one)}>
                <IconButton icon={Ellipsis} name={`Actions for ${shownName(one)}`} />
              </Menu>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function Rename({ person, close }: { person: Person; close: () => void }) {
  const [name, setName] = useState(person.name);
  const [note, setNote] = useState(person.note ?? "");
  const save = async () => {
    if (await act(`Renamed ${shownName(person)}`, () => api.renamePerson(person.id, name.trim(), note.trim() || null))) close();
  };
  return (
    <Sheet title={`Rename ${shownName(person)}`} close={close}>
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Field label="Name" value={name} onChange={(e) => setName(e.target.value)} />
        <Field label="Note, if two people share a name" value={note} onChange={(e) => setNote(e.target.value)} />
        <div className="mt-2 flex justify-end gap-2">
          <Button look="quiet" onClick={close}>
            Cancel
          </Button>
          <Button look="main" type="submit" disabled={!name.trim()}>
            Rename
          </Button>
        </div>
      </form>
    </Sheet>
  );
}

/** Records the user's own voice for 10 seconds (PRD 7.1, step 7). */
export function VoiceSample({ off }: { off?: boolean }) {
  const me = useShown((x) => x.people.find((one) => one.isYou && one.hasVoice));
  const [listening, setListening] = useState(false);
  const record = async () => {
    setListening(true);
    await attempt(api.sampleMyVoice);
    setListening(false);
  };
  if (listening) {
    return (
      <p role="status" className="flex h-8 items-center gap-2 text-quiet">
        <span className="size-2 rounded-full bg-live" /> Listening for 10 seconds. Keep talking…
      </p>
    );
  }
  return (
    <div className="flex h-8 items-center gap-2">
      {me && <span className="text-quiet">Saved</span>}
      <Button disabled={off} onClick={() => void record()}>
        {me ? "Record Again" : "Record"}
      </Button>
      {me && (
        <Button look="quiet" disabled={off} onClick={() => void forGood(() => api.deleteVoice(me.id))}>
          Delete
        </Button>
      )}
    </div>
  );
}
