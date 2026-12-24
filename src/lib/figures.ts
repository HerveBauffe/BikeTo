// The figures of the strength exercises (D-63): poses per exercise, and the renderer. A pose gives the
// hips, the trunk's angle, the feet and the hands; knees and elbows are solved from the limbs' lengths,
// so a planted foot stays planted. Angles in degrees (0 = right, -90 = up); y grows downwards; the
// floor is `g`. "side" is seen from the side, "front" from the front (or end-on for someone lying).
// a / ta / ha: near leg, its toes, near hand (the viewer's right in front views); b / tb / hb: the other.

type V = [number, number];
export interface Pose {
  h: V; t: number; hd: number;
  a: V; b: V; ta: V; tb: V; ha: V; hb: V;
  /** Seen shorter than they are: trunk, head's distance, legs (thigh, shin) and arms (upper, fore). */
  tl: number; hl: number; la: V; lb: V; aa: V; ab: V;
  /** The trunk's curve (towards the front of a figure facing right). */
  c: number;
}
type Frame = [ms: number, pose: Pose];
export interface Figure {
  view: "side" | "front";
  /** viewBox; floor; frames, the last one being the loop's end. */
  vb: string; g: number; k: Frame[];
  /** Which way knees and elbows bend (near, far). */
  knee: V; elbow: V;
  /** Props: boxes [x, y, w, h], a wall's x, a bar's [x1, x2, y]. */
  box?: [number, number, number, number]; wall?: number; bar?: [number, number, number];
  /** A weight, in the near hand unless `at` says else. */
  load?: { kind: "dumbbell" | "kettlebell" | "barbell"; at?: "far" | "shoulder" | "hip" };
  /** An elastic band around the ankles, or from a point (or the near foot) to a part of the body. */
  band?: "ankles" | [from: V | "foot", to: "hand" | "shoulder" | "foot"];
  legs?: false;
  /** The feet turn around the hips (straight legs raised) instead of going straight to the next pose. */
  swing?: true;
}

export const TRUNK = 30, THIGH = 22, SHIN = 22, ARM = 15, HEAD = 12.5;
/** Half widths of the shoulders and hips in a front view. */
const SHOULDERS = 9, HIPS = 5;

const rad = (deg: number) => (deg * Math.PI) / 180;
const pol = (p: V, deg: number, l: number): V => [p[0] + l * Math.cos(rad(deg)), p[1] + l * Math.sin(rad(deg))];
const add = (p: V, dx: number, dy = 0): V => [p[0] + dx, p[1] + dy];

const ONE: V = [1, 1];
const STAND: Pose = {
  h: [46, 50.1], t: -90, hd: -90, a: [45, 94], b: [48, 94], ta: [8, 2], tb: [8, 2], ha: [47, 49.8], hb: [49, 49.6],
  tl: 1, hl: 1, la: ONE, lb: ONE, aa: ONE, ab: ONE, c: 0,
};
const p = (o: Partial<Pose>, from: Pose = STAND): Pose => ({ ...from, ...o });
/** The whole pose moved by dx, dy. */
const by = (q: Pose, dx: number, dy = 0): Pose =>
  ({ ...q, h: add(q.h, dx, dy), a: add(q.a, dx, dy), b: add(q.b, dx, dy), ha: add(q.ha, dx, dy), hb: add(q.hb, dx, dy) });
/** Turned around `at`. */
function turned(q: Pose, at: V, deg: number): Pose {
  const [s, c] = [Math.sin(rad(deg)), Math.cos(rad(deg))];
  const v = (x: V): V => [x[0] * c - x[1] * s, x[0] * s + x[1] * c];
  const r = (x: V): V => { const [dx, dy] = v([x[0] - at[0], x[1] - at[1]]); return [at[0] + dx, at[1] + dy]; };
  return { ...q, h: r(q.h), a: r(q.a), b: r(q.b), ha: r(q.ha), hb: r(q.hb), ta: v(q.ta), tb: v(q.tb), t: q.t + deg, hd: q.hd + deg };
}
/** Left and right swapped (for the other side's turn). */
const swap = (q: Pose): Pose => ({ ...q, a: q.b, b: q.a, ta: q.tb, tb: q.ta, ha: q.hb, hb: q.ha, la: q.lb, lb: q.la, aa: q.ab, ab: q.aa });
const mirror = (q: Pose, x: number): Pose => {
  const m = (v: V): V => [2 * x - v[0], v[1]];
  const n = (v: V): V => [-v[0], v[1]];
  const s = swap(q);
  return { ...s, h: m(q.h), a: m(s.a), b: m(s.b), ha: m(s.ha), hb: m(s.hb), ta: n(s.ta), tb: n(s.tb), t: -180 - q.t, hd: -180 - q.hd };
};
/** A straight body from the ankles to the shoulders. */
function straight(ankle: V, shoulder: V, o: Partial<Pose>): Pose {
  const t = (Math.atan2(shoulder[1] - ankle[1], shoulder[0] - ankle[0]) * 180) / Math.PI;
  const h = pol(shoulder, t + 180, TRUNK);
  return p({ h, t, hd: t, a: ankle, b: add(ankle, 1), ...o });
}

const SIDE = "0 -4 100 106", LYING = "-10 30 120 74", HANG = "-10 -8 120 132";
const side = (k: Frame[], o: Partial<Figure> = {}): Figure => ({ view: "side", vb: SIDE, g: 97, k, knee: [1, 1], elbow: [-1, -1], ...o });
const front = (k: Frame[], o: Partial<Figure> = {}): Figure => ({ view: "front", vb: SIDE, g: 97, k, knee: [1, -1], elbow: [1, -1], ...o });
/** A held position: it barely breathes. */
const held = (q: Pose): Frame[] => [[0, q], [1600, by(q, 0, -0.9)], [3200, q]];

const SQUAT = p({ h: [33, 73], t: -56, hd: -75, ha: [76, 46], hb: [78, 48] });
const SPLIT = p({ h: [50, 72], a: [70, 94], b: [30, 90], tb: [4, 6], ha: [40, 62], hb: [62, 60] });
const TOE: V = [4, 7];

