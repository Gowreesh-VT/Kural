/** The keys of a shortcut as the app wants them, or null while only Ctrl, Alt, Shift or Win is down. */
export function shortcut(event: Pick<KeyboardEvent, "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">): string | null {
  const key = event.code.replace(/^Key|^Digit/, "");
  if (!/^([A-Z0-9]|F\d{1,2}|Space|Arrow\w+|Home|End|PageUp|PageDown|Insert)$/.test(key)) return null;
  const held = [event.ctrlKey && "Control", event.metaKey && "Super", event.altKey && "Alt", event.shiftKey && "Shift"].filter(Boolean);
  // A letter alone, or with Shift, is needed for typing.
  const enough = held.some((x) => x !== "Shift") || /^F\d/.test(key);
  return enough ? [...held, key].join("+") : null;
}
