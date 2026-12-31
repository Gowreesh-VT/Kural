import type { Gap, Line, Person, Speaker } from "../api.ts";

/** What a transcript shows, in order: one speaker's lines together, or a stretch that was lost. */
export type Row = { kind: "turn"; id: string; startMs: number; lines: Line[] } | { kind: "gap"; id: string; gap: Gap };

export function rows(lines: Line[], gaps: Gap[], speakers: Speaker[]): Row[] {
  // Two voices the user gave the same person read as one.
  const people = new Map(speakers.map((x) => [x.id, x.personId ?? x.id]));
  const who = (line: Line) => people.get(line.speakerId) ?? line.speakerId + line.speaker;
  const out: Row[] = [];
  const waiting = [...gaps];
  let turn: Line[] = [];
  const close = () => {
    if (turn[0]) out.push({ kind: "turn", id: turn[0].id, startMs: turn[0].startMs, lines: turn });
    turn = [];
  };
  const lost = (gap: Gap) => out.push({ kind: "gap", id: `gap-${gap.track}-${gap.startMs}`, gap });
  for (const line of lines) {
    while (waiting[0] && waiting[0].startMs <= line.startMs) {
      close();
      lost(waiting.shift()!);
    }
    // A new heading at least every two minutes, so there is always a time in sight.
    if (turn[0] && (who(turn[0]) !== who(line) || line.startMs - turn[0].startMs > 120_000)) close();
    turn.push(line);
  }
  close();
  waiting.forEach(lost);
  return out;
}

/** Too little to ask who it was (NAM-15). The engine counts in the same way. */
export const hardlySpoke = (x: Speaker) => !x.personId && !x.isYou && x.talkedMs < 10_000;

/**
 * Kural may hear one person as several voices. Once they have the same name they are one here, with
 * all their time. The most talkative person comes first.
 */
export function onePerPerson(speakers: Speaker[]): Speaker[] {
  const people: Speaker[] = [];
  for (const one of speakers.toSorted((a, b) => b.talkedMs - a.talkedMs)) {
    const known = people.find((x) => (x.isYou && one.isYou) || (x.personId !== null && x.personId === one.personId));
    if (known) known.talkedMs += one.talkedMs;
    else people.push({ ...one });
  }
  return people.sort((a, b) => b.talkedMs - a.talkedMs);
}

/** Everyone but this speaker, each person once, to choose from in a menu. */
export function othersThan(id: string, speakers: Speaker[]): Speaker[] {
  const me = speakers.find((x) => x.id === id);
  return onePerPerson(speakers).filter((x) => x.id !== id && !(x.isYou && me?.isYou) && (x.personId === null || x.personId !== me?.personId));
}

export const shownName = (x: Person) => (x.isYou ? "You" : x.note ? `${x.name} (${x.note})` : x.name);

const plain = (text: string) => text.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLocaleLowerCase();

/**
 * The people to offer for a typed name. Someone with exactly this name comes first (NAM-11). Before
 * that, only those already in this meeting, whose names are in `named`, or with a similar voice.
 */
export function candidates(typed: string, people: Person[], similar: string[], named: string[]) {
  const name = plain(typed.trim().split(/\s+/).join(" "));
  const here = (x: Person) => named.includes(shownName(x)) || similar.includes(x.id);
  const known = people.filter((x) => !x.isYou && (name ? plain(x.name).includes(name) : here(x)));
  const rank = (x: Person) => {
    if (name && plain(x.name) === name) return -1;
    const place = similar.indexOf(x.id);
    return place < 0 ? similar.length : place;
  };
  const sorted = known.toSorted((a, b) => rank(a) - rank(b));
  return { people: sorted, taken: name !== "" && known.some((x) => plain(x.name) === name) };
}

/** Who talked in each of the equal parts of a meeting, from 0 to 1. */
export function shares(lines: Line[], you: Set<string>, lengthMs: number, parts: number) {
  const out = Array.from({ length: parts }, () => ({ you: 0, others: 0 }));
  const each = lengthMs / parts;
  if (!(each > 0)) return out;
  for (const line of lines) {
    const side = you.has(line.speakerId) ? "you" : "others";
    for (let i = Math.floor(Math.max(0, line.startMs) / each); i < parts && i * each < line.endMs; i++) {
      const share = (Math.min(line.endMs, (i + 1) * each) - Math.max(line.startMs, i * each)) / each;
      out[i]![side] = Math.min(1, out[i]![side] + share);
    }
  }
  return out;
}

export type Piece = { text: string; found?: boolean; unclear?: boolean };

/** Cuts a line where its look changes: words the model wasn't sure of, and text being looked for. */
export function pieces(text: string, unclear: number[], find = ""): Piece[] {
  const doubt = new Set(unclear);
  const words = [...text.matchAll(/\S+/g)].map((x, i) => [x.index, x.index + x[0].length, doubt.has(i)] as const);
  const found: [number, number][] = [];
  const [all, wanted] = [text.toLowerCase(), find.toLowerCase()];
  // A few letters change length in small letters. Then nothing is marked, rather than the wrong part.
  for (let at = 0; wanted && all.length === text.length && (at = all.indexOf(wanted, at)) >= 0; ) {
    let end = at + wanted.length;
    // Tamil vowel signs belong to the letter before them.
    while (/^\p{M}/u.test(text.slice(end))) end++;
    found.push([at, end]);
    at = end;
  }
  const cuts = [...new Set([0, text.length, ...found.flat(), ...words.filter((x) => x[2]).flatMap((x) => [x[0], x[1]])])];
  cuts.sort((a, b) => a - b);
  return cuts.slice(1).map((end, i) => {
    const start = cuts[i]!;
    const inside = ([from, to]: readonly [number, number, ...unknown[]]) => start >= from && end <= to;
    const piece: Piece = { text: text.slice(start, end) };
    if (found.some(inside)) piece.found = true;
    if (words.some((x) => x[2] && inside(x))) piece.unclear = true;
    return piece;
  });
}
