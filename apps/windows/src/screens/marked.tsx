import { pieces } from "../lib/rows.ts";

/** A line with the text being looked for in yellow, and doubtful words in grey. */
export function Marked({ text, find, unclear = [] }: { text: string; find?: string; unclear?: number[] }) {
  return pieces(text, unclear, find).map((piece, i) => {
    const look = piece.unclear ? "text-quiet underline decoration-dotted decoration-from-font underline-offset-4" : undefined;
    if (piece.found) {
      return (
        <mark key={i} className="rounded-xs bg-found text-inherit">
          {piece.text}
        </mark>
      );
    }
    return (
      <span key={i} className={look} title={piece.unclear ? "Kural isn't sure of this word" : undefined}>
        {piece.text}
      </span>
    );
  });
}