const one = p({ b: [66, 86], ha: [72, 33], hb: [73, 33] });
const lungeStand = by(STAND, -18);
const LUNGE = p({ h: [50, 73], a: [71, 94], b: [21, 90], tb: TOE, ha: [52, 71], hb: [54, 71] });
const LUNGE_MID = p({ h: [36, 54], a: [54, 86], b: [24, 93], tb: [7, 3], ha: [36, 52], hb: [42, 51] });

const FRONT = p({ h: [50, 50.2], a: [55, 94], b: [45, 94], ta: [3, 2], tb: [-3, 2], ha: [63, 48], hb: [37, 48] });
const SQUAT_F = p({ h: [28, 70], a: [42, 94], b: [14, 94], ha: [33, 56], hb: [23, 56], la: [0.75, 0.75], lb: [0.75, 0.75] }, FRONT);
const LEAP = p({ h: [26, 52], b: [22, 94], a: [38, 84], ha: [44, 40], hb: [8, 42] }, FRONT);
const LEAP_AIR = p({ h: [50, 46], a: [68, 84], b: [30, 82], ha: [72, 24], hb: [28, 24] }, FRONT);
const LEAP_LAND = mirror(p({ h: [26, 57], b: [22, 94], a: [40, 86], ha: [44, 46], hb: [8, 48] }, FRONT), 50);

const BRIDGE_DOWN = p({ h: [52, 92], t: 180, hd: 180, a: [73, 93], b: [76, 93], ha: [50, 93.5], hb: [51, 93.5] });
const BRIDGE = p({ h: [48, 76], t: 149 }, BRIDGE_DOWN);
const ONE_DOWN = p({ b: [78, 57] }, BRIDGE_DOWN);
const ONE_UP = p({ b: [85, 55] }, BRIDGE);
const HEEL: V = [2, -8];
const CHAIR_DOWN = p({ h: [46, 92], t: 180, hd: 180, a: [78, 72], ta: HEEL, b: [66, 53], ha: [42, 93.5], hb: [43, 93.5] });
const CURL_IN = p({ h: [48, 78], t: 152, hd: 180, a: [70, 93], b: [72, 93], ta: HEEL, tb: HEEL, ha: [48, 93.5], hb: [49, 93.5] });
const CURL_OUT = p({ h: [50, 87], t: 170, a: [92, 93], b: [92.5, 93] }, CURL_IN);

const CALF_UP = p({ h: [45.5, 42.1], a: [46, 86], b: [48, 86], ta: [8, 5], tb: [8, 5], ha: [62, 36], hb: [63, 36] });
const CALF_DOWN = p({ h: [45.5, 50.1], a: [46, 94], b: [48, 94], ta: [8, -3], tb: [8, -3], ha: [62, 44], hb: [63, 44] });
const calfOne = (q: Pose, y: number): Pose => p({ b: [32, y], tb: [-4, 6], ha: [72, y - 50], hb: [47, y - 34] }, q);
const BENT = p({ h: [42, 56], a: [48, 94], b: [28, 84], tb: [-4, 6], ha: [68, 28], hb: [44, 55] });

const PLANK = p({ h: [57.5, 81.6], t: 190, hd: 188, a: [100.5, 89.5], b: [100.5, 90], ta: [1, 5], tb: [1, 5], ha: [13, 93.5], hb: [14, 93.5] });
const KNEELING = p({ h: [58, 85], t: 194, hd: 190, a: [94, 74], b: [95, 75], ta: [6, -4], tb: [6, -4], ha: [14, 93.5], hb: [15, 93.5] });
const BUG = p({ h: [54, 92], t: 180, hd: 180, a: [76, 70], b: [77, 71], ta: [3, -7], tb: [3, -7], ha: [24, 63], hb: [26, 63] });
const HOLLOW = p({ h: [50, 91], t: 190, hd: 197, a: [92, 81], b: [92, 82], ta: [6, -4], tb: [6, -4], ha: [-7, 78], hb: [-6, 79], c: -4 });
const OVER = p({ h: [50, 90], t: 190, hd: 193, ta: [6, 3], tb: [6, 3], c: 5 }, HOLLOW);
const CURLUP = p({ h: [54, 92], t: 180, hd: 180, a: [74, 93], b: [96, 93], tb: HEEL, ha: [47, 93.5], hb: [48, 93.5] });
const LYING_LEGS = p({ h: [46, 92], t: 180, hd: 180, a: [89, 92], b: [89, 92.5], ta: HEEL, tb: HEEL, ha: [42, 93.5], hb: [43, 93.5] });

const HANGING = p({ h: [49, 67.5], a: [48, 111], b: [50, 111], ta: [5, 5], tb: [5, 5], ha: [50, 8], hb: [51, 8] });
const HANG_F = p({ h: [50, 67], a: [54, 110], b: [46, 110], ta: [1, 6], tb: [-1, 6], ha: [60, 8], hb: [40, 8] }, FRONT);
const PULL_UP = p({ h: [50, 45], a: [54, 88], b: [46, 88] }, HANG_F);
const WIDE: Partial<Pose> = { ha: [72, 8], hb: [28, 8] };

const SPLANK = p({ h: [52.8, 78], t: 195.7, hd: 195.7, a: [94, 87], b: [92, 93.5], ta: [2, -5], tb: [2, -5], ha: [28, 33], hb: [22, 93.5], ab: [1, 0.15] }, FRONT);
const SPLANK_LOW = p({ h: [51, 84], t: 207.4, hd: 200 }, SPLANK);
const SPLANK_CHAIR = p({ h: [54, 70.5], t: 181, hd: 184, a: [96, 66], b: [96, 73] }, SPLANK);
const ONSIDE = p({ h: [52, 87], t: 187.7, hd: 187, a: [94, 86], b: [94, 92.5], ta: [2, -5], tb: [2, -5], ha: [38, 92], hb: [-7, 91] }, FRONT);

