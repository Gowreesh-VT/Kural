type Share = { you: number; others: number };

/** The user's voice above the line and the others' below it. */
export function Voices({ parts, done, className }: { parts: Share[]; done?: number; className?: string }) {
  const bar = (x: number, y: number, height: number) => <rect x={x + 0.15} y={y} width={0.7} height={height} />;
  const bars = parts.map((part, i) => {
    const [up, down] = [Math.max(0.6, part.you * 9.5), Math.max(0.6, part.others * 9.5)];
    return (
      <g key={i} className={done !== undefined && i / parts.length >= done ? "fill-text/20" : "fill-kural"}>
        {bar(i, 9.7 - up, up)}
        {bar(i, 10.3, down)}
      </g>
    );
  });
  return (
    <svg viewBox={`0 0 ${parts.length} 20`} preserveAspectRatio="none" className={className} aria-hidden>
      {bars}
    </svg>
  );
}
