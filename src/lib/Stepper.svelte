<script lang="ts">
  import Icon from "./Icon.svelte";

  // A number with − / + buttons and a field for
  // typing. The parent owns the value.
  let {
    label,
    value,
    format = (v: number) => String(v),
    parse = (t: string) => {
      const n = Number(t.replace(",", "."));
      return t.trim() && Number.isFinite(n) ? n : null;
    },
    onstep,
    onset,
    unit = "",
    hint = "",
    width = "3.6rem",
    row = false,
  }: {
    label: string;
    value: number;
    format?: (v: number) => string;
    parse?: (t: string) => number | null;
    onstep: (dir: 1 | -1) => void;
    onset: (v: number) => void;
    unit?: string;
    hint?: string;
    width?: string;
    /** One line: the label left, the control right. */
    row?: boolean;
  } = $props();

  function commit(e: Event) {
    const el = e.currentTarget as HTMLInputElement;
    const v = parse(el.value);
    if (v != null) onset(v);
    el.value = format(value);
  }
</script>

<div class="stepper" class:inline={row} class:bare={!unit}>
  <span class="label">{label}</span>
  <div class="row">
    <button type="button" class="pm" aria-label={`${label} down`} onclick={() => onstep(-1)}><Icon name="minus" size={18} /></button>
    <span class="field">
      <input
        type="text"
        inputmode="decimal"
        aria-label={label}
        style:width
        value={format(value)}
        onchange={commit}
        onfocus={(e) => e.currentTarget.select()}
      />
      {#if unit}<span class="unit">{unit}</span>{/if}
      {#if row && hint}<span class="unit">{hint}</span>{/if}
    </span>
    <button type="button" class="pm" aria-label={`${label} up`} onclick={() => onstep(1)}><Icon name="plus" size={18} /></button>
  </div>
  {#if hint && !row}<span class="hint muted">{hint}</span>{/if}
</div>

<style>
  .stepper { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .label { font-size: 0.9rem; color: var(--muted); }
  .row { display: flex; align-items: center; gap: 4px; }
  .pm { display: grid; place-items: center; flex: none; width: 44px; height: 44px; padding: 0; background: var(--high); }
  .field { display: inline-flex; align-items: baseline; justify-content: center; gap: 4px; }
  input { padding: 6px 2px; border-radius: 10px; background: transparent; text-align: center; font-size: 1.2rem; font-weight: 700; font-variant-numeric: tabular-nums; }
  input:hover, input:focus { background: var(--high); }
  .unit { color: var(--muted); font-size: 0.88rem; white-space: nowrap; }
  .hint { font-size: 0.82rem; text-align: center; font-variant-numeric: tabular-nums; }
  .inline { flex-direction: row; align-items: center; justify-content: space-between; gap: 12px; min-height: 60px; }
  .inline .label { color: inherit; font-size: 1rem; font-weight: 500; }
  .inline .field { min-width: 8.6rem; }
  .inline.bare input { min-width: 4.6rem; }
</style>
