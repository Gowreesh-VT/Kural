import { invoke } from "@tauri-apps/api/core";

/** In a browser there is no engine, so the pages show made-up meetings while they are being designed. */
export const demo = process.env.NODE_ENV === "development" && typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window);

/** Asks Kural's own code. A problem is thrown as text that can be shown as it is. */
export async function call<T>(command: string, values?: Record<string, unknown>): Promise<T> {
  if (process.env.NODE_ENV === "development" && demo) {
    return (await import("./demo")).answer(command, values ?? {}) as T;
  }
  return invoke<T>(command, values);
}