const FOURS = p({ h: [42, 71], t: -12.5, hd: -8, a: [20, 93.5], b: [21, 93.5], ta: [-6, 2], tb: [-6, 2], ha: [71, 93.5], hb: [73, 93.5] });
const HYDRANT = p({ h: [50, 70.5], tl: 0.3, hl: 0.5, a: [55, 94], b: [45, 94], la: [1, 0.1], lb: [1, 0.1], ta: [0, 1], tb: [0, 1], ha: [60, 90], hb: [40, 90] }, FRONT);
const PRONE = p({ h: [46, 92], t: 0, hd: -4, a: [3, 92], b: [3, 92.5], ta: [-6, 2], tb: [-6, 2], ha: [105, 92], hb: [105, 92.5] });
const TEE = p({ h: [50, 91], tl: 0.12, hl: 0.35, ha: [88, 93], hb: [12, 93] }, FRONT);

const push = (ankle: V, sy: number, hand: V): Pose => {
  const dy = sy - ankle[1];
  return straight(ankle, [ankle[0] + Math.sqrt(73.8 ** 2 - dy * dy), sy], { ta: [3, 4], tb: [3, 4], ha: hand, hb: add(hand, 2) });
};
const pushing = (up: Pose, down: Pose): Frame[] => [[0, up], [1300, down], [1500, down], [2300, up], [2800, up]];

/** There and back, with a pause at each end. */
const rep = (from: Pose, to: Pose, out = 1000, stay = 500, home = 1300): Frame[] =>
  [[0, from], [out, to], [out + stay, to], [out + stay + home, from], [out + stay + home + 400, from]];
/** One side, then the other. */
const sides = (rest: Pose, one: Pose, two: Pose, go = 800): Frame[] =>
  [[0, rest], [go, one], [go + 400, one], [2 * go + 400, rest], [2 * go + 700, rest], [3 * go + 700, two], [3 * go + 1100, two], [4 * go + 1100, rest], [4 * go + 1400, rest]];

const walk = (() => {
  const s0 = by(STAND, -34);
  const first = p({ h: [33, 73], a: [53, 94], b: [5, 90], tb: TOE, ha: [35, 71], hb: [37, 71] });
  const s1 = p({ h: [52, 50.1], a: [53, 94], b: [51, 94], ha: [53, 49.8], hb: [55, 49.6] });
  const second = p({ h: [72, 73], a: [44, 90], ta: TOE, b: [92, 94], tb: [8, 2], ha: [74, 71], hb: [76, 71] });
  const s2 = p({ h: [90, 50.1], a: [89, 94], b: [92, 94], ha: [91, 49.8], hb: [93, 49.6] });
  const mid = (x: number, lift: "a" | "b") => p({ h: [x, 53], [lift]: [x + 12, 84], [lift === "a" ? "b" : "a"]: [x - 6, 94], ha: [x + 1, 52], hb: [x + 3, 52] });
  return [[0, s0], [400, mid(19, "a")], [1000, first], [1300, first], [1900, s1], [2300, mid(58, "b")], [2900, second], [3200, second], [3800, s2], [4400, s2]] as Frame[];
})();

const sideLunge = (() => {
  const s = p({ h: [29, 50.2], a: [34, 94], b: [24, 94], ha: [42, 48], hb: [16, 48] }, FRONT);
  const l = p({ h: [62, 70.5], t: -86, a: [84, 94], b: [24, 94], ha: [68, 55], hb: [60, 55], la: [0.85, 0.85] }, s);
  const mid = p({ h: [44, 55], a: [64, 86], ha: [54, 48], hb: [36, 48] }, s);
  return [[0, s], [500, mid], [1300, l], [1700, l], [2400, mid], [2900, s], [3300, s]] as Frame[];
})();

const jumpPull = (() => {
  const s = p({ h: [48, 71.2], a: [47, 115], b: [49, 115], ha: [54, 22], hb: [55, 22] });
  const dip = p({ h: [44, 80], t: -80 }, s);
  const top = p({ h: [49, 55], a: [47, 98], b: [49, 98], ta: TOE, tb: TOE }, s);
  return [[0, s], [400, dip], [900, top], [1300, top], [4000, s], [4400, s]] as Frame[];
})();

const stepUp = (() => {
  const s = p({ h: [44, 52], a: [66, 73], b: [43, 94], ha: [46, 51], hb: [48, 51] });
  const lean = p({ h: [52, 47], t: -78, a: [66, 73], b: [47, 90], tb: TOE, ha: [60, 46], hb: [62, 46] });
  const high = p({ h: [60, 35], t: -86, a: [66, 73], b: [47, 70], tb: TOE, ha: [63, 34], hb: [65, 34] });
  const up = p({ h: [65, 29.4], a: [66, 73], b: [69, 73], ha: [66, 29], hb: [68, 29] });
  return [[0, s], [500, lean], [900, high], [1300, up], [1800, up], [2500, high], [3200, lean], [3700, s], [4100, s]] as Frame[];
})();
const stepDown = (() => {
  const s = p({ h: [44, 33.4], a: [44, 77], b: [56, 75], ha: [59, 29], hb: [61, 28] });
  const d = p({ h: [39, 53], t: -70, hd: -80, a: [44, 77], b: [58, 90], tb: [7, -2], ha: [74, 32], hb: [76, 33] });
  return [[0, s], [3000, d], [3200, d], [4000, s], [4400, s]] as Frame[];
})();

/** Both hands holding a weight against the chest. */
const chest = (q: Pose): Pose => {
  const s = pol(q.h, q.t, TRUNK);
  return { ...q, ha: add(s, 11, 13), hb: add(s, 12, 14) };
};
/** The hands at the shoulders, on a bar or a band. */
const racked = (q: Pose): Pose => {
  const s = pol(q.h, q.t, TRUNK);
  return { ...q, ha: add(s, 3, 5), hb: add(s, 4, 5) };
};
const DB: Partial<Figure> = { load: { kind: "dumbbell" } };

const sideWalk = (() => {
  const at = (x: number, a: number, b: number, h = 56) => p({ h: [x, h], a: [a, 94], b: [b, 94], ha: [x + 4, h - 13], hb: [x - 4, h - 13] }, FRONT);
  const [s, one, two] = [at(30, 38, 22), at(37, 54, 22, 58), at(46, 54, 38)];
  const [far, end] = [at(53, 70, 38, 58), at(62, 70, 54)];
  const back = [mirror(one, 46), mirror(two, 46), mirror(far, 46)];
  return [[0, s], [500, one], [1000, two], [1400, two], [1900, far], [2400, end], [2900, end], [3400, back[0]], [3900, back[1]], [4300, back[1]], [4800, back[2]], [5300, s], [5700, s]] as Frame[];
})();

