// Escape closes the innermost open sheet or dialog. Plain web behaviour: a window `keydown`
// listener, with a stack so that only the topmost dialog reacts.

const stack: (() => void)[] = [];
let installed = false;

function onKey(e: KeyboardEvent) {
  if (e.key !== "Escape" || e.defaultPrevented) return;
  const top = stack.at(-1);
  if (!top) return;
  e.preventDefault();
  top();
}

/** Close the topmost dialog, as Escape does; false when none is open. */
export function closeTop(): boolean {
  const top = stack.at(-1);
  top?.();
  return !!top;
}

/** Call `close` on Escape while this dialog is the topmost. Returns the remover (use as an effect / onMount cleanup). */
export function closeOnEscape(close: () => void): () => void {
  if (!installed && typeof window !== "undefined") {
    window.addEventListener("keydown", onKey);
    installed = true;
  }
  stack.push(close);
  return () => {
    const i = stack.lastIndexOf(close);
    if (i >= 0) stack.splice(i, 1);
  };
}
