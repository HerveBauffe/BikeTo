// Which physical controller buttons trigger an action, and how to draw each one (ride screen hints).
import type { Button } from "./devices";
import type { Action } from "./input";

export type GlyphKind = "dpad" | "face" | "shifter" | "side";

export interface Glyph { text: string; kind: GlyphKind; title: string }

const GLYPHS: Record<Button, Glyph> = {
  up: { text: "▲", kind: "dpad", title: "D-pad up" },
  down: { text: "▼", kind: "dpad", title: "D-pad down" },
  left: { text: "◀", kind: "dpad", title: "D-pad left" },
  right: { text: "▶", kind: "dpad", title: "D-pad right" },
  a: { text: "A", kind: "face", title: "A" },
  b: { text: "B", kind: "face", title: "B" },
  y: { text: "Y", kind: "face", title: "Y" },
  z: { text: "Z", kind: "face", title: "Z" },
  shiftUp: { text: "⇡", kind: "shifter", title: "Shift up" },
  shiftDown: { text: "⇣", kind: "shifter", title: "Shift down" },
  onOff: { text: "⏻", kind: "side", title: "On/off" },
  powerUp: { text: "⚡", kind: "side", title: "Power-up" },
};

export const glyphFor = (b: Button): Glyph => GLYPHS[b];

const ORDER: Button[] = ["up", "down", "left", "right", "shiftDown", "shiftUp", "a", "b", "y", "z", "onOff", "powerUp"];

/** Buttons bound to `action` in a button table, in a stable physical order. */
export function buttonsFor(table: Partial<Record<Button, Action>>, action: Action): Button[] {
  return ORDER.filter((b) => table[b] === action);
}