const LOW: Partial<Figure> = { vb: LYING };
const BAR_SIDE: Partial<Figure> = { vb: HANG, g: 118, bar: [48, 53, 7] };
const BAR_FRONT: Partial<Figure> = { vb: HANG, g: 118, bar: [12, 88, 7], elbow: [-1, 1] };
const PLANKING: Partial<Figure> = { vb: LYING, elbow: [1, 1] };

/** By Garmin's `CATEGORY/NAME`, as in `velo-core/src/strength/library.rs`. */
export const FIGURES: Record<string, Figure> = {
  "HIP_STABILITY/HIP_CIRCLES": front((() => {
    // The knee draws a circle: forward (nearer the chest, seen shorter), out, back.
    const out = p({ a: [76, 66] }, HYDRANT), high = p({ a: [70, 54] }, HYDRANT), low = p({ a: [68, 86] }, HYDRANT);
    return [[0, HYDRANT], [500, low], [1100, out], [1700, high], [2300, p({ a: [58, 80], la: [0.4, 0.1] }, HYDRANT)], [2900, low], [3500, out], [4100, high], [4700, HYDRANT]] as Frame[];
  })(), { vb: "0 30 110 74" }),
  "WARM_UP/CAT_CAMEL": side((() => {
    const camel = p({ c: -8, hd: 45, t: -11 }, FOURS), cat = p({ c: 6, hd: -40, t: -13 }, FOURS);
    return [[0, camel], [500, camel], [2000, cat], [2600, cat], [4100, camel]] as Frame[];
  })(), { vb: "-12 30 124 74" }),

  "PLYO/BODY_WEIGHT_JUMP_SQUAT": side([
    [0, STAND], [900, p({ ha: [26, 60], hb: [28, 60] }, SQUAT)],
    [1200, p({ h: [46, 36], a: [45, 79], b: [48, 79], ta: [4, 8], tb: [4, 8], ha: [58, -4], hb: [60, -3] })],
    [1500, p({ h: [38, 66], ha: [70, 52], hb: [72, 53] }, SQUAT)], [2000, STAND], [2700, STAND],
  ], { vb: "0 -20 100 122" }),
  "PLYO/ALTERNATING_JUMP_LUNGE": side((() => {
    const air = p({ h: [50, 48], a: [57, 84], b: [45, 84], ta: TOE, tb: TOE, ha: [52, 47], hb: [54, 47] });
    const other = swap(SPLIT);
    return [[0, SPLIT], [350, air], [700, other], [1500, other], [1850, swap(air)], [2200, SPLIT], [3000, SPLIT]] as Frame[];
  })()),
  "PLYO/LATERAL_PLYO_SQUATS": front((() => {
    const air = p({ h: [50, 55], a: [58, 87], b: [42, 87], ha: [60, 46], hb: [40, 46] }, FRONT);
    const right = by(SQUAT_F, 44);
    return [[0, SQUAT_F], [350, air], [700, right], [1400, right], [1750, air], [2100, SQUAT_F], [2800, SQUAT_F]] as Frame[];
  })()),
  "PLYO/LATERAL_LEAP_AND_HOP": front((() => {
    const hop = by(LEAP_LAND, 0, -10);
    const back = mirror(LEAP_LAND, 50), backHop = mirror(hop, 50), airBack = mirror(LEAP_AIR, 50);
    return [[0, LEAP], [450, LEAP_AIR], [850, LEAP_LAND], [1300, LEAP_LAND], [1550, hop], [1800, LEAP_LAND], [2300, LEAP_LAND],
      [2750, airBack], [3150, back], [3600, back], [3850, backHop], [4100, back], [4500, LEAP]] as Frame[];
  })()),

  "SQUAT/AIR_SQUAT": side([[0, STAND], [2600, SQUAT], [2900, SQUAT], [3500, STAND], [4100, STAND]]),
  "SQUAT/PARTIAL_SINGLE_LEG_SQUAT": side(rep(one, p({ h: [39, 60], t: -68, hd: -80, b: [72, 83], ha: [76, 42], hb: [77, 43] }), 1300, 300, 1000)),
  "SQUAT/SINGLE_LEG_BENCH_SQUAT": side(rep(one, p({ h: [27, 69], t: -50, hd: -70, b: [68, 80], ha: [73, 47], hb: [74, 48] }), 1600, 300, 1200), { box: [6, 76, 24, 21] }),
  "SQUAT/PISTOL_SQUAT": side(rep(one, p({ h: [33, 82], t: -48, hd: -65, b: [76, 87], ha: [80, 63], hb: [81, 64] }), 1800, 400, 1300)),
  "SQUAT/SUMO_SQUAT": front(rep(
    p({ h: [50, 54], a: [72, 94], b: [28, 94], ta: [6, 1], tb: [-6, 1], ha: [53, 46], hb: [47, 46] }, FRONT),
    p({ h: [50, 73], a: [72, 94], b: [28, 94], ta: [6, 1], tb: [-6, 1], ha: [53, 64], hb: [47, 64] }, FRONT), 1500, 400, 1100)),
  "SQUAT/STAGGERED_SQUAT": side(rep(
    p({ h: [43, 50.8], a: [48, 94], b: [32, 92], tb: [6, 4], ha: [44, 50], hb: [46, 50] }),
    p({ h: [32, 72], t: -56, hd: -75, a: [48, 94], b: [32, 92], tb: [6, 4], ha: [74, 46], hb: [76, 47] }), 1500, 300, 1000)),

  "SQUAT/GOBLET_SQUAT": side((() => {
    const [up, down] = [chest(STAND), chest(p({ t: -62, hd: -80 }, SQUAT))];
    return [[0, up], [1700, down], [2000, down], [2700, up], [3200, up]] as Frame[];
  })(), DB),
  "SQUAT/BARBELL_BACK_SQUAT": side((() => {
    const [up, down] = [racked(STAND), racked(p({ t: -60, hd: -72 }, SQUAT))];
    return [[0, up], [1700, down], [2000, down], [2800, up], [3300, up]] as Frame[];
  })(), { load: { kind: "barbell", at: "shoulder" }, vb: "0 -8 100 110" }),
  "SQUAT/DUMBBELL_SPLIT_SQUAT": side(rep(
    chest(p({ h: [48, 55], a: [66, 94], b: [30, 90], tb: [4, 6] })), chest(p({ h: [49, 72], a: [66, 94], b: [30, 90], tb: [4, 6] })), 1500, 300, 1000), DB),
  "LUNGE/DUMBBELL_BULGARIAN_SPLIT_SQUAT": side(rep(
    chest(p({ h: [52, 54], a: [60, 94], b: [22, 73], tb: [-5, 2] })), chest(p({ h: [47, 70], t: -80, a: [60, 94], b: [22, 73], tb: [-5, 2] })), 1500, 300, 1000),
    { ...DB, box: [4, 77, 24, 20] }),
  "SQUAT/DUMBBELL_STEP_UP": side(stepUp.map(([t, q]) => [t, chest(q)] as Frame), { ...DB, vb: "0 -28 104 130", box: [54, 77, 40, 20] }),
  "DEADLIFT/SINGLE_LEG_ROMANIAN_DEADLIFT_WITH_DUMBBELL": side((() => {
    const up = p({ ha: [49, 48], hb: [50, 48] });
    const half = p({ h: [44, 51], t: -49, hd: -52, b: [14, 83], tb: [2, 7], ha: [62, 56], hb: [63, 56] });
    const low = p({ h: [42, 51.5], t: -8, hd: -5, a: [46, 94], b: [-1, 53], tb: [-2, 7], ha: [71, 75], hb: [72, 75] });
    return [[0, up], [900, half], [1800, low], [2100, low], [2700, half], [3300, up], [3700, up]] as Frame[];
  })(), { ...DB, swing: true, vb: "-12 -4 112 106" }),
  "HIP_RAISE/KETTLEBELL_SWING": side((() => {
    const back = p({ h: [36, 58], t: -20, hd: -25, a: [48, 94], b: [51, 94], ha: [42, 66], hb: [43, 66] });
    const top = p({ h: [48, 50.2], a: [48, 94], b: [51, 94], ha: [77, 24], hb: [77, 25] });
    return [[0, back], [600, top], [850, top], [1500, back], [1650, back]] as Frame[];
  })(), { load: { kind: "kettlebell" } }),
  "DEADLIFT/BARBELL_DEADLIFT": side(rep(
    p({ h: [33, 70], t: -36, hd: -40, a: [48, 94], b: [50, 94], ha: [57, 79.5], hb: [58, 79.5] }),
    p({ h: [47, 50.2], a: [48, 94], b: [50, 94], ha: [51, 47.5], hb: [52, 47.5] }), 1000, 500, 1500), { load: { kind: "barbell" } }),
  "HIP_RAISE/BARBELL_HIP_THRUST_ON_FLOOR": side(rep(
    p({ ha: [45, 83], hb: [46, 83] }, BRIDGE_DOWN), p({ ha: [40, 71], hb: [41, 71] }, BRIDGE), 1000, 1000, 1200), { ...LOW, elbow: [1, 1], load: { kind: "barbell", at: "hip" } }),
  "LEG_CURL/BAND_GOOD_MORNING": side(rep(racked(STAND), racked(p({ h: [36, 54], t: -15, hd: -12 })), 1500, 300, 1100), { band: ["foot", "shoulder"] }),
  "CALF_RAISE/SINGLE_LEG_STANDING_DUMBBELL_CALF_RAISE": side(rep(
    p({ hb: [36, 47] }, calfOne(CALF_DOWN, 84)), p({ hb: [36, 39] }, calfOne(CALF_UP, 76)), 1300, 600, 1500),
    { vb: "0 -10 100 122", g: 106, box: [51, 94, 26, 12], wall: 76, load: { kind: "dumbbell", at: "far" } }),
  "ROW/DUMBBELL_ROW": side((() => {
    const low = p({ h: [40, 54], t: -12, hd: -8, a: [38, 94], b: [56, 94], ha: [70, 76], hb: [56, 71] });
    return rep(low, p({ ha: [56, 58] }, low), 900, 400, 1300);
  })(), DB),
  "HYPEREXTENSION/ONE_ARM_ROW_WITH_BAND": side((() => {
    const out = p({ h: [40, 52], a: [48, 94], b: [32, 92], tb: [6, 4], ha: [68, 29], hb: [40, 51] });
    return rep(out, p({ ha: [48, 36] }, out), 900, 500, 1300);
  })(), { wall: 93, band: [[93, 30], "hand"] }),
  "HIP_STABILITY/BAND_SIDE_LYING_LEG_RAISE": front(rep(ONSIDE, p({ a: [92, 67] }, ONSIDE), 1000, 300, 1600), { swing: true, vb: "-14 30 122 74", band: "ankles" }),
  "HIP_STABILITY/LATERAL_WALKS_WITH_BAND_AT_ANKLES": front(sideWalk, { band: "ankles", vb: "-4 -4 100 106" }),
  "PULL_UP/BAND_ASSISTED_CHIN_UP": front(rep(HANG_F, PULL_UP, 1200, 400, 1800), { ...BAR_FRONT, band: [[50, 7], "foot"] }),
  "SHOULDER_STABILITY/FLOOR_I_RAISE": side(rep(PRONE, p({ ha: [102, 78], hb: [102, 79] }, PRONE), 900, 900, 1300), { vb: "-8 34 122 70" }),

  "LUNGE/LUNGE": side([[0, lungeStand], [600, LUNGE_MID], [1500, LUNGE], [1800, LUNGE], [2500, LUNGE_MID], [3000, lungeStand], [3500, lungeStand]]),
  "LUNGE/WALKING_LUNGE": side(walk, { vb: "-6 -4 116 106" }),
  "LUNGE/SIDE_LUNGE": front(sideLunge),
  "SQUAT/STEP_UP": side(stepUp, { vb: "0 -28 104 130", box: [54, 77, 40, 20] }),
  "SQUAT/BOX_STEP_SQUAT": side(stepDown, { vb: "0 -24 100 126", box: [8, 81, 44, 16] }),

  "HIP_RAISE/HIP_RAISE": side(rep(BRIDGE_DOWN, BRIDGE, 1000, 1000, 1000), LOW),
  "HIP_RAISE/MARCHING_HIP_RAISE": side(sides(BRIDGE, p({ a: [64, 56], ta: [6, 3] }, BRIDGE), p({ b: [65, 57], tb: [6, 3] }, BRIDGE)), LOW),
  "HIP_RAISE/SINGLE_LEG_HIP_RAISE": side(rep(ONE_DOWN, ONE_UP, 1000, 1000, 1000), LOW),
  "HIP_RAISE/SINGLE_LEG_HIP_RAISE_WITH_FOOT_ON_BENCH": side(rep(CHAIR_DOWN, p({ h: [46, 79], t: 154, b: [73, 45] }, CHAIR_DOWN), 1100, 700, 1500), { ...LOW, box: [70, 77, 28, 20] }),
  "LEG_CURL/SLIDING_LEG_CURL": side(rep(CURL_IN, CURL_OUT, 1800, 200, 1200), LOW),
  "LEG_CURL/SINGLE_LEG_SLIDING_LEG_CURL": side(rep(p({ b: [83, 53] }, CURL_IN), p({ b: [86, 63] }, CURL_OUT), 1800, 200, 1200), LOW),

  "CALF_RAISE/STANDING_CALF_RAISE": side(rep(CALF_DOWN, CALF_UP, 1300, 600, 1500), { vb: "0 -10 100 122", g: 106, box: [51, 94, 34, 12] }),
  "CALF_RAISE/SINGLE_LEG_STANDING_CALF_RAISE": side(rep(calfOne(CALF_DOWN, 84), calfOne(CALF_UP, 76), 1300, 600, 1500), { vb: "0 -10 100 122", g: 106, box: [51, 94, 26, 12], wall: 76 }),
  "CALF_RAISE/SINGLE_LEG_BENT_KNEE_CALF_RAISE": side(rep(BENT, p({ h: [41, 48], a: [47, 86], ta: [9, 10], b: [27, 76], hb: [43, 47] }, BENT), 900, 500, 1200), { wall: 72 }),

  "PLANK/KNEELING_PLANK": side(held(KNEELING), { ...PLANKING, knee: [-1, -1] }),
  "PLANK/PLANK": side(held(PLANK), PLANKING),
  "PLANK/PLANK_WITH_LEG_LIFT": side(sides(PLANK, p({ a: [100, 75], ta: [4, 4] }, PLANK), p({ b: [100, 76], tb: [4, 4] }, PLANK)), PLANKING),
  "PLANK/WIDE_STANCE_PLANK_WITH_OPPOSITE_ARM_AND_LEG_LIFT": side(sides(PLANK,
    p({ ha: [-1, 71], b: [100, 76], tb: [4, 4] }, PLANK), p({ hb: [-1, 72], a: [100, 75], ta: [4, 4] }, PLANK), 1000), { ...PLANKING, vb: "-12 30 122 74" }),

  "HIP_STABILITY/DEAD_BUG": side(sides(BUG, p({ a: [96, 87], hb: [-4, 85] }, BUG), p({ b: [96, 87], ha: [-4, 85] }, BUG), 1200), LOW),
  "HYPEREXTENSION/HOLLOW_HOLD_AND_ROLL": side((() => {
    const tip = p({ h: [50, 87], c: 0, ta: [7, 0], tb: [7, 0] }, HOLLOW);
    return [[0, HOLLOW], [1400, HOLLOW], [1800, tip], [2200, OVER], [3600, OVER], [4000, tip], [4400, HOLLOW]] as Frame[];
  })(), LOW),
  "CRUNCH/MCGILL_CURL_UP": side(rep(CURLUP, p({ t: 189, hd: 208 }, CURLUP), 900, 1200, 1000), { ...LOW, elbow: [1, 1] }),
  "CRUNCH/HOLLOW_ROCK": side([[0, turned(HOLLOW, [50, 62], 9)], [700, turned(HOLLOW, [50, 62], -9)], [1400, turned(HOLLOW, [50, 62], 9)]], { vb: "-14 26 128 78" }),
  "LEG_RAISE/LYING_STRAIGHT_LEG_RAISE": side(rep(p({ a: [89, 86], b: [89, 87] }, LYING_LEGS),
    p({ a: [47, 48.5], b: [49, 48.5], ta: [7, -1], tb: [7, -1] }, LYING_LEGS), 1200, 300, 2200), { ...LOW, swing: true }),
  "LEG_RAISE/HANGING_KNEE_RAISE": side(rep(HANGING, p({ h: [47, 66.5], t: -86, a: [60, 82], b: [61, 83], ta: [6, 3], tb: [6, 3] }, HANGING), 1000, 300, 2000), BAR_SIDE),
  "LEG_RAISE/HANGING_LEG_RAISE": side(rep(HANGING,
    p({ h: [47, 66.5], t: -86, a: [90, 66], b: [90, 68], ta: [4, -6], tb: [4, -6] }, HANGING), 1200, 300, 2200), { ...BAR_SIDE, swing: true }),

  "PULL_UP/JUMPING_PULL_UPS": side(jumpPull, { vb: HANG, g: 118, bar: [52, 57, 21] }),
  "PULL_UP/CHIN_UP": front(rep(HANG_F, PULL_UP, 1200, 400, 1800), BAR_FRONT),
  "PULL_UP/PULL_UP": front(rep(p({ ...WIDE, h: [50, 64.5], a: [54, 107.5], b: [46, 107.5] }, HANG_F), p(WIDE, PULL_UP), 1200, 400, 1800), BAR_FRONT),

  "PLANK/SIDE_PLANK": front([[0, SPLANK_LOW], [900, SPLANK], [2400, by(SPLANK, 0, -0.5)], [4000, SPLANK], [4800, SPLANK_LOW]], LOW),
  "PLANK/SIDE_PLANK_WITH_LEG_LIFT": front(rep(SPLANK, p({ a: [92, 54] }, SPLANK), 900, 400, 1200), { ...LOW, swing: true }),
  "PLANK/SIDE_PLANK_WITH_FEET_ON_BENCH": front([[0, p({ h: [53.5, 74.5], t: 189.6 }, SPLANK_CHAIR)], [900, SPLANK_CHAIR], [4000, SPLANK_CHAIR], [4800, p({ h: [53.5, 74.5], t: 189.6 }, SPLANK_CHAIR)]], { ...LOW, box: [84, 77, 24, 20] }),

  "HYPEREXTENSION/KNEELING_SUPERMAN": side(sides(FOURS, p({ ha: [100, 58], b: [-1, 66], tb: [-7, 2] }, FOURS), p({ hb: [100, 59], a: [-1, 65], ta: [-7, 2] }, FOURS), 1100), { vb: "-12 30 124 74" }),
  "HYPEREXTENSION/BACK_EXTENSION_WITH_OPPOSITE_ARM_AND_LEG_REACH": side(sides(PRONE, p({ ha: [103, 81], b: [4.5, 81] }, PRONE), p({ hb: [103, 82], a: [4.5, 80] }, PRONE), 900), { vb: "-8 34 122 70" }),
  "HYPEREXTENSION/SUPERMAN_FROM_FLOOR": side(rep(PRONE, p({ t: -13, hd: -18, a: [4.5, 80], b: [4.5, 81], ha: [102, 74], hb: [102, 75], c: 3 }, PRONE), 900, 800, 1000), { vb: "-8 34 122 70" }),

  "HIP_STABILITY/SIDE_LYING_LEG_RAISE": front(rep(ONSIDE, p({ a: [87, 57] }, ONSIDE), 1000, 300, 1600), { swing: true, vb: "-14 30 122 74" }),
  "HIP_STABILITY/FIRE_HYDRANT_KICKS": front((() => {
    const up = p({ a: [76, 65], ta: [0, 1] }, HYDRANT), kick = p({ a: [95, 60], la: ONE, ta: [2, 5] }, HYDRANT);
    return [[0, HYDRANT], [800, up], [1000, up], [1600, kick], [1900, kick], [2500, up], [3300, HYDRANT], [3700, HYDRANT]] as Frame[];
  })(), { vb: "0 30 110 74" }),
  "HIP_STABILITY/INNER_THIGH_LIFT": front(rep(p({ a: [66, 93], ta: [6, 2] }, ONSIDE), p({ a: [66, 93], ta: [6, 2], b: [92, 78] }, ONSIDE), 900, 400, 1500), { vb: "-14 30 122 74" }),

  "PUSH_UP/INCLINE_PUSH_UP": side((() => {
    const at = (deg: number) => straight([12, 93], pol([12, 93], deg, 73.8), { ta: [4, 3], tb: [4, 3], ha: [82, 69], hb: [84, 69] });
    return pushing(at(-39), at(-28));
  })(), { vb: "0 10 106 92", box: [76, 74, 26, 23] }),
  "PUSH_UP/PUSH_UP": side(pushing(push([8, 91], 65, [78, 93.5]), push([8, 91], 85, [78, 93.5])), LOW),
  "PUSH_UP/DECLINE_PUSH_UP": side(pushing(push([10, 72], 65, [83, 93.5]), push([10, 72], 85, [83, 93.5])), { ...LOW, box: [-4, 78, 22, 19] }),
  "SHOULDER_STABILITY/FLOOR_Y_RAISE": side(rep(PRONE, p({ ha: [101, 78], hb: [102, 80] }, PRONE), 900, 600, 1300), { vb: "-8 34 122 70" }),
  "SHOULDER_STABILITY/FLOOR_T_RAISE": front(rep(TEE, p({ ha: [84, 73], hb: [16, 73] }, TEE), 900, 600, 1300), { vb: "0 34 100 70", legs: false }),
};

