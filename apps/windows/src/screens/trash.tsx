"use client";

import { Trash2 } from "lucide-react";
import { api } from "../api.ts";
import { count, day, length } from "../lib/show.ts";
import { attempt, forGood } from "../lib/store.ts";
import { Button, Empty, Head, useAsk } from "../ui/controls.tsx";
import { useAnswer } from "../ui/hooks.ts";

/** Deleted meetings, kept for 30 days (BAK-7). */
export function Trash() {
  const meetings = useAnswer(api.listTrash);
  const { ask, asked } = useAsk();
  if (!meetings) return null;
  const left = (deleted: number) => Math.max(1, Math.ceil(30 - (Date.now() - deleted) / 86_400_000));
  return (
    <>
      <Head title="Trash" detail={meetings.length > 0 ? "Deleted for good after 30 days" : undefined} />
      {asked}
      {meetings.length === 0 ? (
        <Empty icon={Trash2} title="Trash is empty" text="Deleted meetings stay here for 30 days." />
      ) : (
        <ul className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
          {meetings.map((one) => (
            <li key={one.id} className="flex h-14 items-center gap-2 border-b border-hairline px-3 last:border-0">
              <div className="min-w-0 flex-1">
                <p className="truncate font-medium">{one.title}</p>
                <p className="truncate text-small text-quiet">
                  {day(one.startedAt)} · {length(one.durationMs)} · {count(left(one.deletedAt ?? 0), "day")} left
                </p>
              </div>
              <Button onClick={() => void attempt(() => api.restoreMeeting(one.id))}>Restore</Button>
              <Button
                look="danger"
                onClick={() =>
                  ask({
                    title: `Delete “${one.title}” now?`,
                    text: "The transcript and recording are deleted. This can't be undone. Backups from earlier days may still hold the transcript.",
                    yes: "Delete Now",
                    danger: true,
                    do: () => void forGood(() => api.deleteMeetingNow(one.id)),
                  })
                }
              >
                Delete Now…
              </Button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
