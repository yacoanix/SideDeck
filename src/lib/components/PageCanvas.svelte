<script lang="ts">
  /* The editable page: the panel preview with a layer of focusable boxes on top to select, move,
   * swap and resize elements on the grid (pointer drag or keyboard), and to add buttons in free
   * cells. Nothing changes here: the parent applies the arrangement it is given. */
  import { tick } from "svelte";
  import type { Page, Theme } from "#lib/api/config.ts";
  import {
    type Arrangement,
    type Element,
    type Rect,
    elements,
    moveElement,
    resizeElement,
    stepElement,
  } from "#lib/editor/layout.ts";
  import { PANEL_GAP, PANEL_NAV, SCREEN } from "#lib/editor/preview.ts";
  import { t } from "#lib/i18n/index.ts";
  import PagePreview from "./PagePreview.svelte";

  let {
    page,
    theme,
    selected,
    draft = null,
    flagged = [],
    onselect,
    onarrange,
    onadd,
    onremove,
    ondragbegin,
  }: {
    page: Page;
    theme: Theme;
    selected: string | null;
    /** Cell of a button that is being created. */
    draft?: { x: number; y: number } | null;
    /** Elements that miss something. */
    flagged?: string[];
    onselect: (id: string | null) => void;
    onarrange: (id: string, result: Arrangement) => void;
    onadd: (cell: { x: number; y: number }) => void;
    onremove: (id: string) => void;
    ondragbegin: () => void;
  } = $props();

  interface Press {
    id: string;
    resize: boolean;
    pointerId: number;
    target: HTMLElement;
    startX: number;
    startY: number;
    /** Cell under the pointer when it went down. */
    grab: { x: number; y: number };
    origin: Rect;
    /** Set once the pointer has travelled far enough to be a drag rather than a click. */
    drag: { rect: Rect; result: Arrangement } | null;
  }

  /** Screen pixels a pointer may wander during a click. */
  const THRESHOLD = 6;

  let width = $state(0);
  let overlay = $state<HTMLDivElement>();
  let press = $state.raw<Press | null>(null);
  let dragged = false;
  const scale = $derived(width > 0 ? width / SCREEN.width : 0.4);
  const items = $derived(elements(page));
  const drag = $derived(press?.drag ?? null);
  // Where each element is drawn while something is being dragged.
  const shown = $derived.by(() => {
    const out: [string, Rect][] = [];
    if (!press?.drag) return out;
    const { rect, result } = press.drag;
    if (result.kind === "swap") {
      for (const { id, rect: after } of elements(result.page)) {
        if (id === press.id || id === result.other) out.push([id, after]);
      }
    } else {
      // Kept inside the grid: a box outside it would add rows and columns to the preview.
      const w = Math.min(rect.w, page.columns);
      const h = Math.min(rect.h, page.rows);
      const x = Math.min(Math.max(rect.x, 0), page.columns - w);
      const y = Math.min(Math.max(rect.y, 0), page.rows - h);
      out.push([press.id, { x, y, w, h }]);
    }
    return out;
  });
  const overrides = $derived(shown.map(([id, rect]) => ({ id, rect })));
  const rectFor = (e: Element) => shown.find(([id]) => id === e.id)?.[1] ?? e.rect;
  const taken = $derived(
    new Set(
      items.map(rectFor).flatMap((rect) =>
        Array.from({ length: rect.w * rect.h }, (_, i) => {
          const x = rect.x + (i % rect.w);
          const y = rect.y + Math.floor(i / rect.w);
          return `${x},${y}`;
        }),
      ),
    ),
  );
  const free = $derived(
    Array.from({ length: page.columns * page.rows }, (_, i) => ({
      x: i % page.columns,
      y: Math.floor(i / page.columns),
    })).filter((c) => !taken.has(`${c.x},${c.y}`)),
  );

  const area = (r: Rect) => ({
    column: `${r.x + 1} / span ${r.w}`,
    row: `${r.y + 1} / span ${r.h}`,
  });

  function nameOf(id: string): string {
    const button = page.buttons.find((b) => b.id === id);
    const indicator = page.indicators.find((i) => i.id === id);
    return (indicator?.label ?? button?.label) || id;
  }

  function describe(element: Element, rect: Rect): string {
    const indicator = page.indicators.find((i) => i.id === element.id);
    return t("canvas.element", {
      kind: indicator ? t(`style.${indicator.style}`) : t("canvas.button"),
      name: nameOf(element.id),
      x: rect.x + 1,
      y: rect.y + 1,
      w: rect.w,
      h: rect.h,
    });
  }

  function dropText(result: Arrangement): string {
    if (result.kind === "swap") return t("canvas.drop.swap", { name: nameOf(result.other) });
    if (result.kind === "blocked") return t("canvas.drop.blocked");
    return result.kind === "resize" ? t("canvas.drop.resize") : t("canvas.drop.move");
  }

  /** The grid cell under a screen point; `inside` is false beyond the grid. */
  function cellAt(clientX: number, clientY: number) {
    // The overlay is scaled with the stage, so its box is in screen pixels.
    const box = (overlay as HTMLDivElement).getBoundingClientRect();
    const gap = PANEL_GAP * scale;
    const pitchX = (box.width + gap) / page.columns;
    const pitchY = (box.height + gap) / page.rows;
    return {
      x: Math.floor((clientX - box.left) / pitchX),
      y: Math.floor((clientY - box.top) / pitchY),
      pitchX,
      pitchY,
      inside:
        clientX >= box.left && clientX <= box.right && clientY >= box.top && clientY <= box.bottom,
    };
  }

  function start(event: PointerEvent, element: Element, resize: boolean) {
    dragged = false;
    if (event.button !== 0 || press) return;
    event.preventDefault();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    target.focus();
    const { x, y } = cellAt(event.clientX, event.clientY);
    press = {
      id: element.id,
      resize,
      pointerId: event.pointerId,
      target,
      startX: event.clientX,
      startY: event.clientY,
      grab: { x, y },
      origin: element.rect,
      drag: null,
    };
  }

  function move(event: PointerEvent) {
    if (!press || !overlay || event.pointerId !== press.pointerId) return;
    const dx = event.clientX - press.startX;
    const dy = event.clientY - press.startY;
    if (!press.drag && Math.hypot(dx, dy) < THRESHOLD) return;
    const element = items.find((e) => e.id === press?.id);
    if (!element) return;
    if (!press.drag) ondragbegin();
    const at = cellAt(event.clientX, event.clientY);
    const o = press.origin;
    let rect: Rect;
    let result: Arrangement;
    if (press.resize) {
      rect = {
        x: o.x,
        y: o.y,
        w: Math.max(element.min.w, o.w + Math.round(dx / at.pitchX)),
        h: Math.max(element.min.h, o.h + Math.round(dy / at.pitchY)),
      };
      result = resizeElement(page, press.id, rect);
    } else {
      rect = { x: o.x + at.x - press.grab.x, y: o.y + at.y - press.grab.y, w: o.w, h: o.h };
      const onto = items.find(
        (e) =>
          e.id !== press?.id &&
          at.x >= e.rect.x &&
          at.x < e.rect.x + e.rect.w &&
          at.y >= e.rect.y &&
          at.y < e.rect.y + e.rect.h,
      );
      result = at.inside
        ? moveElement(page, press.id, rect, onto?.id)
        : { kind: "blocked", reason: "blocked" };
    }
    press = { ...press, drag: { rect, result } };
  }

  function end(event: PointerEvent) {
    if (!press || event.pointerId !== press.pointerId) return;
    const { id, drag: done } = press;
    press = null;
    if (!done) return;
    dragged = true;
    // An impossible drop is reported by the parent and the element stays where it was.
    onarrange(id, done.result);
  }

  function cancel() {
    if (!press) return;
    const { target, pointerId, drag: was } = press;
    press = null;
    dragged = was !== null;
    if (target.hasPointerCapture(pointerId)) target.releasePointerCapture(pointerId);
  }

  /** The click that follows a drag (or a cancelled one) is not a selection. */
  function click(event: MouseEvent, id: string) {
    if (dragged && event.detail > 0) return;
    onselect(id);
  }

  function escape(event: KeyboardEvent) {
    if (event.key !== "Escape" || !press) return;
    event.preventDefault();
    event.stopPropagation();
    cancel();
  }

  const ARROWS: Record<string, [number, number]> = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1],
  };

  async function key(event: KeyboardEvent, element: Element) {
    if (event.key === "Delete") {
      event.preventDefault();
      onremove(element.id);
      return;
    }
    if (event.key === "Escape") {
      onselect(null);
      return;
    }
    const step = ARROWS[event.key];
    if (!step) return;
    event.preventDefault();
    const [dx, dy] = step;
    const { x, y, w, h } = element.rect;
    onarrange(
      element.id,
      event.shiftKey
        ? resizeElement(page, element.id, { x, y, w: w + dx, h: h + dy })
        : stepElement(page, element.id, dx, dy),
    );
    // A swap may reorder the boxes, and a moved node loses the focus.
    await tick();
    overlay?.querySelector<HTMLElement>(`[data-id="${CSS.escape(element.id)}"]`)?.focus();
  }