// ---- posing ----

const mix = (a: number, b: number, f: number) => a + (b - a) * f;

/** The pose at `ms` of the loop. */
export function poseAt(f: Figure, ms: number): Pose {
  const end = f.k[f.k.length - 1][0];
  const t = ((ms % end) + end) % end;
  let i = 1;
  while (i < f.k.length - 1 && t > f.k[i][0]) i++;
  const [[t0, a], [t1, b]] = [f.k[i - 1], f.k[i]];
  const u = Math.min(1, Math.max(0, (t - t0) / (t1 - t0)));
  const s = u * u * (3 - 2 * u);
  const q = Object.fromEntries(Object.entries(a).map(([key, v]) => {
    const w = b[key as keyof Pose];
    return [key, typeof v === "number" ? mix(v, w as number, s) : [mix(v[0], (w as V)[0], s), mix(v[1], (w as V)[1], s)]];
  })) as unknown as Pose;
  if (f.swing) {
    const foot = (k: "a" | "b"): V => {
      const [v, w] = [a, b].map((x) => [x[k][0] - x.h[0], x[k][1] - x.h[1]]);
      const deg = (x: number[]) => (Math.atan2(x[1], x[0]) * 180) / Math.PI;
      return pol(q.h, mix(deg(v), deg(w), s), mix(Math.hypot(...v), Math.hypot(...w), s));
    };
    [q.a, q.b] = [foot("a"), foot("b")];
  }
  return q;
}

