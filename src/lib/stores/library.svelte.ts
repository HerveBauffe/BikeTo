// The workout library: the list (Library), the filter state (kept while browsing), the workout
// shown on the "workout" screen and the one opened in the editor.
import * as api from "../library";
import type { ImportResult, WorkoutDetail, WorkoutDraft, WorkoutSummary } from "../library";
import { DEFAULT_FILTER, type Filter } from "../libraryView";
import { go } from "./router.svelte";
import { startLibraryWorkout } from "./session.svelte";

export const library = $state({
  list: [] as WorkoutSummary[],
  loaded: false,
  error: null as string | null,
  filter: { ...DEFAULT_FILTER } as Filter,
  /** The workout on the "workout" screen (id set before the detail loads). */
  currentId: null as string | null,
  current: null as WorkoutDetail | null,
  /** The workout opened in the editor; null = a new one. */
  editorId: null as string | null,
});

export async function refreshLibrary() {
  try {
    library.list = await api.list();
    library.error = null;
  } catch (e) {
    library.error = String(e);
  }
  library.loaded = true;
}

/** Replace (or add) a summary in the list. */
function upsert(s: WorkoutSummary) {
  const i = library.list.findIndex((x) => x.id === s.id);
  if (i >= 0) library.list[i] = s;
  else library.list = [...library.list, s];
  if (library.current?.summary.id === s.id) library.current = { ...library.current, summary: s, record: { ...library.current.record, favorite: s.favorite } };
}

/** Open the detail screen; the detail loads in the background. */
export async function openWorkout(id: string) {
  library.currentId = id;
  if (library.current?.summary.id !== id) library.current = null;
  go("workout");
  await loadCurrent();
}

export async function loadCurrent() {
  const id = library.currentId;
  if (!id) return;
  try {
    const d = await api.get(id);
    if (library.currentId === id) library.current = d;
  } catch (e) {
    library.current = null;
    library.error = String(e);
  }
}

export async function toggleFavorite(id: string) {
  const w = library.list.find((x) => x.id === id) ?? library.current?.summary;
  if (!w) return;
  upsert(await api.setFavorite(id, !w.favorite));
}

/** Duplicate and show the copy. */
export async function duplicateWorkout(id: string) {
  const d = await api.duplicate(id);
  upsert(d.summary);
  library.currentId = d.summary.id;
  library.current = d;
}

export async function deleteWorkout(id: string) {
  await api.remove(id);
  library.list = library.list.filter((x) => x.id !== id);
  if (library.currentId === id) {
    library.currentId = null;
    library.current = null;
  }
}

/** Delete several workouts at once (select mode), then reload the list. */
export async function deleteWorkouts(ids: string[]): Promise<number> {
  const n = await api.removeMany(ids);
  const gone = new Set(ids);
  if (library.currentId && gone.has(library.currentId)) {
    library.currentId = null;
    library.current = null;
  }
  await refreshLibrary();
  return n;
}

export const exportWorkout = (id: string) => api.exportZwo(id);

/** Read the picked files and import them all. */
export async function importFiles(files: FileList | File[]): Promise<ImportResult> {
  const read = await Promise.all([...files].map(async (f) => ({ fileName: f.name, xml: await f.text() })));
  const r = await api.importZwo(read);
  for (const s of r.imported) upsert(s);
  return r;
}

/** Open the editor on a workout, or on a new one (`null`). */
export function openEditor(id: string | null) {
  library.editorId = id;
  go("editor");
}

/** Save from the editor (create or update); the result becomes the current workout. */
export async function saveWorkout(draft: WorkoutDraft): Promise<WorkoutDetail> {
  const d = await api.save(draft);
  upsert(d.summary);
  library.currentId = d.summary.id;
  library.current = d;
  return d;
}

/** Load the workout into the ride engine and go to the ride screen. */
export const rideWorkout = (id: string) => startLibraryWorkout(id);
