<script lang="ts">
  // Settings: the sections on the left, the chosen one on the right. You (FTP with its power zones, weight,
  // birth year, heart rate with the draggable HR zone bar, threshold history), Devices (pairing), Training
  // profile (D-32), Goals, Ride (with the controller remap), Connections (Garmin, WebDAV sync) and More.
  // Everything saves on change; the thresholds and the zones wait for Save. The controller is not used here (D-36).
  import { onMount, tick } from "svelte";
  import { getVersion } from "@tauri-apps/api/app";
  import { commitNumber } from "../lib/rider";
  import Dialog from "../lib/Dialog.svelte";
  import HrZoneBar from "../lib/HrZoneBar.svelte";
  import ZoneBar from "../lib/ZoneBar.svelte";
  import InfoTip from "../lib/InfoTip.svelte";
  import Icon, { type IconName } from "../lib/Icon.svelte";
  import ValueRow from "../lib/ValueRow.svelte";
  import Disclosure from "../lib/Disclosure.svelte";
  import GarminGear from "../lib/GarminGear.svelte";
  import DevicePairing from "../lib/DevicePairing.svelte";
  import ThresholdHistory from "../lib/ThresholdHistory.svelte";
  import {
    METRICS, biggest, fieldProblem, listThresholds, previewThreshold, reanalysisText, requestCounter, type Metric, type Threshold,
  } from "../lib/thresholds";
  import { dayOf } from "../lib/analytics";
  import Toggle from "../lib/Toggle.svelte";
  import Segmented from "../lib/Segmented.svelte";
  import ButtonMap from "../lib/ButtonMap.svelte";
  import TrainingFields from "../lib/TrainingFields.svelte";
  import { profileHeadline } from "../lib/training";
  import {
    garminConnectInline, garminConnectWindow, garminDisconnect, garminOptionsSet, historyLine, historyProgress, importLabel, pendingLogin, pullHint,
    shouldSyncAtStart, statusLine, syncLine, type GarminStatus,
  } from "../lib/garmin";
  import { garmin, importHistory, notifySynced, onGarminSynced, refreshGarmin, riding, setGarminStatus } from "../lib/stores/garmin.svelte";
  import {
    DEFAULT_FOLDER, backupExport, backupRestore, cleanDeviceName, garminTakeOver, progressPct, restoreSummary,
    statusLine as davStatusLine, syncConfigure, syncDeviceNameSet, syncDisconnect, syncLine as davSyncLine,
  } from "../lib/sync";
  import { refreshSync, setSyncStatus, sync, syncAll } from "../lib/stores/sync.svelte";
  import { backTo, router, setLeaveGuard } from "../lib/stores/router.svelte";
  import { SWEET_SPOT } from "../lib/chart";
  import {
    settings, saveRider, refreshRider, savePreferences, saveButtonTable, saveTheme, saveTraining, saveGoals, initSettings,
  } from "../lib/stores/settings.svelte";
  import { refreshLibrary } from "../lib/stores/library.svelte";
  import { refreshGear } from "../lib/stores/gear.svelte";
  import { kmFrom, kmIn } from "../lib/dashboardView";
  import {
    powerZones, storageInfo, wPerKg, defaultTable, distanceUnit, pendingCount, remapProblem, withBinding,
    type Difficulty, type Preferences, type StorageInfo, type Units,
  } from "../lib/settings";
  import type { Action } from "../lib/input";
  import type { Button } from "../lib/devices";
  import type { ButtonTable } from "../lib/settings";

  const thisYear = new Date().getFullYear();
  /** A section or card to open: "garmin", "sync" (Today's sign-in notice), "devices" (Today's "Connect devices"), "goals"… */
  const toSection = router.anchor;
  type Section = "you" | "devices" | "training" | "goals" | "ride" | "connections" | "more";
  const NAMES: Record<Section, string> = {
    you: "You", devices: "Devices", training: "Training", goals: "Goals", ride: "Ride", connections: "Connections", more: "More",
  };
  const sectionOf = (a: string | null): Section =>
    a === "garmin" || a === "sync" ? "connections" : a && a in NAMES ? (a as Section) : "you";
  let section = $state<Section>(sectionOf(toSection));
  function show(s: Section) {
    section = s;
    void tick().then(() => window.scrollTo(0, 0));
  }

  // Rider fields: edited locally. Weight, resting HR and birth year are stored on change; FTP, max HR
  // and LTHR are dated history entries, so a change waits for Save (with the re-analysis count).
  let ftp = $state<number | null>(settings.ftpW);
  let weight = $state<number | null>(settings.weightKg);
  let maxHr = $state<number | null>(settings.maxHr);
  let restHr = $state<number | null>(settings.restingHr);
  let birth = $state<number | null>(settings.birthYear);
  let lthr = $state<number | null>(settings.lthrBpm);
  let softRpm = $state<number | null>(settings.prefs.softStartRpm);
  let step = $state<number | null>(settings.prefs.intensityStepPct);

  // Pick up the database values once they arrive (init runs at startup).
  let synced = false;
  $effect(() => {
    if (!settings.loaded || synced) return;
    synced = true;
    ftp = settings.ftpW;
    weight = settings.weightKg;
    maxHr = settings.maxHr;
    restHr = settings.restingHr;
    birth = settings.birthYear;
    lthr = settings.lthrBpm;
    goalsFromStore();
    softRpm = settings.prefs.softStartRpm;
    step = settings.prefs.intensityStepPct;
    drafts = { ...settings.buttons };
  });

  let status = $state<{ text: string; bad?: boolean } | null>(null);
  let statusTimer: ReturnType<typeof setTimeout> | undefined;
  function flash(text: string, bad = false) {
    status = { text, bad };
    clearTimeout(statusTimer);
    statusTimer = setTimeout(() => (status = null), bad ? 6000 : 2500);
  }
  async function saving(f: () => Promise<unknown>, note = "Saved") {
    try {
      await f();
      flash(note);
    } catch (e) {
      flash(`Not saved: ${e}`, true);
    }
  }

  const isNum = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
  const age = $derived(settings.birthYear ? thisYear - settings.birthYear : null);
  /** LTHR used when the field is empty (D-33): 90 % of max HR (stored, else estimated from age). */
  const lthrDefault = $derived(
    settings.maxHr ? Math.round(settings.maxHr * 0.9) : age ? Math.round((208 - 0.7 * age) * 0.9) : null,
  );

  /**
   * An optional number field: empty → null; a complete value inside `[lo, hi]` is kept; anything
   * else (a partial "1" on the way to "190") reverts to the stored value and says why.
   * Stepping up from empty lands on `lo`: use `start` instead.
   */
  function optionalField(v: number | null, prev: number | null, lo: number, hi: number, start: number, label: string): number | null {
    if (!isNum(v)) return null;
    if (prev == null && v === lo) return start;
    if (v < lo || v > hi || !Number.isInteger(v)) {
      flash(`${label} must be a whole number from ${lo} to ${hi}.`, true);
      return prev;
    }
    return v;
  }

  /** Weight, resting HR and birth year: stored on change. The thresholds keep their stored value (they wait for Save). */
  function commitRider() {
    const r = {
      ftpW: settings.ftpW,
      weightKg: Math.round(commitNumber(weight, settings.weightKg, 30, 200) * 10) / 10,
      maxHr: settings.maxHr,
      restingHr: optionalField(restHr, settings.restingHr, 30, 250, 60, "Resting heart rate"),
      birthYear: optionalField(birth, settings.birthYear, 1920, thisYear - 5, thisYear - 40, "Birth year"),
      lthrBpm: settings.lthrBpm,
    };
    weight = r.weightKg;
    restHr = r.restingHr;
    birth = r.birthYear;
    if (r.maxHr != null && r.restingHr != null && r.restingHr >= r.maxHr) {
      restHr = settings.restingHr;
      flash("Resting HR must be below max HR.", true);
      return;
    }
    void saveRiderFields(r);
  }

  /** Dated history (D-50): FTP, max HR and LTHR changes apply from `fromDay`. */
  let history = $state<Threshold[]>([]);
  let fromDay = $state(dayOf());
  const loadHistory = () => listThresholds().then((h) => (history = h)).catch(() => {});

  /** After a history change: the rider shows the value of today. */
  async function historyChanged(note: string) {
    await Promise.all([refreshRider(), loadHistory()]);
    pullRider();
    flash(note);
  }

  function pullRider() {
    ftp = settings.ftpW;
    maxHr = settings.maxHr;
    lthr = settings.lthrBpm;
  }

  // The stored thresholds moved (a Garmin entry, a history edit, a re-analysis): show them.
  let seenThresholds = "";
  $effect(() => {
    const k = `${settings.ftpW}|${settings.maxHr}|${settings.lthrBpm}`;
    if (k === seenThresholds) return;
    seenThresholds = k;
    pullRider();
  });

  type Thr = { ftpW: number; weightKg: number; maxHr: number | null; restingHr: number | null; birthYear: number | null; lthrBpm: number | null };

  async function saveRiderFields(r: Thr, from: string | null = null, note = "Saved") {
    try {
      await saveRider(r, from ? { from } : {});
      await loadHistory();
      pullRider();
      flash(note);
    } catch (e) {
      pullRider();
      flash(`Not saved: ${e}`, true);
    }
  }

  // ---- FTP, max HR, LTHR: a changed value waits for Save, with what it re-analyses ----
  const thrStored = (m: Metric): number | null => (m === "ftp" ? settings.ftpW : m === "maxHr" ? settings.maxHr : settings.lthrBpm);
  const thrDraft = (m: Metric): number | null => (m === "ftp" ? ftp : m === "maxHr" ? maxHr : lthr);
  const setThr = (m: Metric, v: number | null) => {
    if (m === "ftp") ftp = v ?? settings.ftpW;
    else if (m === "maxHr") maxHr = v;
    else lthr = v;
  };
  /** Where stepping up from an empty field lands (instead of the range's minimum). */
  const thrStart = (m: Metric) => (m === "maxHr" ? (age ? 220 - age : 185) : m === "lthr" ? (lthrDefault ?? 160) : 200);
  /** Max HR the LTHR draft is checked against: a valid max HR draft, else the stored one. */
  const maxForCheck = () => (isNum(maxHr) && !fieldProblem("maxHr", maxHr) ? Math.round(maxHr) : settings.maxHr);

  /** A threshold field lost its value (change event): keep it when complete and valid, else revert and say why. */
  function checkThr(m: Metric) {
    let v = thrDraft(m);
    const stored = thrStored(m);
    if (!isNum(v)) {
      if (stored != null) {
        flash(m === "ftp" ? "Enter an FTP in watts." : "To clear it, delete its entry in the history.", true);
        setThr(m, stored);
      }
      return;
    }
    if (stored == null && v === METRICS[m].min) {
      v = thrStart(m);
      setThr(m, v);
    }
    const problem = fieldProblem(m, v, m === "lthr" ? maxForCheck() : null);
    if (problem) {
      flash(problem, true);
      setThr(m, stored);
    } else if (m === "maxHr" && isNum(lthr) && lthr >= v) {
      flash("Max heart rate must stay above the threshold heart rate.", true);
      setThr(m, stored);
    }
  }

  /** The changed, valid threshold fields. */
  const pendingThr = $derived.by(() => {
    const out: [Metric, number][] = [];
    for (const m of ["ftp", "maxHr", "lthr"] as const) {
      const v = thrDraft(m);
      if (isNum(v) && Math.round(v) !== thrStored(m) && !fieldProblem(m, v, m === "lthr" ? maxForCheck() : null)) out.push([m, Math.round(v)]);
    }
    return out;
  });
  const fromProblem = $derived(!/^\d{4}-\d{2}-\d{2}$/.test(fromDay) ? "Pick a date." : fromDay > dayOf() ? "The date can't be in the future." : null);

  // A new pending change starts from today, whatever day the page was opened (it may be stale past midnight).
  let wasPending = false;
  $effect(() => {
    const pending = pendingThr.length > 0;
    if (pending && !wasPending) fromDay = dayOf();
    wasPending = pending;
  });

  let thrPreview = $state("");
  let thrSaving = $state(false);
  const thrCounter = requestCounter();
  $effect(() => {
    const list = pendingThr;
    const day = fromDay;
    const n = thrCounter.next();
    if (!list.length || fromProblem) {
      thrPreview = "";
      return;
    }
    Promise.all(list.map(([m, v]) => previewThreshold(m, v, day).catch(() => null))).then((ps) => {
      if (!thrCounter.isLatest(n)) return;
      const p = biggest(ps.filter((x) => x != null));
      thrPreview = p ? reanalysisText(p) : "";
    });
  });

  async function saveThr() {
    if (!pendingThr.length || fromProblem || thrSaving) return;
    thrSaving = true;
    const note = thrPreview ? `Saved, ${thrPreview.charAt(0).toLowerCase()}${thrPreview.slice(1)}` : "Saved, applies from the next ride";
    const first = pendingThr[0][0];
    const draft = (m: Metric, fallback: number | null) => pendingThr.find(([k]) => k === m)?.[1] ?? fallback;
    await saveRiderFields(
      {
        ftpW: draft("ftp", settings.ftpW) as number, weightKg: settings.weightKg, maxHr: draft("maxHr", settings.maxHr),
        restingHr: settings.restingHr, birthYear: settings.birthYear, lthrBpm: draft("lthr", settings.lthrBpm),
      },
      fromDay,
      note,
    );
    fromDay = dayOf();
    thrSaving = false;
    await tick();
    document.querySelector<HTMLElement>(`[data-thr="${first}"]`)?.focus();
  }

  async function cancelThr() {
    pullRider();
    fromDay = dayOf();
    await tick();
    document.querySelector<HTMLElement>("[data-thr]")?.focus();
  }

  /** Enter in a threshold field: check it, then save when something is pending. */
  function thrKey(e: KeyboardEvent, m: Metric) {
    if (e.key !== "Enter") return;
    checkThr(m);
    if (pendingThr.length) void saveThr();
  }

  // Weekly goals (D-33): distance in the user's unit, hours, TSS; empty = no goal.
  let goalDist = $state<number | null>(null);
  let goalHours = $state<number | null>(null);
  let goalTss = $state<number | null>(null);
  const units = $derived(settings.prefs.units);
  function goalsFromStore() {
    const g = settings.goals;
    goalDist = g?.weeklyDistanceKm != null ? Math.round(kmIn(g.weeklyDistanceKm, settings.prefs.units)) : null;
    goalHours = g?.weeklyHours ?? null;
    goalTss = g?.weeklyTss ?? null;
  }
  // Units changed: show the distance goal in the new unit.
  let goalUnits = settings.prefs.units;
  $effect(() => {
    if (units === goalUnits) return;
    goalUnits = units;
    goalsFromStore();
  });
  /** Optional goal: empty or ≤ 0 → null; stepping up from empty lands on `start`. */
  function goalValue(v: number | null, prev: number | null, step: number, hi: number, start: number, digits = 0): number | null {
    if (!isNum(v) || v <= 0) return null;
    if (prev == null && v <= step) return start;
    const f = 10 ** digits;
    return Math.round(Math.min(hi, v) * f) / f;
  }
  function commitGoals() {
    const g = settings.goals;
    const prevDist = g?.weeklyDistanceKm != null ? Math.round(kmIn(g.weeklyDistanceKm, units)) : null;
    goalDist = goalValue(goalDist, prevDist, 10, 5000, units === "mi" ? 100 : 150);
    goalHours = goalValue(goalHours, g?.weeklyHours ?? null, 0.5, 60, settings.training.weeklyHours, 1);
    goalTss = goalValue(goalTss, g?.weeklyTss ?? null, 25, 3000, 400);
    saving(() => saveGoals({
      weeklyDistanceKm: goalDist == null ? null : Math.round(kmFrom(goalDist, units) * 10) / 10,
      weeklyHours: goalHours,
      weeklyTss: goalTss,
    }), "Saved, shown in Progress");
  }

  const pref = (patch: Partial<Preferences>) => saving(() => savePreferences(patch), "Saved, applies from the next ride");
  function commitSoftRpm() {
    const v = Math.round(clamp(isNum(softRpm) ? softRpm : 50, 30, 90));
    softRpm = v;
    pref({ softStartRpm: v });
  }
  function commitStep() {
    const v = Math.round(clamp(isNum(step) ? step : 5, 1, 10));
    step = v;
    saving(() => savePreferences({ intensityStepPct: v }));
  }

  const zones = $derived(powerZones(settings.ftpW, settings.zoneLimits));
  /** Upper watts of Z1–Z5: the boundaries of the read-only power bar. */
  const powerBounds = $derived(zones.slice(0, -1).map((z) => z.hi ?? 0));
  const powerDomain = $derived({ lo: Math.round((powerBounds[0] ?? 0) * 0.55), hi: Math.round((powerBounds.at(-1) || 1) * 1.2) });

  // Controller buttons during a ride (D-36): collapsed by default, a draft saved in one go.
  // A draft that would leave the ride menu unreachable is refused and kept for fixing.
  let mapOpen = $state(false);
  let historyOpen = $state(false);
  let drafts = $state<ButtonTable>({ ...settings.buttons });
  let remapError = $state<string | null>(null);
  const pending = $derived(pendingCount(settings.buttons, drafts));
  /** Buttons that differ from the defaults, shown on the collapsed row. */
  const fromDefault = $derived(pendingCount(defaultTable(), drafts));
  const draftIsDefault = $derived(fromDefault === 0);
  const mapSummary = $derived(
    pending ? `${pending} unsaved change${pending > 1 ? "s" : ""}` : fromDefault ? `${fromDefault} change${fromDefault > 1 ? "s" : ""} from default` : "Default buttons",
  );

  function setDraft(b: Button, a: Action | null) {
    drafts = withBinding(drafts, b, a);
    remapError = null;
  }
  function resetDraft() {
    drafts = defaultTable();
    remapError = null;
  }
  function discardDraft() {
    drafts = { ...settings.buttons };
    remapError = null;
  }
  async function saveDraft(): Promise<boolean> {
    const problem = remapProblem(drafts);
    if (problem) {
      remapError = problem;
      mapOpen = true;
      return false;
    }
    try {
      await saveButtonTable(drafts);
      drafts = { ...settings.buttons };
      remapError = null;
      flash("Buttons saved");
      return true;
    } catch (e) {
      remapError = `Not saved: ${e instanceof Error ? e.message : e}`;
      mapOpen = true;
      return false;
    }
  }

  // Leaving Settings with unsaved button changes asks first (Escape = keep editing).
  let leaving = $state<(() => void) | null>(null);
  function askLeave(proceed: () => void) {
    leaving = proceed;
  }
  function closeLeave() {
    leaving = null;
  }
  function stay() {
    closeLeave();
    section = "ride";
    mapOpen = true;
  }
  function leaveDiscarding() {
    const go = leaving;
    discardDraft();
    closeLeave();
    go?.();
  }
  async function leaveSaving() {
    const go = leaving;
    if (await saveDraft()) {
      closeLeave();
      go?.();
    } else stay();
  }

  function setTheme(t: "dark" | "light") {
    settings.theme = t;
    saveTheme();
  }

  // ---- Garmin (D-42) ----
  /** Android signs in inside the app (the view goes to Garmin and comes back); desktop opens a window. */
  const mobile = /Android/i.test(navigator.userAgent);
  const gs = $derived(garmin.status);
  let gBusy = $state("");
  let gError = $state("");
  let confirmDisconnect = $state(false);
  /** Clock for the "Last sync 12 min ago" line. */
  let now = $state(Date.now());

  async function gRun(label: string, f: () => Promise<unknown>) {
    if (gBusy) return;
    gBusy = label;
    gError = "";
    try {
      await f();
    } catch (e) {
      gError = String(e);
    } finally {
      gBusy = "";
    }
  }

  /** Signed in: store the status and run the first sync (or the one that was due). */
  function connected(s: GarminStatus) {
    setGarminStatus(s);
    if (shouldSyncAtStart(s, riding())) void syncAll("always");
  }

  const signInWindow = () => gRun("Signing in…", async () => connected(await garminConnectWindow()));
  const signInInline = () => gRun("Opening Garmin…", garminConnectInline);
  const syncNow = () => gRun("", async () => {
    await syncAll("always", { quiet: false });
    now = Date.now();
  });
  const setGarminOption = (patch: Partial<{ pushCalendar: boolean }>) => gRun("", async () => {
    if (!gs) return;
    setGarminStatus(await garminOptionsSet({ pushCalendar: gs.pushCalendar, ...patch }));
  });
  /** The full history import asks first. */
  let confirmImport = $state(false);
  const importBar = $derived(historyProgress(garmin.importProgress));
  function startImport() {
    confirmImport = false;
    void importHistory();
  }
  function disconnect() {
    if (!confirmDisconnect) {
      confirmDisconnect = true;
      return;
    }
    confirmDisconnect = false;
    void gRun("Disconnecting…", async () => setGarminStatus(await garminDisconnect()));
  }
  /** Another device runs Garmin sync (D-45): take it over (second press confirms), then sync. */
  let confirmTakeOver = $state(false);
  function takeOver() {
    if (!confirmTakeOver) {
      confirmTakeOver = true;
      return;
    }
    confirmTakeOver = false;
    void gRun("Switching…", async () => {
      setGarminStatus(await garminTakeOver());
      void syncAll("always");
    });
  }

  // ---- Sync (WebDAV, D-45) ----
  const ss = $derived(sync.status);
  let sBusy = $state("");
  let sError = $state("");
  let fUrl = $state("");
  let fUser = $state("");
  let fPassword = $state("");
  let fFolder = $state(DEFAULT_FOLDER);
  /** Configured, but the rider asked to re-enter the password ("Wrong password, Reconnect"). */
  let reconnecting = $state(false);
  let confirmSyncOff = $state(false);
  let renaming = $state(false);
  let newName = $state("");
  const showForm = $derived(!ss?.configured || reconnecting);

  async function sRun(label: string, f: () => Promise<unknown>) {
    if (sBusy) return;
    sBusy = label;
    sError = "";
    try {
      await f();
    } catch (e) {
      sError = String(e);
    } finally {
      sBusy = "";
    }
  }
  const canConnect = $derived(!!fUrl.trim() && !!fUser.trim() && !!fPassword && !sBusy);
  const connectSync = () => sRun("Connecting…", async () => {
    setSyncStatus(await syncConfigure({
      url: fUrl.trim(), user: fUser.trim(), password: fPassword, folder: fFolder.trim() || DEFAULT_FOLDER,
    }));
    fPassword = "";
    reconnecting = false;
    void syncAll("never");
  });
  function startReconnect() {
    fUrl = ss?.url ?? "";
    fUser = ss?.user ?? "";
    fFolder = ss?.folder ?? DEFAULT_FOLDER;
    fPassword = "";
    sError = "";
    reconnecting = true;
  }
  const syncNowDav = () => sRun("", async () => {
    await syncAll("never", { quiet: false });
    now = Date.now();
  });
  function disconnectSync() {
    if (!confirmSyncOff) {
      confirmSyncOff = true;
      return;
    }
    confirmSyncOff = false;
    void sRun("Disconnecting…", async () => {
      setSyncStatus(await syncDisconnect());
      reconnecting = false;
    });
  }
  function startRename() {
    newName = ss?.deviceName ?? "";
    renaming = true;
  }
  const validName = $derived(cleanDeviceName(newName));
  const saveName = () => sRun("", async () => {
    if (!validName) return;
    setSyncStatus(await syncDeviceNameSet(validName));
    renaming = false;
    void refreshGarmin(); // the Garmin owner name may have changed
  });

  // ---- Backup (D-45) ----
  let bBusy = $state("");
  let bLine = $state<{ text: string; bad?: boolean } | null>(null);
  async function bRun(label: string, f: () => Promise<string | null>) {
    if (bBusy) return;
    bBusy = label;
    try {
      const text = await f();
      if (text) bLine = { text };
    } catch (e) {
      bLine = { text: String(e), bad: true };
    } finally {
      bBusy = "";
    }
  }
  const saveBackup = () => bRun("Saving…", async () => {
    const where = await backupExport();
    return where ? `Backup saved: ${where}` : null;
  });
  const restoreBackup = () => bRun("Restoring…", async () => {
    const r = await backupRestore();
    if (!r) return null;
    if (r.applied || r.merged || r.fit) {
      void initSettings().catch(() => {});
      void refreshLibrary();
      void refreshGear(true);
      notifySynced(null);
    }
    return restoreSummary(r);
  });

  let version = $state("");
  let info = $state<StorageInfo | null>(null);
  onMount(() => {
    void loadHistory();
    router.anchor = null;
    if (toSection) void tick().then(() => document.getElementById(toSection)?.scrollIntoView({ block: "start" }));
    void refreshSync();
    // Back from the in-app sign-in: finish it here and show its result.
    if (pendingLogin.promise) {
      const p = pendingLogin.promise;
      pendingLogin.promise = null;
      void gRun("Finishing sign-in…", async () => connected(await p));
    } else {
      void refreshGarmin();
    }
    const clock = setInterval(() => (now = Date.now()), 30_000);
    // A sync may replace the rider weight (Garmin's newest weigh-in) or any setting (WebDAV pull).
    const offSynced = onGarminSynced(() => {
      void loadHistory();
      ftp = settings.ftpW;
      weight = settings.weightKg;
      maxHr = settings.maxHr;
      restHr = settings.restingHr;
      birth = settings.birthYear;
      lthr = settings.lthrBpm;
      goalsFromStore();
      softRpm = settings.prefs.softStartRpm;
      step = settings.prefs.intensityStepPct;
      now = Date.now();
    });
    const removeGuard = setLeaveGuard((proceed) => {
      if (pendingCount(settings.buttons, drafts) === 0) return false;
      askLeave(proceed);
      return true;
    });
    getVersion().then((v) => (version = v)).catch(() => {});
    storageInfo().then((i) => (info = i)).catch(() => {});
    return () => {
      removeGuard();
      clearInterval(clock);
      offSynced();
      clearTimeout(statusTimer);
    };
  });
  const count = (kind: string) => info?.counts[kind] ?? 0;

  const DIFFICULTY: { value: Difficulty; label: string }[] = [
    { value: "easy", label: "Easy" }, { value: "medium", label: "Medium" }, { value: "hard", label: "Hard" },
  ];
  const goalText = $derived([
    goalDist != null ? `${goalDist} ${distanceUnit(units)}` : null, goalHours != null ? `${goalHours} h` : null, goalTss != null ? `${goalTss} TSS` : null,
  ].filter((x) => x).join(", "));
  const sections = $derived<{ id: Section; icon: IconName; sub: string; warn?: boolean }[]>([
    { id: "you", icon: "user", sub: pendingThr.length ? "Changes not saved yet" : `FTP ${settings.ftpW} W, ${settings.weightKg} kg`, warn: pendingThr.length > 0 },
    { id: "devices", icon: "bluetooth", sub: "Trainer, controller, heart rate" },
    { id: "training", icon: "calendar", sub: profileHeadline(settings.training) },
    { id: "goals", icon: "goal", sub: goalText ? `${goalText} a week` : "None set" },
    { id: "ride", icon: "play", sub: pending ? "Button changes not saved yet" : "Start, pause, controller buttons", warn: pending > 0 },
    {
      id: "connections", icon: "link", warn: !!gs?.authExpired || !!ss?.authFailed,
      sub: gs?.authExpired ? "Garmin asks you to sign in" : ss?.authFailed ? "Sync sign-in failed" : "Garmin and WebDAV",
    },
    { id: "more", icon: "more", sub: "Theme, backup, about" },
  ]);
  const UNITS: { value: Units; label: string }[] = [{ value: "km", label: "Kilometres" }, { value: "mi", label: "Miles" }];

  /** Problems of a sync listed at most. */
  const MAX_ERRORS = 5;
