<script lang="ts">
  /* Draws a page with the tablet panel's own stylesheet and indicator code, at the size of the
   * reference tablet, inside a shadow root so the panel rules never reach the editor. Sensor
   * values are made up: the editor has no live feed. */
  import panelCss from "../../../panel/panel.css?raw";
  import themesCss from "../../../panel/themes.css?raw";
  import { imageUri } from "#lib/api/images.ts";
  import type { Button, Indicator, Page, Theme } from "#lib/api/config.ts";
  import { validColor } from "#lib/editor/model.ts";
  import { type Rect, buttonRect } from "#lib/editor/layout.ts";
  import { type PanelWidget, panelCore, panelIndicators } from "#lib/editor/panel-runtime.ts";
  import { sampleHistory, sampleSnapshot, scopePanelCss } from "#lib/editor/preview.ts";
  import { locale } from "#lib/i18n/index.ts";

  let {
    page,
    theme,
    overrides = [],
  }: { page: Page; theme: Theme; overrides?: { id: string; rect: Rect }[] } = $props();

  const EXTRA_CSS = `
    :host { display: block; width: 100%; height: 100%; font-size: 16px; line-height: normal;
      overflow: hidden; }
    .stage { height: 100%; display: flex; flex-direction: column; background: var(--bg); }
    .stage > .page { flex: 1; min-height: 0; }
    * { transition: none !important; }
  `;

  let host: HTMLDivElement;
  let nodes: { id: string; node: HTMLElement; rect: Rect }[] = [];

  function place(node: HTMLElement, rect: Rect) {
    node.style.gridColumn = `${rect.x + 1} / span ${rect.w}`;
    node.style.gridRow = `${rect.y + 1} / span ${rect.h}`;
  }

  function element(tag: string, className: string, parent: Node, text = "") {
    const node = document.createElement(tag);
    node.className = className;
    node.textContent = text;
    parent.appendChild(node);
    return node;
  }

  function buildKey(button: Button, grid: HTMLElement): HTMLElement {
    const key = element("div", "key", grid);
    // Same markup as the tablet panel: the picture goes first and hides the text icon.
    const uri = button.image ? pictures[button.image] : undefined;
    if (uri) {
      const img = element("img", "pic", key) as HTMLImageElement;
      img.alt = "";
      img.src = uri;
      key.classList.add("has-pic");
    }
    if (button.icon) element("span", "ic", key, button.icon);
    element("span", "lb", key, button.label);
    if (button.color && validColor(button.color)) key.style.setProperty("--k", button.color);
    return key;
  }

  function shadow(): ShadowRoot {
    if (host.shadowRoot) return host.shadowRoot;
    const root = host.attachShadow({ mode: "open" });
    // A constructed stylesheet is not an inline <style>, so the app's CSP has nothing to block.
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(scopePanelCss(panelCss + themesCss) + EXTRA_CSS);
    root.adoptedStyleSheets = [sheet];
    return root;
  }

  function render(current: Page) {
    const stage = document.createElement("div");
    stage.className = "stage";
    const grid = element("section", "page deck", stage);
    grid.style.display = "grid";
    grid.style.gridTemplateColumns = `repeat(${current.columns},minmax(0,1fr))`;
    grid.style.gridTemplateRows = `repeat(${current.rows},minmax(0,1fr))`;
    const nav = element("nav", "", stage);
    nav.id = "nav";
    element("button", "on", nav, current.name || current.id).tabIndex = -1;

    nodes = [];
    current.buttons.forEach((button, index) => {
      const rect = buttonRect(button, index, current.columns);
      const node = buildKey(button, grid);
      place(node, rect);
      nodes.push({ id: button.id, node, rect });
    });

    panelIndicators.setStrings(panelCore.STRINGS[locale]);
    const made: { widget: PanelWidget; indicator: Indicator }[] = [];
    for (const indicator of current.indicators) {
      const widget = panelIndicators.build(indicator, theme);
      place(widget.node, indicator);
      grid.appendChild(widget.node);
      nodes.push({ id: indicator.id, node: widget.node, rect: indicator });
      made.push({ widget, indicator });
    }
    shadow().replaceChildren(stage);

    // Sizes are measured, so this runs once the nodes are in the document.
    panelIndicators.fitAll(made.map((m) => m.widget));
    const values = { ...panelCore.resolve(sampleSnapshot(), new Date()), snap: true };
    for (const { widget, indicator } of made) {
      const value = values.v[indicator.sensor];
      if (widget.push && typeof value === "number") {
        for (const sample of sampleHistory(value, indicator.min, indicator.max)) {
          widget.push({ ...values, v: { ...values.v, [indicator.sensor]: sample } });
        }
      }
      widget.update(values);
    }
  }

  // Rebuilds only when something drawn changes.
  const signature = $derived(JSON.stringify(page));

  // Pictures arrive from the PC after the first render; each arrival draws the page again.
  let pictures = $state.raw<Record<string, string>>({});
  $effect(() => {
    for (const { image } of (JSON.parse(signature) as Page).buttons) {
      if (!image) continue;
      imageUri(image)
        .then((uri) => {
          if (uri && pictures[image] !== uri) pictures = { ...pictures, [image]: uri };
        })
        .catch(() => {});
    }
  });

  $effect(() => {
    render(JSON.parse(signature) as Page);
  });

  // While dragging, the drawn elements follow without a rebuild.
  $effect(() => {
    void signature;
    void pictures; // a redraw puts the dragged elements back at their old places
    const moved = new Map(overrides.map((o) => [o.id, o.rect]));
    for (const { id, node, rect } of nodes) {
      place(node, moved.get(id) ?? rect);
    }
  });
</script>

<div bind:this={host} class="preview" data-theme={theme} aria-hidden="true"></div>

<style>
  .preview {
    position: absolute;
    inset: 0;
  }
</style>