/** The joint between two points, for bones of l and m bending to the side `s`. */
function joint(p0: V, q: V, l: number, m: number, s: number): V {
  let [x, y] = [q[0] - p0[0], q[1] - p0[1]];
  let d = Math.hypot(x, y) || 1;
  [x, y] = [x / d, y / d];
  d = Math.min(d, l + m - 0.01);
  const u = (l * l - m * m + d * d) / (2 * d);
  // A limb almost at full stretch is meant straight: the bend comes in gradually below that.
  const bend = Math.min(1, (1 - d / (l + m)) / 0.08);
  const v = Math.sqrt(Math.max(0, l * l - u * u)) * s * bend;
  return [p0[0] + x * u + y * v, p0[1] + y * u - x * v];
}

export interface Limb { from: V; mid: V; to: V; /** The bones' lengths together. */ reach: number }
export interface Body { shoulder: V; head: V; legs: [Limb, Limb]; arms: [Limb, Limb]; toes: [V, V]; hips: [V, V]; shoulders: [V, V] }

export function solve(f: Figure, q: Pose): Body {
  const shoulder = pol(q.h, q.t, TRUNK * q.tl);
  const [w, n] = f.view === "front" ? [SHOULDERS, HIPS] : [0, 0];
  const u = pol([0, 0], q.t, 1);
  const off = (c: V, by: number): V => [c[0] - u[1] * by, c[1] + u[0] * by];
  const shoulders: [V, V] = [off(shoulder, w), off(shoulder, -w)];
  const hips: [V, V] = [off(q.h, n), off(q.h, -n)];
  // A joint that would dip through the floor rests on it: it points at the viewer a little.
  const limb = (from: V, to: V, l: number, m: number, s: number): Limb => {
    const mid = joint(from, to, l, m, s);
    return { from, mid: [mid[0], Math.min(mid[1], f.g - 3)], to, reach: l + m };
  };
  return {
    shoulder, head: pol(shoulder, q.hd, HEAD * q.hl), hips, shoulders,
    legs: [limb(hips[0], q.a, THIGH * q.la[0], SHIN * q.la[1], f.knee[0]), limb(hips[1], q.b, THIGH * q.lb[0], SHIN * q.lb[1], f.knee[1])],
    arms: [limb(shoulders[0], q.ha, ARM * q.aa[0], ARM * q.aa[1], f.elbow[0]), limb(shoulders[1], q.hb, ARM * q.ab[0], ARM * q.ab[1], f.elbow[1])],
    toes: [add(q.a, ...q.ta), add(q.b, ...q.tb)],
  };
}