</script>

<svelte:window onkeydowncapture={escape} />

<div
  class="screen"
  style:aspect-ratio={`${SCREEN.width} / ${SCREEN.height}`}
  style:--s={scale}
  bind:clientWidth={width}
  role="group"
  aria-label={t("canvas.label")}
>
  <div class="stage" style:width={`${SCREEN.width}px`} style:height={`${SCREEN.height}px`}>
    <PagePreview {page} {theme} {overrides} />
    <div
      class="overlay"
      class:dragging={drag !== null}
      bind:this={overlay}
      style:top={`${PANEL_GAP}px`}
      style:left={`${PANEL_GAP}px`}
      style:right={`${PANEL_GAP}px`}
      style:bottom={`${PANEL_NAV + PANEL_GAP}px`}
      style:gap={`${PANEL_GAP}px`}
      style:grid-template-columns={`repeat(${page.columns}, minmax(0, 1fr))`}
      style:grid-template-rows={`repeat(${page.rows}, minmax(0, 1fr))`}
    >
      {#each items as item (item.id)}
        {@const rect = rectFor(item)}
        <button
          type="button"
          class="box"
          data-id={item.id}
          class:selected={selected === item.id}
          class:moving={drag !== null && press?.id === item.id}
          class:swap={drag?.result.kind === "swap" && drag.result.other === item.id}
          class:bad={drag?.result.kind === "blocked" && press?.id === item.id}
          style:grid-column={area(rect).column}
          style:grid-row={area(rect).row}
          aria-label={flagged.includes(item.id)
            ? `${describe(item, rect)}. ${t("canvas.unfinished")}`
            : describe(item, rect)}
          aria-pressed={selected === item.id}
          onclick={(e) => click(e, item.id)}
          onkeydown={(e) => key(e, item)}
          onpointerdown={(e) => start(e, item, false)}
          onpointermove={move}
          onpointerup={end}
          onpointercancel={cancel}
        >
          {#if flagged.includes(item.id)}<span class="flag" aria-hidden="true">!</span>{/if}
        </button>
        {#if selected === item.id}
          <!-- Pointer shortcut only: the keyboard resizes with Shift+arrows on the element. -->
          <span
            class="handle"
            aria-hidden="true"
            style:grid-column={area(rect).column}
            style:grid-row={area(rect).row}
            onpointerdown={(e) => start(e, item, true)}
            onpointermove={move}
            onpointerup={end}
            onpointercancel={cancel}
          ></span>
        {/if}
      {/each}
      {#each free as cell (`${cell.x},${cell.y}`)}
        {@const chosen = draft?.x === cell.x && draft.y === cell.y}
        <button
          type="button"
          class="free"
          class:selected={chosen}
          style:grid-column={cell.x + 1}
          style:grid-row={cell.y + 1}
          aria-label={t("canvas.free", { x: cell.x + 1, y: cell.y + 1 })}
          aria-pressed={chosen}
          onclick={() => onadd(cell)}
        >
          +
        </button>
      {/each}
    </div>
  </div>
  {#if drag && drag.result.kind !== "none"}
    <!-- What releasing the pointer would do; the result is announced by the parent. -->
    <div class="drop" class:bad={drag.result.kind === "blocked"} aria-hidden="true">
      {dropText(drag.result)}
    </div>
  {/if}
</div>

<style>
  .screen {
    position: relative;
    width: 100%;
    overflow: hidden;
    border-radius: 8px;
    border: 1px solid var(--color-border);
    box-sizing: content-box;
  }
  .stage {
    position: absolute;
    top: 0;
    left: 0;
    transform: scale(var(--s));
    transform-origin: 0 0;
  }
  .overlay {
    position: absolute;
    display: grid;
  }
  .overlay.dragging,
  .overlay.dragging button {
    cursor: grabbing;
  }
  button.free {
    min-width: 0;
    min-height: 0;
    padding: 0;
    background: transparent;
    border: calc(1px / var(--s)) dashed var(--color-border);
    border-radius: 10px;
    color: var(--color-muted);
    font-size: calc(18px / var(--s));
    cursor: pointer;
    opacity: 0.6;
  }
  button.free:hover,
  button.free:focus-visible,
  button.free.selected {
    opacity: 1;
    border-color: var(--color-accent);
    color: var(--color-accent);
  }
  button.free.selected {
    border: calc(2px / var(--s)) solid var(--color-accent);
  }
  button.box {
    z-index: 1;
    min-width: 0;
    min-height: 0;
    padding: 0;
    background: transparent;
    border: calc(1px / var(--s)) solid transparent;
    border-radius: 11px;
    cursor: grab;
    touch-action: none;
  }
  button.box:hover {
    border-color: var(--color-muted);
  }
  button.box.selected,
  button.box.moving {
    border: calc(2px / var(--s)) solid var(--color-accent);
  }
  button.box.swap {
    border: calc(2px / var(--s)) dashed var(--color-accent);
  }
  button.box.bad {
    border: calc(2px / var(--s)) solid var(--color-danger);
  }
  button.box:focus-visible,
  button.free:focus-visible {
    outline: calc(2px / var(--s)) dashed var(--color-text);
    outline-offset: calc(1px / var(--s));
  }
  .flag {
    display: inline-grid;
    place-items: center;
    width: calc(20px / var(--s));
    height: calc(20px / var(--s));
    border-radius: 50%;
    background: var(--color-warn);
    color: var(--color-bg);
    font-size: calc(14px / var(--s));
    font-weight: 700;
  }
  .handle {
    z-index: 2;
    align-self: end;
    justify-self: end;
    width: calc(14px / var(--s));
    height: calc(14px / var(--s));
    background: var(--color-accent);
    border: calc(2px / var(--s)) solid var(--color-bg);
    border-radius: 4px;
    box-sizing: border-box;
    cursor: nwse-resize;
    touch-action: none;
  }
  .drop {
    position: absolute;
    top: 0.5rem;
    left: 50%;
    transform: translateX(-50%);
    max-width: 90%;
    padding: 0.2rem 0.6rem;
    background: var(--color-surface);
    border: 1px solid var(--color-accent);
    border-radius: 999px;
    font-size: 0.8rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none;
  }
  .drop.bad {
    border-color: var(--color-danger);
    color: var(--color-danger);
  }
</style>
