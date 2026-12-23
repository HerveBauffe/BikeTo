// The words and gauges that explain the dashboard's load metrics (D-57).
// Rust (`analytics::insight`) decides the status; this only says what it means.
import type { FormBand, Insight, Metric, Status } from "./analytics";
import { FORM_BANDS, signed } from "./dashboardView";

export interface InsightCopy {
  name: string;
  meaning: string;
  range: string;
  /** Strain: the good range in the rider's own numbers; null without a reference. */
  own: string | null;
  /** Short status label; null without a status. */
  pill: string | null;
  verdict: string | null;
  advice: string | null;
}

interface MetricCopy {
  name: string;
  meaning: string;
  range: string;
  advice: Partial<Record<Status, string>>;
  pill: Record<Status, string>;
  /** High load shows as a low number (form, rest days). */
  inverted?: boolean;
}

const PILL: Record<Status, string> = { low: "Low", good: "Optimal", caution: "Watch", high: "High" };

const COPY: Record<Metric, MetricCopy> = {
  form: {
    name: "Form (TSB)",
    meaning: "Fitness (CTL) minus fatigue (ATL): how fresh you are going into today. The percentage is form as a share of your fitness.",
    range: "Optimal −35 to −10 % of fitness",
    inverted: true,
    pill: PILL,
    advice: {
      low: "Fresh. A good time for a test or a hard block; stay here long and fitness fades.",
      high: "Rest or ride easy until form is above −35 %.",
    },
  },
  ramp: {
    name: "Ramp rate",
    meaning: "How fast your fitness (CTL) is rising, per week.",
    range: "Good 0–5 per week, watch 5–8, too fast above 8",
    pill: { ...PILL, low: "Falling", high: "Too fast" },
    advice: {
      low: "Fitness is dropping. Fine in a recovery week; otherwise add a ride or lengthen one.",
      caution: "Building fast. Hold the load steady for a week.",
      high: "Too steep to last. Ease off for a few days.",
    },
  },
  monotony: {
    name: "Monotony",
    meaning: "How alike your days are: average daily load ÷ its variation over 7 days. Hard days need easy days around them.",
    range: "Good below 1.5, watch 1.5–2, high above 2",
    pill: PILL,
    advice: {
      caution: "Make easy days easier or take a rest day, so hard days stand out.",
      high: "Your days are too alike. Add a rest day and keep easy rides truly easy.",
    },
  },
  strain: {
    name: "Strain",
    meaning: "Weekly load × monotony: how hard the week was on you, compared with your last 12 weeks.",
    range: "Typical 0.8–1.2 × your usual week",
    pill: { ...PILL, low: "Light" },
    advice: {
      low: "A light week. Fine for recovery; otherwise there's room for more.",
      caution: "A heavy week for you. Keep the next days easy.",
      high: "Much heavier than usual. Plan rest or easy days before the next hard session.",
    },
  },
  restDays: {
    name: "Rest days",
    meaning: "Days with load under 20 and under 30 min, in the last 7.",
    range: "1–2 per week",
    inverted: true,
    pill: { ...PILL, low: "Many", high: "Too few" },
    advice: {
      low: "Several rest days. Fine if planned; otherwise ride a little more often.",
      high: "No rest day this week. Take one soon.",
    },
  },
};

/** The form band behind a "low" status (the other statuses have one band each). */
function formBand(pct: number, status: Status): FormBand {
  if (status === "high") return "overreaching";
  if (status !== "low") return "optimal";
  return pct > 20 ? "transition" : pct >= 5 ? "fresh" : "neutral";
}

export function insightCopy(i: Insight): InsightCopy {
  const c = COPY[i.metric];
  const { name, meaning, range } = c;
  const { status, value } = i;
  // 0.8–1.2 × the usual week, as in `strain_status`.
  const own = i.metric === "strain" && i.reference ? `yours: ${Math.round(i.reference * 0.8)}–${Math.round(i.reference * 1.2)}` : null;
  if (status == null || value == null) {
    const short = i.metric === "strain" && value != null && i.reference == null;
    return { name, meaning, range, own, pill: null, verdict: short ? "Not enough history yet (4 weeks needed)" : null, advice: null };
  }

  const fb = i.metric === "form" ? formBand(i.pct ?? value, status) : null;
  const band = fb ? FORM_BANDS[fb] : null;
  const pill = band?.label ?? c.pill[status];
  if (status === "good") return { name, meaning, range, own, pill, verdict: "In the optimal range", advice: null };

  const above = (status !== "low") !== !!c.inverted;
  const neutral = fb === "neutral";
  return {
    name, meaning, range, own, pill,
    verdict: band?.hint ?? `${above ? "Above" : "Below"} the optimal range`,
    advice: neutral ? "Add a little load to build fitness, or ease off to freshen up." : (c.advice[status] ?? null),
  };
}

/** The value as shown on the row. */
export function insightValue(i: Insight): string {
  if (i.value == null) return "—";
  switch (i.metric) {
    case "form": return i.pct == null ? signed(i.value) : `${signed(i.value)} (${signed(i.pct)} %)`;
    case "ramp": return `${signed(i.value, 1)} / week`;
    case "strain": return String(Math.round(i.value));
    case "restDays": return `${i.value} in 7 days`;
    default: return i.value.toFixed(2);
  }
}

/** Gauge scales. Strain's is the ratio to the rider's usual week. */
export const GAUGE: Record<Metric, { min: number; max: number; bands: { to: number; status: Status }[] }> = {
  // Form % (the marker sits on the % scale, not on TSB).
  form: { min: -50, max: 30, bands: [{ to: -35, status: "high" }, { to: -10, status: "good" }, { to: 30, status: "low" }] },
  ramp: { min: -5, max: 12, bands: [{ to: 0, status: "low" }, { to: 5, status: "good" }, { to: 8, status: "caution" }, { to: 12, status: "high" }] },
  monotony: { min: 0, max: 3, bands: [{ to: 1.5, status: "good" }, { to: 2, status: "caution" }, { to: 3, status: "high" }] },
  strain: { min: 0, max: 2, bands: [{ to: 0.8, status: "low" }, { to: 1.2, status: "good" }, { to: 1.5, status: "caution" }, { to: 2, status: "high" }] },
  // Whole days: each count sits in the middle of its slot.
  restDays: { min: -0.5, max: 7.5, bands: [{ to: 0.5, status: "high" }, { to: 2.5, status: "good" }, { to: 7.5, status: "low" }] },
};

/** Where `v` falls on a metric's gauge, in % (clamped). */
export function gaugePct(metric: Metric, v: number): number {
  const { min, max } = GAUGE[metric];
  return Math.min(100, Math.max(0, ((v - min) / (max - min)) * 100));
}

/** The marker's place, in %; null when there is nothing to place. */
export function gaugePos(i: Insight): number | null {
  if (i.value == null) return null;
  if (i.metric === "form") return i.pct == null ? null : gaugePct("form", i.pct);
  if (i.metric !== "strain") return gaugePct(i.metric, i.value);
  return i.reference ? gaugePct("strain", i.value / i.reference) : null;
}