// ---- drawing ----

const n1 = (v: number) => v.toFixed(1);
const line = (cls: string, w: number, ...pts: V[]) => `<polyline class="${cls}" stroke-width="${w}" points="${pts.map((x) => `${n1(x[0])},${n1(x[1])}`).join(" ")}"/>`;

/** A weight held at `at`, the bar seen from its end. */
function weight(kind: "dumbbell" | "kettlebell" | "barbell", [x, y]: V): string {
  const disc = (cy: number, r: number, cls = "weight") => `<circle class="${cls}" cx="${n1(x)}" cy="${n1(cy)}" r="${r}"/>`;
  if (kind === "barbell") return disc(y, 11) + disc(y, 2.5, "hub");
  if (kind === "kettlebell") return line("grip", 2.4, [x - 3.5, y + 5], [x - 3, y], [x + 3, y], [x + 3.5, y + 5]) + disc(y + 9, 6);
  return `<rect class="weight" x="${n1(x - 8)}" y="${n1(y - 4)}" width="5.5" height="8" rx="1.6"/><rect class="weight" x="${n1(x + 2.5)}" y="${n1(y - 4)}" width="5.5" height="8" rx="1.6"/>` + line("grip", 2.4, [x - 4, y], [x + 4, y]);
}

/** The figure's SVG content at `ms`; colours come from the classes near, far, body and prop. */
export function drawFigure(f: Figure, ms: number): string {
  const q = poseAt(f, ms);
  const b = solve(f, q);
  const [x, , w] = f.vb.split(" ").map(Number);
  const leg = (i: 0 | 1, cls: string) => (f.legs === false ? "" : line(cls, 7, b.legs[i].from, b.legs[i].mid, b.legs[i].to) + line(cls, 4.5, b.legs[i].to, b.toes[i]));
  const arm = (i: 0 | 1, cls: string) => line(cls, 5, b.arms[i].from, b.arms[i].mid, b.arms[i].to);
  const mid = pol([(q.h[0] + b.shoulder[0]) / 2, (q.h[1] + b.shoulder[1]) / 2], q.t + 90, 2 * q.c);
  const trunk = f.view === "front"
    ? `<path class="body fill" stroke-width="6" d="M${[b.shoulders[0], b.hips[0], b.hips[1], b.shoulders[1]].map((v) => `${n1(v[0])} ${n1(v[1])}`).join("L")}Z"/>`
    : `<path class="body" stroke-width="10" d="M${n1(q.h[0])} ${n1(q.h[1])}Q${n1(mid[0])} ${n1(mid[1])} ${n1(b.shoulder[0])} ${n1(b.shoulder[1])}"/>`;
  const props = `<path class="floor" d="M${x + 3} ${f.g + 1}H${x + w - 3}"/>`
    + (f.box ? `<rect class="prop" x="${f.box[0]}" y="${f.box[1]}" width="${f.box[2]}" height="${f.box[3]}" rx="2"/>` : "")
    + (f.wall != null ? `<rect class="prop" x="${f.wall}" y="0" width="5" height="${f.g}" rx="2"/>` : "")
    + (f.bar ? `<path class="bar" d="M${f.bar[0]} ${f.bar[2]}H${f.bar[1]}"/>` : "");
  const near = b.arms[0].to, foot = b.legs[0].to;
  const spot = { hand: near, far: b.arms[1].to, shoulder: add(b.shoulder, -4, -1), hip: add(q.h, 0, -11) }[f.load?.at ?? "hand"];
  const load = f.load ? weight(f.load.kind, spot) : "";
  const behind = f.load?.at === "far" || f.load?.at === "shoulder";
  const band = !f.band ? "" : f.band === "ankles" ? line("band", 2.2, foot, b.legs[1].to)
    : line("band", 2.2, f.band[0] === "foot" ? add(foot, 3, 1) : f.band[0], { hand: near, shoulder: b.shoulder, foot }[f.band[1]]);
  const head = `<circle class="body fill" cx="${n1(b.head[0])}" cy="${n1(b.head[1])}" r="6.5" stroke="none"/>`;
  // Lying on the side, the lower arm is behind.
  const upright = Math.abs(q.t + 90) < 45;
  const back = props + (behind ? load : ""), over = band + (behind ? "" : load);
  return (f.view === "front"
    ? back + leg(1, "near") + leg(0, "near") + (upright ? "" : arm(1, "near")) + trunk + head + (upright ? arm(1, "near") : "") + arm(0, "near")
    : back + arm(1, "far") + leg(1, "far") + trunk + leg(0, "near") + head + arm(0, "near")) + over;
}
