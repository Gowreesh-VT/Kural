"use client";

import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState, useSyncExternalStore } from "react";
import { demo } from "../call.ts";

const RATE = 16_000;
/** Loaded at once. The engine gives at most 30 seconds. */
const PART_MS = 20_000;

async function sound(meetingId: string, fromMs: number, lengthMs: number): Promise<Int16Array> {
  if (demo) return new Int16Array((lengthMs * RATE) / 1000);
  return new Int16Array(await invoke<ArrayBuffer>("read_sound", { meetingId, fromMs: Math.round(fromMs), lengthMs: Math.round(lengthMs) }));
}

/** Plays a meeting part by part, so that a long one starts at once. */
export class Player {
  playing = false;
  failed = false;
  positionMs = 0;
  private context: AudioContext | null = null;
  private parts: AudioBufferSourceNode[] = [];
  private tick = 0;
  private turn = 0;
  private readonly watchers = new Set<() => void>();
  private version = 0;

  readonly watch = (tell: () => void) => {
    this.watchers.add(tell);
    return () => void this.watchers.delete(tell);
  };
  readonly look = () => this.version;

  private tell() {
    this.version++;
    this.watchers.forEach((tell) => tell());
  }

  async play(meeting: { id: string; durationMs: number }, fromMs: number, toMs = meeting.durationMs) {
    this.stop();
    const turn = ++this.turn;
    this.context ??= new AudioContext();
    const context = this.context;
    [this.playing, this.failed, this.positionMs] = [true, false, fromMs];
    this.tell();
    // When the first part begins, on the context's own clock.
    let start = 0;
    const move = () => {
      if (turn !== this.turn) return;
      if (start) this.positionMs = Math.min(toMs, fromMs + Math.max(0, context.currentTime - start) * 1000);
      if (this.positionMs >= toMs) return this.stop();
      this.tick = requestAnimationFrame(move);
      this.tell();
    };
    this.tick = requestAnimationFrame(move);
    try {
      await context.resume();
      for (let at = fromMs; at < toMs; at += PART_MS) {
        const data = await sound(meeting.id, at, Math.min(PART_MS, toMs - at));
        if (turn !== this.turn) return;
        if (data.length === 0) break;
        const buffer = context.createBuffer(1, data.length, RATE);
        buffer.copyToChannel(Float32Array.from(data, (x) => x / 32_768), 0);
        const part = context.createBufferSource();
        part.buffer = buffer;
        part.connect(context.destination);
        start ||= context.currentTime + 0.05;
        part.start(Math.max(context.currentTime, start + (at - fromMs) / 1000));
        this.parts.push(part);
        // The next part is loaded while this one plays.
        while (turn === this.turn && context.currentTime < start + (at - fromMs) / 1000 + PART_MS / 2000 && at + PART_MS < toMs) {
          await new Promise((done) => setTimeout(done, 250));
        }
        if (turn !== this.turn) return;
      }
    } catch {
      if (turn !== this.turn) return;
      this.stop();
      this.failed = true;
      this.tell();
    }
  }

  stop() {
    this.turn++;
    cancelAnimationFrame(this.tick);
    this.parts.forEach((part) => part.stop());
    this.parts = [];
    if (this.playing) {
      this.playing = false;
      this.tell();
    }
  }

  move(toMs: number) {
    this.stop();
    this.positionMs = toMs;
    this.tell();
  }

  close() {
    this.stop();
    void this.context?.close();
    this.context = null;
  }
}

/** A player that lives as long as the page. */
export function usePlayer(): Player {
  const [player] = useState(() => new Player());
  useEffect(() => () => player.close(), [player]);
  return player;
}

/** Follows the player. */
export function usePlaying(player: Player) {
  useSyncExternalStore(player.watch, player.look, player.look);
  return player;
}
