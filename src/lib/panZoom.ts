// Charts that scroll sideways: one finger (or the mouse) drags through time, two fingers, or Ctrl and
// the wheel, zoom, and a trackpad or Shift and the wheel scroll. A press without moving is a tap.
// Used as an attachment: `<svg {@attach panZoom({…})}>`.
import { clampWindow, panWindow, zoomWindow, type FitWindow } from "./dashboardView";

/** A chart moves this much per px of the wheel: at 1, a thumb wheel runs through months at a touch. */
const WHEEL_SPEED = 1 / 3;

/** Sideways movement of a wheel event in px, positive towards later; 0 for a page scroll or a zoom. */
export function sidewaysPx(e: Pick<WheelEvent, "deltaX" | "deltaY" | "deltaMode" | "shiftKey" | "ctrlKey" | "metaKey">): number {
  if (e.ctrlKey || e.metaKey) return 0;
  const d = e.shiftKey && !e.deltaX ? e.deltaY : Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : 0;
  return d * WHEEL_SPEED * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1);
}

/** An attachment: `on` gets each sideways movement of the wheel or the trackpad. */
export const onSideways = (on: (px: number) => void) => (el: Element) => {
  const wheel = (ev: Event) => {
    const px = sidewaysPx(ev as WheelEvent);
    if (!px) return;
    ev.preventDefault(); // else the browser may go back a page
    on(px);
  };
  el.addEventListener("wheel", wheel, { passive: false });
  return () => el.removeEventListener("wheel", wheel);
};

/** One page per gesture, for `onSideways`: a trackpad goes on sending movement after the fingers left. */
export function pager(turn: (dir: 1 | -1) => void): (px: number) => void {
  let sum = 0;
  let turned = false;
  let idle: ReturnType<typeof setTimeout> | undefined;
  return (px) => {
    clearTimeout(idle);
    idle = setTimeout(() => {
      sum = 0;
      turned = false;
    }, 300);
    if (turned) return;
    sum += px;
    if (Math.abs(sum) < 60) return;
    turned = true;
    turn(sum > 0 ? 1 : -1);
  };
}

/** Whether a finger's movement is a sideways swipe, and which way: 1 = towards later. */
export const swipeDir = (dx: number, dy: number): 1 | -1 | 0 =>
  Math.abs(dx) > 50 && Math.abs(dx) > 2 * Math.abs(dy) ? (dx < 0 ? 1 : -1) : 0;

export interface PanZoom {
  /** What is shown, out of `total` points. */
  view: () => { win: FitWindow; total: number };
  /** The plot inside the element: its left edge and width, in px. */
  plot: () => { left: number; width: number };
  onview: (w: FitWindow) => void;
  /** A tap, the mouse passing over, or a drag when everything is in view: px from the element's left. */
  onpoint: (px: number) => void;
  /** The fewest points in view; missing = no zoom. */
  min?: number;
  /** Move by whole points (bars). */
  snap?: boolean;
}

export const panZoom = (o: PanZoom) => (node: Element) => {
  const el = node as SVGSVGElement;
  const fingers = new Map<number, number>();
  let start: { win: FitWindow; mid: number; gap: number } | null = null;
  let moved = false;
  /** Wheel movement still under one bar. */
  let rest = 0;

  const middle = () => [...fingers.values()].reduce((a, b) => a + b, 0) / Math.max(1, fingers.size);
  const spread = () => {
    const [a, b] = fingers.values();
    return b == null ? 0 : Math.max(24, Math.abs(a - b));
  };
  const px = (e: MouseEvent) => e.clientX - el.getBoundingClientRect().left;
  const grab = () => (start = fingers.size ? { win: o.view().win, mid: middle(), gap: spread() } : null);
  const frac = (p: number) => Math.min(1, Math.max(0, (p - o.plot().left) / Math.max(1, o.plot().width)));
  const min = () => o.min ?? o.view().win.length;
  const inPoints = (p: number, w: FitWindow) => (p / Math.max(1, o.plot().width)) * w.length;

  const down = (e: PointerEvent) => {
    if (!fingers.size) moved = false;
    fingers.set(e.pointerId, px(e));
    el.setPointerCapture(e.pointerId);
    grab();
    if (whole() && fingers.size === 1) o.onpoint(px(e));
  };
  const whole = () => o.view().win.length >= o.view().total;
  const move = (e: PointerEvent) => {
    if (!fingers.has(e.pointerId)) {
      if (e.pointerType === "mouse") o.onpoint(px(e));
      return;
    }
    fingers.set(e.pointerId, px(e));
    if (!start) return;
    const dx = middle() - start.mid;
    if (Math.abs(dx) > 6 || fingers.size > 1) moved = true;
    if (!moved) return;
    if (fingers.size === 1 && whole()) return o.onpoint(px(e));
    const { total } = o.view();
    let w = start.win;
    if (start.gap && o.min) w = zoomWindow(w, start.gap / spread(), frac(start.mid), total, o.min);
    const by = -inPoints(dx, w);
    o.onview(panWindow(w, o.snap ? Math.round(by) : by, total, min()));
  };
  const up = (e: PointerEvent) => {
    if (!fingers.delete(e.pointerId)) return;
    if (!moved && e.type === "pointerup" && !fingers.size) o.onpoint(px(e));
    grab(); // the finger left goes on from here
  };
  const wheel = (e: WheelEvent) => {
    const { win, total } = o.view();
    if (o.min && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      return o.onview(zoomWindow(win, Math.exp(e.deltaY * 0.004), frac(px(e)), total, o.min));
    }
    const d = sidewaysPx(e);
    if (!d || whole()) return;
    e.preventDefault();
    let by = inPoints(d, win) + rest;
    rest = o.snap ? by - Math.trunc(by) : 0;
    if (o.snap) by = Math.trunc(by);
    if (by) o.onview(panWindow(win, by, total, min()));
  };
  // Not passive: two fingers are ours, else the page would scroll and take the gesture over.
  const hold = (e: TouchEvent) => o.min && e.touches.length > 1 && e.cancelable && e.preventDefault();

  const on = { pointerdown: down, pointermove: move, pointerup: up, pointercancel: up, wheel, touchstart: hold, touchmove: hold } as Record<string, (e: never) => void>;
  for (const [k, f] of Object.entries(on)) el.addEventListener(k, f as EventListener, { passive: false });
  return () => {
    for (const [k, f] of Object.entries(on)) el.removeEventListener(k, f as EventListener);
  };
};

/** `clampWindow` for a chart of bars: `length` of them, the last one at `end`. */
export const barWindow = (end: number | null, length: number, total: number): FitWindow =>
  clampWindow({ end: end ?? total - 1, length }, total, 1);
