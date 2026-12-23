<script lang="ts">
  // The bike drawn with each part shaded by wear; the due part is named. The list next to it says the same in words.
  import { MAP_PARTS, duePart, type MapPart, type PartWear, type Wear } from "./bikeMap";
  import { cogPath } from "./cog";

  let { wear, flatBar = false }: { wear: Record<MapPart, PartWear>; flatBar?: boolean } = $props();

  const COLOR: Record<Wear, string> = {
    due: "var(--warn)", over: "var(--primary)", under: "color-mix(in srgb, var(--primary) 45%, var(--low))", none: "var(--highest)",
  };
  const WORDS: Record<Wear, string> = { due: "due now", over: "over half worn", under: "under half worn", none: "" };
  const NAMES: Record<MapPart, string> = {
    rearTyre: "rear tyre", frontTyre: "front tyre", chain: "chain", cassette: "cassette", chainring: "chainring", barTape: "bar tape", saddle: "saddle",
  };
  /** From where the label's line leaves the part: down to the text, or up to it for the top parts. */
  const FROM: Record<MapPart, [number, number]> = {
    rearTyre: [150, 386], frontTyre: [520, 386], chain: [250, 328], cassette: [150, 292], chainring: [305, 324], barTape: [484, 84], saddle: [250, 68],
  };
  const c = (p: MapPart) => COLOR[wear[p].wear];
  const due = $derived(duePart(wear));
  const up = $derived(due === "barTape" || due === "saddle");
  const label = $derived.by(() => {
    const said = MAP_PARTS.filter((p) => wear[p].wear !== "none").map((p) => `${NAMES[p]} ${WORDS[wear[p].wear]}`);
    return said.length ? `Bike map: ${said.join(", ")}` : "Bike map: no part has a maintenance task yet";
  });
  const spokes = (cx: number) => Array.from({ length: 16 }, (_, k) =>
    `M${cx} 270L${(cx + 98 * Math.cos((k * Math.PI) / 8)).toFixed(1)} ${(270 + 98 * Math.sin((k * Math.PI) / 8)).toFixed(1)}`).join("");
</script>

<svg viewBox="16 30 640 392" role="img" aria-label={label}>
  <path d={spokes(150) + spokes(520)} stroke="var(--line)" stroke-width="1.5" />
  <g fill="none" stroke-linecap="round" stroke-linejoin="round">
    <circle cx="150" cy="270" r="108" stroke={c("rearTyre")} stroke-width="13" />
    <circle cx="520" cy="270" r="108" stroke={c("frontTyre")} stroke-width="13" />
    <g stroke="var(--outline)">
      <path d="M150 270 266 138 305 284Z" stroke-width="10" />
      <path d="M262 126 458 130 305 284Z" stroke-width="14" />
      <path d="M452 108 466 162Q486 220 520 270" stroke-width="12" />
      <path d="M262 126 250 82" stroke-width="9" />
    </g>
    <path d="M216 78H284" stroke={c("saddle")} stroke-width="15" />
    <path d={flatBar ? "M452 104 447 90M428 88H474" : "M453 104 450 92H494Q526 94 518 122 510 142 486 140"} stroke={c("barTape")} stroke-width="11" />
    <path d="M150 253 305 251M148 286Q168 322 190 318L305 317" stroke={c("chain")} stroke-width="7" stroke-dasharray="2 9" />
  </g>
  <path d={cogPath(150, 270, 19, 2.5, 12)} fill={c("cassette")} />
  <path d={cogPath(305, 284, 35, 2.5, 20)} fill={c("chainring")} />
  <circle cx="305" cy="284" r="21" fill="var(--low)" />
  <path d="M305 284 338 340M322 340H354" stroke="var(--text)" stroke-width="9" stroke-linecap="round" fill="none" />
  <circle cx="305" cy="284" r="7" fill="var(--text)" />
  <circle cx="520" cy="270" r="9" fill="var(--outline)" />
  {#if due}
    {@const [x, y] = FROM[due]}
    <path d="M{x} {y}V{up ? y - 12 : 394}" stroke="var(--warn)" stroke-width="2.5" stroke-linecap="round" />
    <text {x} y={up ? y - 18 : 414} text-anchor="middle">{wear[due].component?.name}: {wear[due].task?.name}</text>
  {/if}
</svg>

<style>
  svg { display: block; width: 100%; height: 100%; }
  text { fill: var(--text); font-size: 17px; font-weight: 600; }
</style>
