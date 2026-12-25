// The last change made to the week: its message, the days it altered, and Undo, until the next
// change or until the app closes.
import type { Day, GoalProgress } from "../analytics";
import type { Calendar, Today } from "../plan";
import { changeText, weekApply, weekUndo, type ChangedDay, type WeekChange } from "../week";

export const lastChange = $state<{ text: string | null; changed: ChangedDay[]; undo: boolean }>({ text: null, changed: [], undo: false });

/** What Today showed last, shown again at once while it refreshes. */
export const shown: { data: Today | null; cal: Calendar | null; goals: GoalProgress[] | null } = { data: null, cal: null, goals: null };

export function clearChange() {
  Object.assign(lastChange, { text: null, changed: [], undo: false });
}

/** Make a change and offer its Undo. `from`: the day of the session it is about. */
export async function makeChange(change: WeekChange, from?: Day) {
  const r = await weekApply(change);
  Object.assign(lastChange, { text: changeText(change, r.changed, from), changed: r.changed, undo: true });
}

export async function undoChange() {
  try {
    await weekUndo();
    Object.assign(lastChange, { text: "Back as it was.", changed: [], undo: false });
  } catch (e) {
    Object.assign(lastChange, { text: String(e), changed: [], undo: false });
  }
}
