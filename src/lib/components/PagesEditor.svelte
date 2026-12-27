<script lang="ts">
  import { getContext } from "svelte";
  import {
    type Button,
    type Indicator,
    type IndicatorStyle,
    type Page,
    resetDefaultPage,
  } from "#lib/api/config.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import { copyButton, copyPage } from "#lib/editor/duplicate.ts";
  import { EDITOR_ENV, type EditorEnv } from "#lib/editor/env.ts";
  import { INDICATOR_STYLES } from "#lib/editor/indicator.ts";
  import {
    type AddResult,
    type Arrangement,
    type Rect,
    addButton,
    addIndicator,
    buttonRect,
    duplicateButton,
    duplicateIndicator,
    elements,
    firstFit,
    placeButton,
    removeElement,
    replaceIndicator,
    resizeElement,
    resizeGrid,
    restyle,
    stepElement,
    usesPlacement,
  } from "#lib/editor/layout.ts";
  import {
    LIMITS,
    type PageRef,
    collectPages,
    moveItem,
    newButton,
    newId,
    newPage,
  } from "#lib/editor/model.ts";
  import { applyButton } from "#lib/editor/pages.ts";
  import { t } from "#lib/i18n/index.ts";
  import AutoShowSettings from "./AutoShowSettings.svelte";
  import ButtonForm from "./ButtonForm.svelte";
  import IndicatorForm from "./IndicatorForm.svelte";
  import PageCanvas from "./PageCanvas.svelte";

  let {
    pages = $bindable(),
    depth,
    linkTargets,
    keyNames,
    local = false,
  }: {
    pages: Page[];
    depth: number;
    linkTargets: PageRef[];
    keyNames: string[];
    /** The pages are not in the config yet (inside a folder being created). */
    local?: boolean;
  } = $props();

  const env = getContext<EditorEnv>(EDITOR_ENV);

  let pageIndex = $state(0);
  /** Selected element of the page. */
  let selected = $state<string | null>(null);
  /** A button being created: it is only added once complete. */
  let draft = $state<{ pageId: string; x: number; y: number; button: Button } | null>(null);
  let problem = $state("");
  let confirmReset = $state(false);
  let notice = $state("");

  const index = $derived(Math.min(pageIndex, pages.length - 1));
  const page = $derived<Page | undefined>(pages[index]);
  // Buttons may link to any page of the config, including the ones being edited here.
  const targets = $derived.by(() => {
    const local = collectPages(pages);
    const known = new Set(local.map((p) => p.id));
    return [...local, ...linkTargets.filter((p) => !known.has(p.id))];
  });

  const selectedButton = $derived(page?.buttons.findIndex((b) => b.id === selected) ?? -1);
  const selectedIndicator = $derived(page?.indicators.find((i) => i.id === selected));
  const pageIds = $derived(new Set(targets.map((p) => p.id)));
  /** Buttons of this page that miss something: forms left incomplete, and links to a page that
   * was deleted. The one being edited says so in its form. */
  const unfinished = $derived.by(() => {
    if (!page) return [];
    const out: { id: string; label: string; what: string }[] = [];
    const describe = (missing: string[]) => missing.join(", ");
    for (const [id, record] of Object.entries(env.store.unfinished)) {
      if (!record || record.pageId !== page.id || id === selected || id === draft?.button.id) {
        continue;
      }
      // An existing button that was deleted takes its draft with it.
      if (!record.cell && !page.buttons.some((b) => b.id === id)) continue;
      const what = describe(record.missing.map((field) => t(`unfinished.${field}`)));
      out.push({ id, label: record.label, what });
    }
    for (const button of page.buttons) {
      const link = button.action?.kind === "openPage" ? button.action.pageId : null;
      if (link === null || pageIds.has(link) || button.id === selected) continue;
      if (!out.some((u) => u.id === button.id)) {
        out.push({ id: button.id, label: button.label, what: t("unfinished.pageId") });
      }
    }
    return out;
  });
  const pageFlagged = (id: string) =>
    Object.values(env.store.unfinished).some((u) => u?.pageId === id);

  function resume(id: string) {
    const record = env.store.unfinished[id];
    if (!page || !record?.cell) return select(id);
    clearSelection();
    draft = { pageId: page.id, ...record.cell, button: { ...newButton(), id } };
  }

  function dismiss(id: string) {
    env.store.forget(id);
  }

  function clearSelection() {
    selected = null;
    draft = null;
    problem = "";
    notice = "";
  }

  function selectPage(i: number) {
    pageIndex = i;
    confirmReset = false;
    clearSelection();
  }

  function addPage() {
    if (pages.length >= LIMITS.maxPages) return;
    pages.push(newPage(String(pages.length + 1)));
    selectPage(pages.length - 1);
  }

  function duplicatePage() {
    if (!page || pages.length >= LIMITS.maxPages) return;
    const label = (name: string) => t("page.copyName", { name });
    pages.splice(index + 1, 0, copyPage($state.snapshot(page), label, newId));
    selectPage(index + 1);
  }

  function deleting() {
    if (!local) env.store.deleting();
  }

  function removePage() {
    deleting();
    pages.splice(index, 1);
    selectPage(Math.max(0, index - 1));
  }

  function movePage(delta: -1 | 1) {
    pages = moveItem(pages, index, index + delta);
    selectPage(index + delta);
  }

  function setGrid(columns: number, rows: number) {
    if (!page) return;
    const c = Math.min(Math.max(Math.round(columns) || 1, 1), LIMITS.maxGrid);
    const r = Math.min(Math.max(Math.round(rows) || 1, 1), LIMITS.maxGrid);
    const next = resizeGrid(page, c, r);
    if (!next) {
      problem = usesPlacement(page)
        ? t("error.grid.cut")
        : t("error.grid.small", { count: page.buttons.length });
      return;
    }
    problem = "";
    pages[index] = next;
    if (draft && (draft.x >= c || draft.y >= r)) draft = null;
  }

  function added(result: AddResult, id: string) {
    if (!result.ok) {
      problem = t(`error.place.${result.reason}`);
      return;
    }
    pages[index] = result.page;
    clearSelection();
    selected = id;
  }

  function newIndicatorOf(style: IndicatorStyle) {
    if (!page) return;
    const id = newId("i");
    added(addIndicator(page, id, style, env.catalog), id);
  }

  function newButtonHere() {
    if (!page) return;
    if (!usesPlacement(page)) {
      const spot = firstFit(page, { w: 1, h: 1 });
      if (spot) addAt(spot);
      else {
        clearSelection();
        problem = t("error.place.room");
      }
      return;
    }
    const button = { ...newButton(), label: t("button.new") };
    added(addButton(page, button), button.id);
  }

  function addAt({ x, y }: { x: number; y: number }) {
    clearSelection();
    if (page) draft = { pageId: page.id, x, y, button: newButton() };
  }

  function select(id: string | null) {
    if (id !== selected) notice = problem = "";
    selected = id;
    draft = null;
  }

  function nameOf(id: string): string {
    const indicator = page?.indicators.find((i) => i.id === id);
    return (indicator?.label ?? page?.buttons.find((b) => b.id === id)?.label) || id;
  }

  /** Applies a move, swap or resize and says what happened (screen readers included). */
  function arrange(id: string, result: Arrangement) {
    if (!page) return;
    select(id);
    notice = problem = "";
    if (result.kind === "none") return;
    if (result.kind === "blocked") {
      problem = t(`error.place.${result.reason}`);
      return;
    }
    const name = nameOf(id);
    const other = result.kind === "swap" ? nameOf(result.other) : "";
    pages[index] = result.page;
    const rect = elements(pages[index]).find((e) => e.id === id)?.rect;
    if (result.kind === "swap") notice = t("canvas.swapped", { name, other });
    else if (rect && result.kind === "move") {
      notice = t("canvas.moved", { name, x: rect.x + 1, y: rect.y + 1 });
    } else if (rect) notice = t("canvas.resized", { name, w: rect.w, h: rect.h });
  }

  /** The position buttons of the indicator form. */
  function nudge(rect: Rect) {
    if (!page || !selected) return;
    const current = elements(page).find((e) => e.id === selected)?.rect;
    if (!current) return;
    const resized = rect.w !== current.w || rect.h !== current.h;
    arrange(
      selected,
      resized
        ? resizeElement(page, selected, rect)
        : stepElement(page, selected, rect.x - current.x, rect.y - current.y),
    );
  }

  function remove(id: string) {
    if (!page) return;
    deleting();
    env.store.forget(id);
    pages[index] = removeElement(page, id);
    clearSelection();
  }

  function changeIndicator(next: Indicator) {
    if (page) pages[index] = replaceIndicator(page, next);
  }

  function changeStyle(style: IndicatorStyle) {
    if (!page || !selected) return;
    const next = restyle(page, selected, style, env.catalog);
    problem = next ? "" : t("error.place.style");
    if (next) pages[index] = next;
  }

  function duplicate() {
    if (!page || !selected) return;
    const id = newId("i");
    added(duplicateIndicator(page, selected, id), id);
  }

  function duplicateSelectedButton() {
    const source = page?.buttons[selectedButton];
    if (!page || !source) return;
    const copy = copyButton($state.snapshot(source), newId);
    added(duplicateButton(page, source.id, copy), copy.id);
  }

  async function reset() {
    confirmReset = false;
    try {
      const fresh = await resetDefaultPage();
      let at = pages.findIndex((p) => p.id === fresh.id);
      if (at >= 0) {
        pages[at] = fresh;
      } else if (pages.length < LIMITS.maxPages) {
        pages.unshift(fresh);
        at = 0;
      } else {
        problem = t("page.reset.full");
        return;
      }
      selectPage(at);
      notice = t("page.reset.done");
    } catch (e) {
      problem = errorMessage(e);
    }
  }

  /** Stores an existing button, wherever it is: its form may already be gone. */
  function apply(button: Button) {
    if (local || !env.store.applyButton(button)) applyButton(pages, button);
  }

  function setFolderPages(id: string, inside: Page[]) {
    const action = pages.flatMap((p) => p.buttons).find((b) => b.id === id)?.action;
    if (action?.kind === "folder") action.pages = inside;
  }

  /** Adds a new button; `done` also selects it (not when the user has moved on). */
  function add(button: Button, done: boolean, at: { pageId: string; x: number; y: number }) {
    if (!local) {
      if (!env.store.placeButton(at.pageId, button, at)) {
        problem = t("error.place.room");
        return;
      }
    } else {
      const i = pages.findIndex((p) => p.id === at.pageId);
      const result = i >= 0 ? placeButton(pages[i], button, at) : null;
      if (!result?.ok) return;
      pages[i] = result.page;
    }
    if (done && page?.id === at.pageId) {
      clearSelection();
      selected = button.id;
    }
  }

  const spotOf = (id: string) => {
    const i = page?.buttons.findIndex((b) => b.id === id) ?? -1;
    return page && i >= 0 ? buttonRect(page.buttons[i], i, page.columns) : { x: 0, y: 0 };
  };
