"use client";

import { BookA, Ellipsis, Plus, Search } from "lucide-react";
import { useState } from "react";
import { api, type Term } from "../api.ts";
import { act } from "../lib/store.ts";
import { Button, Empty, Field, Head, IconButton, Menu, SearchField, Sheet } from "../ui/controls.tsx";
import { useAnswer } from "../ui/hooks.ts";

/** Names and terms that Kural should write correctly (PRD 9.9). */
export function Dictionary() {
  const terms = useAnswer(api.listTerms);
  const [find, setFind] = useState("");
  /** `null` is a new word. */
  const [editing, edit] = useState<Term | null | undefined>();
  if (!terms) return null;
  const text = find.trim().toLocaleLowerCase();
  const shown = terms.filter((x) => [x.term, ...x.misheard].some((one) => one.toLocaleLowerCase().includes(text)));
  return (
    <>
      <Head title="Dictionary" detail={terms.length > 0 ? String(terms.length) : undefined}>
        {terms.length > 5 && <SearchField label="Find a word" value={find} change={setFind} className="w-50" />}
        <Button onClick={() => edit(null)}>
          <Plus size={15} strokeWidth={2} aria-hidden /> Add Word
        </Button>
      </Head>
      {editing !== undefined && <Edit term={editing} close={() => edit(undefined)} />}
      {terms.length === 0 ? (
        <Empty icon={BookA} title="No words yet" text="Add names, projects and terms that Kural gets wrong." />
      ) : shown.length === 0 ? (
        <Empty icon={Search} title="Nothing found" text={`No word matches “${find}”.`} />
      ) : (
        <ul className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
          {shown.map((one) => (
            <li key={one.id} className="flex min-h-14 items-center gap-3 border-b border-hairline px-3 py-2 last:border-0">
              <div className="min-w-0 flex-1">
                <p className="font-medium">{one.term}</p>
                {one.misheard.length > 0 && <p className="text-small text-quiet">Often heard as {one.misheard.join(", ")}</p>}
              </div>
              {one.learned && (
                <span className="text-small text-quiet" title="Kural learned this from an edit you made">
                  Learned
                </span>
              )}
              <Menu
                items={[
                  { text: "Edit…", do: () => setTimeout(() => edit(one)) },
                  { text: "Delete", danger: true, do: () => void act(`Deleted “${one.term}”`, () => api.deleteTerm(one.id)) },
                ]}
              >
                <IconButton icon={Ellipsis} name={`Actions for ${one.term}`} />
              </Menu>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function Edit({ term, close }: { term: Term | null; close: () => void }) {
  const [text, setText] = useState(term?.term ?? "");
  const [misheard, setMisheard] = useState(term?.misheard.join(", ") ?? "");
  const save = async () => {
    const others = misheard.split(",").map((x) => x.trim()).filter(Boolean);
    if (await act(`Saved “${text.trim()}”`, () => api.saveTerm(term?.id ?? null, text.trim(), others))) close();
  };
  return (
    <Sheet title={term ? "Edit Word" : "Add a Word"} close={close}>
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Field label="Correct spelling" value={text} onChange={(e) => setText(e.target.value)} />
        <Field label="Often misheard as (optional)" value={misheard} onChange={(e) => setMisheard(e.target.value)} />
        <p className="text-small text-quiet">Separate them with commas. Use the Tamil letters if Kural writes it in Tamil. Past meetings are corrected too, except for lines you edited.</p>
        <div className="mt-2 flex justify-end gap-2">
          <Button look="quiet" onClick={close}>
            Cancel
          </Button>
          <Button look="main" type="submit" disabled={!text.trim()}>
            Save
          </Button>
        </div>
      </form>
    </Sheet>
  );
}
