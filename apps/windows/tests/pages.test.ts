import assert from "node:assert/strict";
import { test } from "node:test";
import type { Line, Person, Speaker } from "../src/api.ts";
import { shortcut } from "../src/lib/keys.ts";
import { candidates, hardlySpoke, onePerPerson, othersThan, pieces, rows, shares } from "../src/lib/rows.ts";
import { day, keys, length, names, position, size } from "../src/lib/show.ts";
import { about, add, left, measured, type Track } from "../src/lib/speed.ts";

const line = (id: string, speakerId: string, startMs: number, more: Partial<Line> = {}): Line => ({
  id, speaker: speakerId, speakerId, startMs, endMs: startMs + 1000, text: "", failed: false, overlap: false, changed: false, unclear: [], ...more,
});
const speaker = (id: string, talkedMs: number, more: Partial<Speaker> = {}): Speaker => ({
  id, name: id, label: id, personId: null, isYou: false, source: null, likeness: null, talkedMs, remembered: false, suggestions: [], ...more,
});
const person = (id: string, name: string, more: Partial<Person> = {}): Person => ({ id, name, note: null, isYou: false, meetings: 0, hasVoice: false, ...more });

test("writes times and lengths", () => {
  assert.equal(position(3_723_000), "1:02:03");
  assert.equal(position(767_900), "12:47");
  assert.equal(length(9_900), "9 s");
  assert.equal(length(48 * 60_000), "48 min");
  assert.equal(length(64 * 60_000), "1 h 4 min");
  assert.equal(size(3_190_000_000), "3.2 GB");
  assert.equal(names(["You", "Priya", "Anu", "Dev"]), "You, Priya, +2");
  assert.equal(names(["You", "Priya", "Anu"]), "You, Priya, Anu");
  assert.equal(keys("Super+Alt+M"), "Win + Alt + M");
});

test("a day starts at midnight, not 24 hours ago", () => {
  const now = new Date(2026, 11, 30, 0, 30).getTime();
  assert.equal(day(now - 60 * 60_000, now), "Yesterday");
  assert.equal(day(now - 10 * 60_000, now), "Today");
});

test("one speaker's lines stay together until someone else talks, two minutes pass or sound is lost", () => {
  const lines = [line("a", "s1", 0), line("b", "s1", 5000), line("c", "s2", 9000), line("d", "s2", 130_000), line("e", "s2", 140_000)];
  const gap = { track: "mic" as const, reason: "device", startMs: 135_000, endMs: 138_000 };
  const shown = rows(lines, [gap], []);
  assert.deepEqual(shown.map((x) => (x.kind === "gap" ? "gap" : x.lines.map((y) => y.id).join(""))), ["ab", "c", "d", "gap", "e"]);
});

test("two voices of one person read as one", () => {
  const speakers = [speaker("s1", 5000, { personId: "p" }), speaker("s2", 90_000, { personId: "p" }), speaker("s3", 20_000), speaker("s4", 2000)];
  assert.equal(rows([line("a", "s1", 0), line("b", "s2", 2000)], [], speakers).length, 1);
  const all = onePerPerson(speakers);
  assert.deepEqual(all.map((x) => [x.id, x.talkedMs]), [["s2", 95_000], ["s3", 20_000], ["s4", 2000]]);
  assert.equal(speakers[1]!.talkedMs, 90_000);
  assert.deepEqual(all.map(hardlySpoke), [false, false, true]);
});

test("menus offer each person once, and not the same person", () => {
  const all = [
    speaker("a1", 10, { personId: "a" }), speaker("a2", 50, { personId: "a" }), speaker("b1", 40, { personId: "b" }),
    speaker("b2", 5, { personId: "b" }), speaker("x", 30), speaker("you", 5, { isYou: true }),
  ];
  const ids = (id: string) => othersThan(id, all).map((x) => x.id);
  assert.deepEqual(ids("x"), ["a2", "b1", "you"]);
  assert.deepEqual(ids("a1"), ["b1", "x", "you"]);
  assert.deepEqual(ids("you"), ["a2", "b1", "x"]);
});

test("offers someone with the same name first, then similar voices", () => {
  const people = [person("you", "Priya", { isYou: true }), person("a", "Priyanka"), person("b", "Priya"), person("c", "Anu")];
  const typed = candidates(" priya ", people, ["a"], []);
  assert.deepEqual([typed.people.map((x) => x.id), typed.taken], [["b", "a"], true]);
  const empty = candidates("", people, ["c"], []);
  assert.deepEqual([empty.people.map((x) => x.id), empty.taken], [["c"], false]);
  // People from other meetings are offered only when their name is typed.
  assert.deepEqual(candidates("", people, [], ["Priya"]).people.map((x) => x.id), ["b"]);
  assert.deepEqual(candidates("an", people, [], []).people.map((x) => x.id), ["a", "c"]);
});

test("marks found text and doubtful words", () => {
  assert.deepEqual(pieces("Test the test", [1], "test"), [
    { text: "Test", found: true },
    { text: " " },
    { text: "the", unclear: true },
    { text: " " },
    { text: "test", found: true },
  ]);
  // A vowel sign isn't cut from its letter.
  assert.deepEqual(pieces("கு", [], "க"), [{ text: "கு", found: true }]);
  assert.deepEqual(pieces("", [], "x"), []);
});

test("shares out the talking", () => {
  const parts = shares([line("a", "me", 0, { endMs: 1500 }), line("b", "s", 1000, { endMs: 2000 })], new Set(["me"]), 2000, 2);
  assert.deepEqual(parts, [{ you: 1, others: 0 }, { you: 0.5, others: 1 }]);
});

test("says how long a transcript takes from what was measured", () => {
  const hour = 3_600_000;
  let track: Track = add(undefined, { at: 0, done: 0 });
  assert.equal(left(track, hour, null, 0), null);
  assert.equal(left(track, hour, 2, 0), hour / 2);
  track = add(track, { at: 60_000, done: 0.05 });
  // Three minutes of talk in one minute.
  assert.equal(Math.round(measured(track, hour)! * 100) / 100, 3);
  assert.equal(Math.round(left(track, hour, 9, 60_000)! / 60_000), 19);
  // It counts down until the next news.
  assert.equal(Math.round(left(track, hour, 9, 120_000)! / 60_000), 18);
  assert.equal(add(track, { at: 90_000, done: 0 }).first.at, 90_000);
  assert.equal(about(19 * 60_000), "About 19 min left");
  assert.equal(about(61 * 60_000), "About 1 h 1 min left");
});

test("takes only keys that aren't needed for typing", () => {
  const press = (code: string, held = "") => shortcut({ code, ctrlKey: held.includes("c"), altKey: held.includes("a"), shiftKey: held.includes("s"), metaKey: held.includes("w") });
  assert.equal(press("KeyM", "wa"), "Super+Alt+M");
  assert.equal(press("Digit1", "cs"), "Control+Shift+1");
  assert.equal(press("F9"), "F9");
  assert.equal(press("KeyM", "s"), null);
  assert.equal(press("ControlLeft", "c"), null);
});