</script>

<div class="wrap">
  <div class="editor">
    <aside class="side">
      <section>
        <h4>{t("page.list")}</h4>
        <ul>
          {#each pages as p, i (p.id)}
            <li>
              <button
                type="button"
                class:active={i === index}
                aria-current={i === index ? "page" : undefined}
                onclick={() => selectPage(i)}
              >
                {p.name || t("page.unnamed")}
                {#if pageFlagged(p.id)}<span class="flag" aria-hidden="true">!</span>{/if}
              </button>
            </li>
          {/each}
        </ul>
        <button type="button" onclick={addPage} disabled={pages.length >= LIMITS.maxPages}>
          + {t("page.add")}
        </button>
      </section>
      {#if page}
        <section>
          <h4>{t("palette.indicators")}</h4>
          <div class="palette">
            {#each INDICATOR_STYLES as style (style)}
              <button
                type="button"
                aria-label={t("palette.add", { name: t(`style.${style}`) })}
                disabled={env.catalog.length === 0}
                onclick={() => newIndicatorOf(style)}
              >
                {t(`style.${style}`)}
              </button>
            {/each}
          </div>
          <h4>{t("palette.buttons")}</h4>
          <button type="button" onclick={newButtonHere}>+ {t("palette.button")}</button>
        </section>
      {/if}
      {#if depth === 0}
        <section>
          {#if confirmReset}
            <div class="confirm" role="alertdialog" aria-label={t("page.reset")}>
              <p>{t("page.reset.confirm")}</p>
              <button type="button" class="danger" onclick={reset}>{t("page.reset.yes")}</button>
              <button type="button" onclick={() => (confirmReset = false)}>
                {t("button.cancel")}
              </button>
            </div>
          {:else}
            <button type="button" onclick={() => (confirmReset = true)}>{t("page.reset")}</button>
          {/if}
        </section>
      {/if}
    </aside>

    {#if page}
      <section class="main">
        <div class="row">
          <label class="grow">
            {t("page.name")}
            <input bind:value={page.name} maxlength={LIMITS.name} />
          </label>
          <label>
            {t("page.columns")}
            <input
              type="number"
              min="1"
              max={LIMITS.maxGrid}
              value={page.columns}
              onchange={(e) => {
                setGrid(e.currentTarget.valueAsNumber, page.rows);
                e.currentTarget.value = String(pages[index].columns);
              }}
            />
          </label>
          <label>
            {t("page.rows")}
            <input
              type="number"
              min="1"
              max={LIMITS.maxGrid}
              value={page.rows}
              onchange={(e) => {
                setGrid(page.columns, e.currentTarget.valueAsNumber);
                e.currentTarget.value = String(pages[index].rows);
              }}
            />
          </label>
        </div>
        <div class="row">
          <button type="button" onclick={() => movePage(-1)} disabled={index === 0}>
            ↑ {t("page.moveUp")}
          </button>
          <button type="button" onclick={() => movePage(1)} disabled={index === pages.length - 1}>
            ↓ {t("page.moveDown")}
          </button>
          <button type="button" onclick={duplicatePage} disabled={pages.length >= LIMITS.maxPages}>
            {t("page.duplicate")}
          </button>
          <!-- A folder's pages apply at once and the PC needs at least one. -->
          <button
            type="button"
            class="danger"
            onclick={removePage}
            disabled={depth > 0 && pages.length === 1}
          >
            {t("page.delete")}
          </button>
        </div>
        <div class="status">
          <div aria-live="polite">
            {#if problem}<p class="error">{problem}</p>{/if}
            {#if notice}<p class="muted">{notice}</p>{/if}
          </div>
        </div>

        {#if unfinished.length > 0}
          <ul class="unfinished">
            {#each unfinished as u (u.id)}
              <li>
                <span>
                  <strong>{u.label || t("button.new")}</strong>.
                  {t("button.unfinished", { what: u.what })}
                </span>
                <button type="button" onclick={() => resume(u.id)}>{t("button.resume")}</button>
                {#if env.store.unfinished[u.id]}
                  <button type="button" onclick={() => dismiss(u.id)}>{t("button.dismiss")}</button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}

        {#key page.id}
          <PageCanvas
            {page}
            theme={env.theme}
            {selected}
            {draft}
            flagged={unfinished.map((u) => u.id)}
            onselect={select}
            onarrange={arrange}
            onadd={addAt}
            onremove={remove}
            ondragbegin={() => (problem = "")}
          />
        {/key}
        <p class="muted">{t("canvas.hint")}</p>
        <!-- Only top-level pages can be switched to. -->
        {#if depth === 0}
          {#key page.id}
            <AutoShowSettings
              rule={page.autoShow}
              onchange={(rule) => {
                if (rule) pages[index].autoShow = rule;
                else delete pages[index].autoShow;
              }}
            />
          {/key}
        {/if}
      </section>

      <div class="props">
        {#if selectedIndicator}
          {#key `${page.id}:${selectedIndicator.id}`}
            <IndicatorForm
              indicator={selectedIndicator}
              catalog={env.catalog}
              onchange={changeIndicator}
              onstyle={changeStyle}
              onrect={nudge}
              onduplicate={duplicate}
              onremove={() => selected && remove(selected)}
            />
          {/key}
        {:else if selectedButton >= 0}
          {#key `${env.store.revision}:${page.id}:${selected}`}
            <ButtonForm
              button={page.buttons[selectedButton]}
              isNew={false}
              {depth}
              {local}
              place={{ pageId: page.id, ...spotOf(page.buttons[selectedButton].id) }}
              linkTargets={targets}
              {keyNames}
              onapply={apply}
              onduplicate={duplicateSelectedButton}
              onremove={() => selected && remove(selected)}
              onclose={() => select(null)}
              onfolder={setFolderPages}
            />
          {/key}
        {:else if draft}
          {#key `${draft.pageId}:${draft.button.id}`}
            <ButtonForm
              button={draft.button}
              isNew={true}
              {depth}
              {local}
              place={draft}
              linkTargets={targets}
              {keyNames}
              onapply={add}
              onremove={() => (draft = null)}
              onclose={() => (draft = null)}
            />
          {/key}
        {:else}
          <p class="muted">{t("canvas.emptyProps")}</p>
        {/if}
      </div>
    {:else}
      <p class="muted">{t("page.none")}</p>
    {/if}
  </div>
</div>

<style>
  .wrap {
    container-type: inline-size;
  }
  .editor {
    display: grid;
    grid-template-columns: 11.5rem minmax(0, 1fr);
    gap: 1rem;
    align-items: start;
  }
  .props {
    grid-column: 2;
    min-width: 0;
  }
  @container (min-width: 56rem) {
    .editor {
      grid-template-columns: 11.5rem minmax(0, 1fr) 19rem;
    }
    .props {
      grid-column: auto;
    }
    /* A folder holds a whole page editor, which needs the width. */
    .editor > .props:has(:global(.nested)) {
      grid-column: 2 / -1;
    }
  }
  @container (max-width: 34rem) {
    .editor {
      grid-template-columns: minmax(0, 1fr);
    }
    .props {
      grid-column: auto;
    }
  }
  .side {
    display: grid;
    gap: 0.9rem;
    grid-row: span 2;
  }
  .side section {
    display: grid;
    gap: 0.4rem;
  }
  h4 {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.75rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }
  .flag {
    color: var(--color-warn);
    font-weight: 700;
    margin-left: 0.3rem;
  }
  ul.unfinished {
    border: 1px solid var(--color-warn);
    border-radius: 8px;
    padding: 0.5rem 0.8rem;
    font-size: 0.85rem;
  }
  .unfinished li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }
  .unfinished span {
    flex: 1;
    min-width: 12rem;
    color: var(--color-warn);
  }
  ul {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 0.3rem;
  }
  .side button {
    width: 100%;
    text-align: left;
  }
  .palette {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.3rem;
  }
  .side .palette button {
    padding: 0.35rem 0.3rem;
    text-align: center;
    font-size: 0.8rem;
  }
  .confirm {
    display: grid;
    gap: 0.4rem;
  }
  .confirm p {
    margin: 0;
    font-size: 0.85rem;
  }
  .main {
    display: grid;
    gap: 0.8rem;
    min-width: 0;
  }
  /* A fixed height, so a message does not push the page down under the pointer. */
  .status {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    justify-content: space-between;
    min-height: 2.2rem;
  }
  .row {
    display: flex;
    gap: 0.5rem;
    align-items: end;
    flex-wrap: wrap;
  }
  .grow {
    flex: 1;
  }
  label {
    display: grid;
    gap: 0.25rem;
    color: var(--color-muted);
    font-size: 0.85rem;
  }
  label input {
    color: var(--color-text);
  }
  input[type="number"] {
    width: 4.5rem;
  }
  .error {
    color: var(--color-danger);
    margin: 0;
  }
  .muted {
    color: var(--color-muted);
    margin: 0;
  }
</style>
