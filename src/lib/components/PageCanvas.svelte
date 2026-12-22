<script lang="ts">
  /* The editable page: the panel preview with a layer of focusable boxes on top to select, move
   * and resize elements on the grid (pointer drag or keyboard). */
  import type { Page, Theme } from "$lib/api/config";
  import { type Element, type Rect, elements, fits } from "$lib/editor/layout";
  import { PANEL_GAP, PANEL_NAV, SCREEN } from "$lib/editor/preview";
  import { t } from "$lib/i18n";
  import PagePreview from "./PagePreview.svelte";

  let {
    page,
    theme,
    selected,
    onselect,
    onrect,
    onremove,
  }: {
    page: Page;
    theme: Theme;
    selected: string | null;
    onselect: (id: string | null) => void;
    onrect: (id: string, rect: Rect) => void;
    onremove: (id: string) => void;
  } = $props();

  interface Drag {
    id: string;
    resize: boolean;
    startX: number;
    startY: number;
    origin: Rect;
    rect: Rect;
    ok: boolean;
  }

  let width = $state(0);
  let overlay = $state<HTMLDivElement>();
  let drag = $state<Drag | null>(null);
  const scale = $derived(width > 0 ? width / SCREEN.width : 0.4);
  const items = $derived(elements(page));
  const cells = $derived(Array.from({ length: page.columns * page.rows }, (_, i) => i));
  const taken = $derived(
    new Set(
      items.flatMap(({ rect }) =>
        Array.from({ length: rect.w * rect.h }, (_, i) => {
          const x = rect.x + (i % rect.w);
          const y = rect.y + Math.floor(i / rect.w);
          return y * page.columns + x;
        }),
      ),
    ),
  );

  const area = (r: Rect) => ({
    column: `${r.x + 1} / span ${r.w}`,
    row: `${r.y + 1} / span ${r.h}`,
  });
  const rectOf = (e: Element) => (drag?.id === e.id ? drag.rect : e.rect);

  function describe(element: Element, rect: Rect): string {
    const button = page.buttons.find((b) => b.id === element.id);
    const indicator = page.indicators.find((i) => i.id === element.id);
    const kind = indicator ? t(`style.${indicator.style}`) : t("canvas.button");
    return t("canvas.element", {
      kind,
      name: (indicator?.label ?? button?.label) || element.id,
      x: rect.x + 1,
      y: rect.y + 1,
      w: rect.w,
      h: rect.h,
    });
  }

  function start(event: PointerEvent, element: Element, resize: boolean) {
    if (event.button !== 0) return;
    event.preventDefault();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    target.focus();
    onselect(element.id);
    drag = {
      id: element.id,
      resize,
      startX: event.clientX,
      startY: event.clientY,
      origin: element.rect,
      rect: element.rect,
      ok: true,
    };
  }

  function move(event: PointerEvent) {
    if (!drag || !overlay) return;
    const element = items.find((e) => e.id === drag?.id);
    if (!element) return;
    // Screen pixels of one cell plus its gap (the overlay is scaled with the stage).
    const box = overlay.getBoundingClientRect();
    const gap = PANEL_GAP * scale;
    const dx = Math.round((event.clientX - drag.startX) / ((box.width + gap) / page.columns));
    const dy = Math.round((event.clientY - drag.startY) / ((box.height + gap) / page.rows));
    const o = drag.origin;
    const rect = drag.resize
      ? {
          x: o.x,
          y: o.y,
          w: Math.max(element.min.w, o.w + dx),
          h: Math.max(element.min.h, o.h + dy),
        }
      : { x: o.x + dx, y: o.y + dy, w: o.w, h: o.h };
    drag.rect = rect;
    drag.ok = fits(page, rect, element.id);
  }

  function end() {
    const done = drag;
    drag = null;
    if (!done) return;
    const { rect, origin } = done;
    const changed =
      rect.x !== origin.x || rect.y !== origin.y || rect.w !== origin.w || rect.h !== origin.h;
    // An impossible drop is reported by the parent and the element stays where it was.
    if (changed) onrect(done.id, rect);
  }

  const ARROWS: Record<string, [number, number]> = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1],
  };

  function key(event: KeyboardEvent, element: Element) {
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
    onselect(element.id);
    const [dx, dy] = step;
    const { x, y, w, h } = element.rect;
    onrect(
      element.id,
      event.shiftKey ? { x, y, w: w + dx, h: h + dy } : { x: x + dx, y: y + dy, w, h },
    );
  }
</script>

<div
  class="screen"
  style:aspect-ratio={`${SCREEN.width} / ${SCREEN.height}`}
  style:--s={scale}
  bind:clientWidth={width}
  role="group"
  aria-label={t("canvas.label")}
>
  <div class="stage" style:width={`${SCREEN.width}px`} style:height={`${SCREEN.height}px`}>
    <PagePreview {page} {theme} override={drag ? { id: drag.id, rect: drag.rect } : null} />
    <div
      class="overlay"
      bind:this={overlay}
      style:top={`${PANEL_GAP}px`}
      style:left={`${PANEL_GAP}px`}
      style:right={`${PANEL_GAP}px`}
      style:bottom={`${PANEL_NAV + PANEL_GAP}px`}
      style:gap={`${PANEL_GAP}px`}
      style:grid-template-columns={`repeat(${page.columns}, minmax(0, 1fr))`}
      style:grid-template-rows={`repeat(${page.rows}, minmax(0, 1fr))`}
    >
      {#each cells as cell (cell)}
        {#if !taken.has(cell)}
          <div
            class="free"
            aria-hidden="true"
            style:grid-column={(cell % page.columns) + 1}
            style:grid-row={Math.floor(cell / page.columns) + 1}
          ></div>
        {/if}
      {/each}
      {#each items as item (item.id)}
        {@const rect = rectOf(item)}
        <button
          type="button"
          class="box"
          class:selected={selected === item.id}
          class:bad={drag?.id === item.id && !drag.ok}
          style:grid-column={area(rect).column}
          style:grid-row={area(rect).row}
          aria-label={describe(item, rect)}
          aria-pressed={selected === item.id}
          onclick={() => onselect(item.id)}
          onkeydown={(e) => key(e, item)}
          onpointerdown={(e) => start(e, item, false)}
          onpointermove={move}
          onpointerup={end}
          onpointercancel={() => (drag = null)}
        ></button>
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
            onpointercancel={() => (drag = null)}
          ></span>
        {/if}
      {/each}
    </div>
  </div>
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
  .free {
    border: calc(1px / var(--s)) dashed var(--color-border);
    border-radius: 10px;
    pointer-events: none;
  }
  button.box {
    min-width: 0;
    min-height: 0;
    padding: 0;
    background: transparent;
    border: calc(1px / var(--s)) solid transparent;
    border-radius: 11px;
    cursor: grab;
    touch-action: none;
  }
  button.box.selected {
    border: calc(2px / var(--s)) solid var(--color-accent);
  }
  button.box.bad {
    border: calc(2px / var(--s)) solid var(--color-danger);
  }
  button.box:focus-visible {
    outline: calc(2px / var(--s)) dashed var(--color-text);
    outline-offset: calc(1px / var(--s));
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
</style>
