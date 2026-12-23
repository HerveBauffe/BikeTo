// Double-press confirmation for risky controller actions (D-52). Pure, with an injectable clock.

export const CONFIRM_WINDOW_MS = 1500;

export interface Confirm<K> {
  /** Register a press of `key`. Returns true when it confirms an armed press (execute it);
   *  false when it only arms (or re-arms, after another key or a timeout). */
  press(key: K): boolean;
  /** The armed key, or null once the window has passed. */
  armed(): K | null;
  /** Forget any armed key (other action, menu opened). */
  disarm(): void;
}

export function createConfirm<K>(windowMs = CONFIRM_WINDOW_MS, now: () => number = Date.now): Confirm<K> {
  let key: K | null = null;
  let at = 0;
  const live = () => key !== null && now() - at <= windowMs;
  return {
    press(k) {
      if (live() && key === k) {
        key = null;
        return true;
      }
      key = k;
      at = now();
      return false;
    },
    armed: () => (live() ? key : null),
    disarm() {
      key = null;
    },
  };
}