</script>

{#snippet errorList(errors: string[])}
  <ul class="gerrors">
    {#each errors.slice(0, MAX_ERRORS) as e, i (i)}<li>{e}</li>{/each}
    {#if errors.length > MAX_ERRORS}<li>and {errors.length - MAX_ERRORS} more</li>{/if}
  </ul>
{/snippet}

{#snippet confirmBar()}
  <div class="confirm" role="group" aria-label="Save threshold changes">
    <label class="from">
      <span>Applies from</span>
      <input type="date" max={dayOf()} bind:value={fromDay} />
    </label>
    <p class="note" class:bad={!!fromProblem} role="status">{fromProblem ?? (thrPreview || "Applies from the next ride.")} Past rides keep the value they were ridden with.</p>
    <button onclick={cancelThr}>Cancel</button>
    <button class="primary" disabled={!!fromProblem || thrSaving} onclick={saveThr}>Save</button>
  </div>
{/snippet}

<div class="cols">
  <nav aria-label="Settings sections">
    <div class="top"><button class="back" aria-label="Back to Today" onclick={() => backTo("home")}><Icon name="left" /></button><h1>Settings</h1></div>
    <div class="list">
      {#each sections as x (x.id)}
        <button class:on={x.id === section} aria-current={x.id === section ? "true" : undefined} onclick={() => show(x.id)}>
          <span class="sq"><Icon name={x.icon} size={22} /></span>
          <span class="ltext"><b>{NAMES[x.id]}</b><small class:warn={x.warn}>{x.sub}</small></span>
        </button>
      {/each}
    </div>
  </nav>

  <div class="content">
  <div class="head">
    <h2>{NAMES[section]}</h2>
    {#if status}<span class="status" class:bad={status.bad} role="status">{status.text}</span>{/if}
  </div>

  {#if section === "you"}
  <section id="you">
    <div class="card">
      <div>
        <ValueRow title="FTP" hero bind:value={ftp} unit="W, {wPerKg(settings.ftpW, settings.weightKg)} W/kg"
          min={METRICS.ftp.min} max={METRICS.ftp.max} step={1} dataKey="ftp"
          onchange={() => checkThr("ftp")} onkeydown={(e) => thrKey(e, "ftp")}>
          {#snippet info()}
            <p>Functional threshold power: the most you can hold for about an hour. Every workout target is a percentage of it.</p>
            <p>After an FTP test, update your FTP in Garmin Connect too, or the next Garmin sync will replace it.</p>
          {/snippet}
        </ValueRow>
        <ZoneBar zones={zones.map((z) => ({ name: z.name, color: z.color }))} bounds={powerBounds} domain={powerDomain} unit="W" label="Power zones in watts">
          {#snippet end()}
            <InfoTip label="About power zones" align="right" wide>
              <p>Power zones are fixed shares of FTP ({settings.zoneLimits.map((l, i) => `Z${i + 1} ≤ ${Math.round(l * 100)} %`).join(", ")}, Z{settings.zoneLimits.length + 1} above), so they have no handles.</p>
              <p>They are used everywhere: ride chart, time in zones and library categories, which add sweet spot ({Math.round(SWEET_SPOT[0] * 100) + 1}–{Math.round(SWEET_SPOT[1] * 100)} %). Without power, the intensity split is low = Z1+Z2, moderate = Z3, high = Z4+Z5.</p>
            </InfoTip>
          {/snippet}
        </ZoneBar>
      </div>
      {#if pendingThr.some(([m]) => m === "ftp")}{@render confirmBar()}{/if}

        <ValueRow title="Weight" desc="Workout targets don't change with it" bind:value={weight} unit="kg"
          min={30} max={200} step={0.5} onchange={commitRider} />

        <ValueRow title="Birth year" desc="Optional. Estimates your max heart rate when none is set." bind:value={birth}
          min={1920} max={thisYear - 5} start={thisYear - 40} onchange={commitRider} />

        <ValueRow title="Max heart rate" desc="Optional. Sets the heart rate zones." bind:value={maxHr} unit="bpm"
          min={METRICS.maxHr.min} max={METRICS.maxHr.max} dataKey="maxHr"
          onchange={() => checkThr("maxHr")} onkeydown={(e) => thrKey(e, "maxHr")} />
        <ValueRow title="Resting heart rate" desc="Optional, first thing in the morning. 60 bpm when empty." bind:value={restHr} unit="bpm"
          min={30} max={250} start={60} onchange={commitRider} />
        <ValueRow title="Threshold heart rate" desc="Optional, for rides without power. 90 % of max{lthrDefault ? ` (${lthrDefault} bpm)` : ""} when empty." bind:value={lthr} unit="bpm"
          min={METRICS.lthr.min} max={METRICS.lthr.max} dataKey="lthr"
          onchange={() => checkThr("lthr")} onkeydown={(e) => thrKey(e, "lthr")}>
          {#snippet info()}
            <p>The average heart rate you can hold for about an hour. Zones can be set as a share of it, and hrTSS uses it.</p>
            <p>A max HR or threshold HR can't be emptied: delete its entry in the history to clear it.</p>
          {/snippet}
        </ValueRow>
        {#if pendingThr.length > 0 && !pendingThr.some(([m]) => m === "ftp")}{@render confirmBar()}{/if}
        <HrZoneBar onsaved={(n) => flash(n)} onerror={(m) => flash(m, true)} />
      <Disclosure title="Threshold history" summary="FTP, max and threshold heart rate over time" bind:open={historyOpen} id="thr-history">
        <ThresholdHistory metric="ftp" all={history} onchanged={historyChanged} />
        <ThresholdHistory metric="maxHr" all={history} onchanged={historyChanged} />
        <ThresholdHistory metric="lthr" all={history} onchanged={historyChanged} />
        <p class="hint muted">Garmin entries show "From Garmin". When Garmin's FTP, max HR or threshold HR differs from today's value, the next Garmin sync adds it as a new dated entry; it never replaces a manual entry of the same day. Heart-rate zones use each ride's own max HR and threshold HR from this history; changing the zones re-bins every ride with heart rate.</p>
      </Disclosure>
    </div>
  </section>
  {:else if section === "devices"}
  <section id="devices">
    <div class="card">
      <DevicePairing />
    </div>
  </section>
  {:else if section === "training"}
  <section id="training">
    <div class="card">
      <div>
        <TrainingFields value={settings.training} onchange={(p) => saving(() => saveTraining(p), "Saved, used by the generator")} />
        <p class="hint muted">
          Used by the workout generator ("Pick for me", interval choice, work dose, cadence drills){settings.trainingSet ? "" : ", not set yet: these are the defaults"}.
          Training plans will start from it too.
        </p>
      </div>
    </div>
  </section>
  {:else if section === "goals"}
  <section id="goals">
    <div class="card">
      <label class="field">
        <span class="name">Weekly distance<small class="muted">Optional, rolling 7 days</small></span>
        <span class="ctl"><input type="number" min="0" max="5000" step="10" placeholder="—" bind:value={goalDist} onchange={commitGoals} /><span class="unit">{distanceUnit(units)}</span></span>
      </label>
      <label class="field">
        <span class="name">Weekly time<small class="muted">Optional{settings.goals ? "" : `, default: your training profile's ${settings.training.weeklyHours} h`}</small></span>
        <span class="ctl"><input type="number" min="0" max="60" step="0.5" placeholder="—" bind:value={goalHours} onchange={commitGoals} /><span class="unit">h</span></span>
      </label>
      <label class="field">
        <span class="name">Weekly load<small class="muted">Optional, TSS (or hrTSS)</small></span>
        <span class="ctl"><input type="number" min="0" max="3000" step="25" placeholder="—" bind:value={goalTss} onchange={commitGoals} /><span class="unit">TSS</span></span>
      </label>
      <p class="hint muted">See how far you are in Progress. Empty a field (or set 0) to remove that goal.</p>
    </div>
  </section>
  {:else if section === "ride"}
  <section id="ride">
    <div class="card">
      <Toggle label="ERG soft start" hint="Ramp into the target once you spin, instead of a hard step" checked={settings.prefs.softStart} onchange={(v) => pref({ softStart: v })} />
      <label class="field" class:off={!settings.prefs.softStart}>
        <span class="name">Soft start cadence<small class="muted">The ramp begins above this cadence</small></span>
        <span class="ctl"><input type="number" min="30" max="90" step="5" bind:value={softRpm} onchange={commitSoftRpm} disabled={!settings.prefs.softStart} /><span class="unit">rpm</span></span>
      </label>
      <Toggle label="Anti-stall" hint="Ease the load when your cadence collapses on a hard step" checked={settings.prefs.antiStall} onchange={(v) => pref({ antiStall: v })} />
      <Toggle label="Auto-start" hint="Start the workout after 2 s of pedalling" checked={settings.prefs.autoStart} onchange={(v) => pref({ autoStart: v })} />
      <Toggle label="Auto-pause" hint="Pause after 3 s without pedalling, resume when you pedal" checked={settings.prefs.autoPause} onchange={(v) => pref({ autoPause: v })} />
      <Toggle label="Sounds" hint="On the phone: beeps before each step, and an alert if the trainer disconnects" checked={settings.prefs.rideSounds} onchange={(v) => pref({ rideSounds: v })} />
      <Toggle label="Keep the screen on" hint="During a ride, on the phone. The ride goes on with the screen off too" checked={settings.prefs.keepScreenOn} onchange={(v) => pref({ keepScreenOn: v })} />
      <label class="field">
        <span class="name">Intensity step<small class="muted">Harder / easier on the controller D-pad (shifters: 1 %)</small></span>
        <span class="ctl"><input type="number" min="1" max="10" step="1" bind:value={step} onchange={commitStep} /><span class="unit">%</span></span>
      </label>
      <div class="field">
        <span class="name">Virtual shifting<small class="muted">How hard the virtual road feels in free ride</small></span>
        <Segmented label="Virtual shifting difficulty" options={DIFFICULTY} value={settings.prefs.shiftDifficulty} onchange={(v) => pref({ shiftDifficulty: v })} />
      </div>
      <div class="field">
        <span class="name">Distance units</span>
        <Segmented label="Distance units" options={UNITS} value={settings.prefs.units} onchange={(v) => saving(() => savePreferences({ units: v }))} />
      </div>
      <div class="remap">
        <Disclosure title="Controller buttons during a ride" summary={mapSummary} bind:open={mapOpen} id="remap">
          <p class="hint muted">The controller works on the ride screen only. Choose what each button does there; change as many as you like, then save.</p>
          <ButtonMap table={drafts} saved={settings.buttons} onchange={setDraft} />
          {#if remapError}<p class="remap-err" role="alert">{remapError} Your changes are kept: fix them, or Discard.</p>{/if}
          <div class="actions">
            <span class="muted small">{pending ? "The controller keeps the saved buttons until you save." : "• keeps the controller usable: a save is refused if the ride menu has no button."}</span>
            <button disabled={draftIsDefault} onclick={resetDraft}>Reset to defaults</button>
            <button disabled={!pending} onclick={discardDraft}>Discard</button>
            <button class="primary" disabled={!pending} onclick={saveDraft}>Save changes</button>
          </div>
        </Disclosure>
      </div>
    </div>
  </section>
  {:else if section === "connections"}
  <section id="connections">
    <div class="card" id="garmin">
      <div class="field static">
        <span class="name">Garmin Connect
          {#if gs?.connected}<small class="muted" aria-live="polite">{garmin.syncing ? "Syncing…" : syncLine(gs, now)}</small>{/if}
        </span>
        <span class="ctl value" class:muted={!gs?.connected} class:expired={gs?.authExpired}>
          {#if gBusy}<span class="muted">{gBusy}</span>{:else}{statusLine(gs)}{/if}
        </span>
      </div>
      {#if gs?.connected && !gs.otherDevice && !garmin.syncing && gs.lastResult?.errors.length}
        {@render errorList(gs.lastResult.errors)}
      {/if}
      {#if gs?.connected}
        <Toggle label="Send planned sessions to the Garmin calendar" hint="Next 14 days, as structured workouts in watts"
          checked={gs.pushCalendar} disabled={!!gBusy} onchange={(v) => setGarminOption({ pushCalendar: v })} />
        <p class="hint muted">{pullHint(gs)}.</p>
      {/if}
      {#if gError}<p class="remap-err" role="alert">{gError}</p>{/if}
      <div class="actions">
        <span class="muted small">
          {#if !gs?.connected}Pulls your activities and weight, sends your rides and planned sessions.
          {:else if gs.authExpired}Garmin asks you to sign in again.
          {:else if gs.otherDevice}Garmin sync runs on {gs.otherDevice}.
          {:else}Syncs at launch, after each ride, and on demand. Never during a ride.{/if}
        </span>
        {#if gs?.connected}
          <button class="danger" disabled={!!gBusy} onclick={disconnect} onblur={() => (confirmDisconnect = false)}>
            {confirmDisconnect ? "Press again to disconnect" : "Disconnect"}
          </button>
        {/if}
        {#if !gs?.connected || gs.authExpired}
          {#if mobile}
            <button class="primary" disabled={!!gBusy} onclick={signInInline}>{gs?.authExpired ? "Sign in again" : "Sign in"}</button>
          {:else}
            <button disabled={!!gBusy} onclick={signInInline} title="Sign in inside this window, if the separate window does not work">Sign in here</button>
            <button class="primary" disabled={!!gBusy} onclick={signInWindow}>{gs?.authExpired ? "Sign in again" : "Sign in"}</button>
          {/if}
        {:else if gs.otherDevice}
          <button class="primary" disabled={!!gBusy} onclick={takeOver} onblur={() => (confirmTakeOver = false)}>
            {confirmTakeOver ? "Press again to use it here" : "Use Garmin on this device"}
          </button>
        {:else}
          <button class="primary" disabled={!!gBusy || garmin.syncing || garmin.importing} onclick={syncNow}>
            {#if garmin.syncing}<span class="spin" aria-hidden="true"></span> Syncing…{:else}Sync now{/if}
          </button>
        {/if}
      </div>
      {#if gs?.connected && !gs.authExpired && !gs.otherDevice}
        <div class="remap">
          <Disclosure title="Bikes from Garmin" summary="Match your Garmin gear to your bikes" id="garmin-gear">
            <GarminGear />
          </Disclosure>
        </div>
        <div class="history">
          {#if garmin.importing}
            <p class="hint muted">Importing your full Garmin history. You can keep using BikeTo.</p>
            <div class="sprogress" role="progressbar" aria-label="History import" aria-valuenow={importBar.pct} aria-valuemin="0" aria-valuemax="100" aria-valuetext={importBar.text}>
              <i style:width="{importBar.pct}%"></i>
              <small class="muted">{importBar.text}</small>
            </div>
          {:else}
            {#if garmin.importNote}<p class="remap-err" role="alert">{garmin.importNote}</p>{/if}
            {#if confirmImport}
              <p class="hint">Downloads every activity from your Garmin account, about one per second, then reads your past FTP, max HR and threshold HR from them and works out the old rides again with those. You can keep using BikeTo; it stops if you start a ride.</p>
            {/if}
            <div class="actions">
              <span class="muted small">{historyLine(gs)}</span>
              {#if confirmImport}
                <button onclick={() => (confirmImport = false)}>Cancel</button>
                <button class="primary" onclick={startImport}>Import</button>
              {:else}
                <button disabled={!!gBusy} onclick={() => (confirmImport = true)}>{importLabel(gs)}</button>
              {/if}
            </div>
          {/if}
        </div>
      {/if}
    </div>
    <div class="card" id="sync">
      <div class="field static">
        <span class="name">Sync between devices
          {#if ss?.configured && !reconnecting}<small class="muted" aria-live="polite">{sync.syncing ? "Syncing…" : davSyncLine(ss, now)}</small>{/if}
        </span>
        <span class="ctl value" class:muted={!ss?.configured} class:expired={ss?.authFailed}>
          {#if sBusy}<span class="muted">{sBusy}</span>{:else if ss?.authFailed}Sign-in failed{:else if ss?.configured}Connected{:else}Not set up{/if}
        </span>
      </div>
      {#if showForm}
        <label class="field">
          <span class="name">Server URL</span>
          <input class="text" type="url" inputmode="url" autocomplete="url" autocapitalize="off" spellcheck="false"
            placeholder="https://cloud.example.com" bind:value={fUrl} />
        </label>
        <label class="field">
          <span class="name">User</span>
          <input class="text" type="text" autocomplete="username" autocapitalize="off" spellcheck="false" bind:value={fUser} />
        </label>
        <label class="field">
          <span class="name">App password</span>
          <input class="text" type="password" autocomplete="current-password" bind:value={fPassword}
            />
        </label>
        <label class="field">
          <span class="name">Folder</span>
          <input class="text" type="text" autocapitalize="off" spellcheck="false" placeholder={DEFAULT_FOLDER} bind:value={fFolder} />
        </label>
        <p class="hint muted">Nextcloud → Settings → Security → Create new app password. Your data stays on this device; sync is optional.</p>
        <div class="actions">
          <span class="muted small">Any WebDAV server works (Nextcloud, rclone serve webdav).</span>
          {#if reconnecting}<button disabled={!!sBusy} onclick={() => { reconnecting = false; sError = ""; }}>Cancel</button>{/if}
          <button class="primary" disabled={!canConnect} onclick={connectSync}>
            {#if sBusy === "Connecting…"}<span class="spin" aria-hidden="true"></span> Connecting…{:else}Connect{/if}
          </button>
        </div>
        {#if sError}<p class="remap-err form-err" role="alert">{sError}</p>{/if}
      {:else if ss}
        <p class="hint muted">{davStatusLine(ss)}</p>
        <div class="field">
          {#if renaming}
            <span class="name">This device</span>
            <span class="ctl">
              <input class="text" type="text" maxlength="40" aria-label="Device name" bind:value={newName}
                onkeydown={(e) => { if (e.key === "Enter" && validName) { e.preventDefault(); void saveName(); } }} />
              <button onclick={() => (renaming = false)}>Cancel</button>
              <button class="primary" disabled={!validName || !!sBusy} onclick={saveName}>Save</button>
            </span>
          {:else}
            <span class="name">This device: {ss.deviceName}<small class="muted">Shown on your other devices</small></span>
            <button onclick={startRename}>Rename</button>
          {/if}
        </div>
        {#if ss.authFailed}
          <div class="field">
            <span class="name expired">Wrong password</span>
            <button onclick={startReconnect}>Reconnect</button>
          </div>
        {/if}
        {#if sync.progress}
          <div class="sprogress" role="progressbar" aria-label="Sync progress" aria-valuenow={progressPct(sync.progress)} aria-valuemin="0" aria-valuemax="100">
            <i style:width="{progressPct(sync.progress)}%"></i>
            <small class="muted">{sync.progress.done} / {sync.progress.total}</small>
          </div>
        {/if}
        {#if !sync.syncing && ss.lastResult?.errors.length}
          {@render errorList(ss.lastResult.errors)}
        {/if}
        {#if sError}<p class="remap-err form-err" role="alert">{sError}</p>{/if}
        <div class="actions">
          <span class="muted small">{confirmSyncOff ? "Data on this device is kept." : "Syncs at launch, after changes and rides. Never during a ride."}</span>
          <button class="danger" disabled={!!sBusy} onclick={disconnectSync} onblur={() => (confirmSyncOff = false)}>
            {confirmSyncOff ? "Press again to disconnect" : "Disconnect"}
          </button>
          <button class="primary" disabled={!!sBusy || sync.syncing || ss.authFailed} onclick={syncNowDav}>
            {#if sync.syncing}<span class="spin" aria-hidden="true"></span> Syncing…{:else}Sync now{/if}
          </button>
        </div>
      {/if}
    </div>
  </section>
  {:else if section === "more"}
  <section id="more">
    <div class="card">
      <div class="field">
        <span class="name">Theme<small class="muted">Kept on this device. On Android the screen stays on while BikeTo is open.</small></span>
        <Segmented label="Theme" options={[{ value: "dark", label: "Dark" }, { value: "light", label: "Light" }]} value={settings.theme} onchange={(v) => setTheme(v as "dark" | "light")} />
      </div>
      <div class="field static">
        <span class="name">Backup
          <small class="muted">One file with all your data. Restoring merges: for each item the newest version wins. Nothing is deleted.</small>
        </span>
        <span class="ctl value muted">{bBusy}</span>
      </div>
      {#if bLine}<p class="hint" class:bad={bLine.bad} role="status">{bLine.text}</p>{/if}
      <div class="actions">
        <span class="muted small">No server needed.</span>
        <button disabled={!!bBusy} onclick={restoreBackup}>Restore from a backup…</button>
        <button class="primary" disabled={!!bBusy} onclick={saveBackup}>Save a backup…</button>
      </div>
      <div class="field static">
        <span class="name">Data<small class="muted">Local on this device, works offline</small></span>
        <span class="ctl value muted">{info ? `${count("activity")} activities, ${count("workout")} workouts` : "—"}</span>
      </div>
      {#if info}<p class="hint muted path">{info.path}</p>{/if}
      <div class="field static">
        <span class="name">About BikeTo</span>
        <span class="ctl value muted">{version ? `Version ${version}` : ""}</span>
      </div>
      <p class="hint muted">
        GNU GPL v3 license. Includes code adapted from zwo-trainer (MIT), Apex-Velo-Lab (MIT) and
        tauri-plugin-blec (MIT/Apache-2.0). Full credits in the NOTICE file.
      </p>
    </div>
  </section>
  {/if}
  </div>
</div>

{#if leaving}
  <Dialog title="Save your button changes?" keep="Keep editing" confirm="Save and leave" onclose={stay} onconfirm={leaveSaving}>
    <p>{pending} button change{pending > 1 ? "s are" : " is"} not saved yet.</p>
    <button class="discard" onclick={leaveDiscarding}>Discard changes</button>
  </Dialog>
{/if}

<style>
  .top { display: flex; align-items: center; gap: 12px; margin-bottom: 12px; }
  .top h1 { margin: 0; }
  .top .back { flex: none; display: grid; place-items: center; width: 48px; height: 48px; padding: 0; }
  .cols { display: grid; grid-template-columns: 340px minmax(0, 1fr); gap: 36px; align-items: start; max-width: 1240px; }
  nav { position: sticky; top: 28px; }
  h1 { margin: 0 0 22px; font-size: 2.2rem; line-height: 1.2; }
  .list { display: grid; gap: 3px; }
  .list button { display: flex; align-items: center; gap: 16px; min-height: 76px; padding: 10px 18px; border-radius: 8px; background: var(--low); text-align: left; font-weight: 400; }
  .list button:first-child { border-top-left-radius: 28px; border-top-right-radius: 28px; }
  .list button:last-child { border-bottom-left-radius: 28px; border-bottom-right-radius: 28px; }
  .list button.on { border-radius: 28px; background: var(--primary-container); color: var(--on-primary-container); }
  .sq { display: grid; place-items: center; flex: none; width: 44px; height: 44px; border-radius: 14px; background: var(--secondary-container); color: var(--on-secondary-container); }
  .on .sq { background: var(--primary); color: var(--on-primary); }
  .ltext { min-width: 0; display: grid; }
  .ltext b { font-weight: 600; }
  .ltext small { font-size: 0.88rem; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .on .ltext small { color: inherit; opacity: 0.85; }
  .ltext small.warn { color: var(--warn); opacity: 1; }
  .content { min-width: 0; }
  .head { display: flex; align-items: baseline; gap: 16px; min-height: 44px; margin-bottom: 20px; }
  .head h2 { margin: 0; font-size: 1.7rem; font-weight: 700; line-height: 1.55; }
  .status { color: var(--primary); }
  .status.bad { color: var(--bad); }
  /* A card is a stack of tonal rows: each direct child is one. */
  .content .card { display: grid; grid-template-columns: minmax(0, 1fr); gap: 3px; padding: 0; background: none; }
  .content .card > :global(*) { margin: 0; padding: 12px 24px; border: 0; border-radius: 8px; background: var(--low); }
  .content .card > :global(:first-child) { border-top-left-radius: 28px; border-top-right-radius: 28px; }
  .content .card > :global(:last-child) { border-bottom-left-radius: 28px; border-bottom-right-radius: 28px; }
  .content .card > :global(.toggle) { min-height: 64px; }
  .content .card > :global(.disc), .content .card > .remap { padding: 4px 16px; }
  .content .card > .sprogress { height: auto; min-height: 44px; }
  .content .card + .card { margin-top: 16px; }
  .field { display: flex; align-items: center; justify-content: space-between; gap: 1rem; min-height: 64px; box-sizing: border-box; }
  .field.off { opacity: 0.5; }
  .name { display: flex; flex-direction: column; gap: 0.1rem; }
  .name small, .small { font-size: 0.88rem; }
  .ctl { display: flex; align-items: center; gap: 0.5rem; }
  .ctl.value { min-height: 2.4rem; }
  .ctl input { width: 7rem; text-align: right; font-variant-numeric: tabular-nums; }
  .unit { width: 2.6rem; color: var(--muted); font-size: 0.9rem; }
  .hint { font-size: 0.88rem; margin: 0.4rem 0 0.6rem; }
  .path { word-break: break-all; margin-top: 0; }
  .actions {
    display: flex; align-items: center; justify-content: space-between; gap: 1rem;
    flex-wrap: wrap;
  }
  .actions > .small:first-child { flex: 1 1 12rem; }
  .actions { gap: 8px; }
  .danger { color: var(--bad); }
  .expired { color: var(--warn); }
  .gerrors { margin: 0; padding: 0.4rem 0.25rem 0.6rem 1.4rem; color: var(--bad); font-size: 0.85rem; overflow-wrap: anywhere; }
  .gerrors li + li { margin-top: 0.2rem; }
  .spin {
    display: inline-block; width: 0.85em; height: 0.85em; margin-right: 0.35rem; vertical-align: -0.1em;
    border: 2px solid currentColor; border-right-color: transparent; border-radius: 50%; animation: spin 0.8s linear infinite;
  }
  @keyframes spin { to { transform: rotate(360deg); } }
  .confirm {
    display: flex; flex-wrap: wrap; align-items: center; gap: 0.6rem 0.75rem;
  }
  .from { display: inline-flex; align-items: center; gap: 0.5rem; font-size: 0.9rem; }
  .confirm .note { flex: 1 1 14rem; margin: 0; font-size: 0.85rem; color: var(--muted); }
  .confirm .note.bad { color: var(--bad); }
  .confirm input[type="date"] { background: var(--low); }
  .remap-err { color: var(--bad); margin: 0.6rem 0 0; font-size: 0.92rem; }
  .form-err { margin: 0 0.25rem 0.6rem; }
  .hint.bad { color: var(--bad); }
  input.text { width: min(22rem, 55vw); }
  .ctl input.text { width: min(14rem, 40vw); text-align: left; }
  .sprogress { position: relative; height: 0.4rem; margin: 0.5rem 0.25rem 1.3rem; border-radius: 999px; background: var(--high); }
  .sprogress i { position: absolute; inset: 0 auto 0 0; border-radius: inherit; background: var(--primary); transition: width 0.3s; }
  .sprogress small { position: absolute; right: 0; top: 0.55rem; font-size: 0.75rem; }
  .discard { min-height: 48px; padding: 0; background: transparent; color: var(--bad); font-weight: 600; }
  @media (max-width: 1000px) {
    .cols { grid-template-columns: minmax(0, 1fr); gap: 16px; }
    nav { position: static; min-width: 0; }
    h1 { margin-bottom: 14px; }
    .list { display: flex; gap: 4px; overflow-x: auto; }
    .list button, .list button:first-child, .list button:last-child { flex: none; min-height: 48px; padding: 0 18px; border-radius: 24px; }
    .sq, .ltext small { display: none; }
    .ltext small.warn { display: block; }
    .head { margin-bottom: 10px; }
  }
</style>
