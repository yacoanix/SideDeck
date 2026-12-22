<script lang="ts">
  import { getContext } from "svelte";
  import {
    type Button,
    type Indicator,
    type IndicatorStyle,
    type Page,
    resetDefaultPage,
  } from "$lib/api/config";
  import { errorMessage } from "$lib/api/status";
  import { EDITOR_ENV, type EditorEnv } from "$lib/editor/env";
  import { INDICATOR_STYLES } from "$lib/editor/indicator";
  import {
    type AddResult,
    type Rect,
    addButton,
    addIndicator,
    duplicateIndicator,
    removeElement,
    replaceButton,
    replaceIndicator,
    resizeGrid,
    restyle,
    setRect,
    usesPlacement,
  } from "$lib/editor/layout";
  import {
    LIMITS,
    type PageRef,
    collectPages,
    moveItem,
    newButton,
    newId,
    newPage,
  } from "$lib/editor/model";
  import { t } from "$lib/i18n";
  import ButtonForm from "./ButtonForm.svelte";
  import GridEditor from "./GridEditor.svelte";
  import IndicatorForm from "./IndicatorForm.svelte";
  import PageCanvas from "./PageCanvas.svelte";

  let {
    pages = $bindable(),
    depth,
    linkTargets,
    keyNames,
  }: { pages: Page[]; depth: number; linkTargets: PageRef[]; keyNames: string[] } = $props();

  const env = getContext<EditorEnv>(EDITOR_ENV);

  let pageIndex = $state(0);
  /** Selected cell of an index-based page. */
  let cell = $state<number | null>(null);
  /** Selected element of a placed page. */
  let selected = $state<string | null>(null);
  let problem = $state("");
  let confirmReset = $state(false);
  let notice = $state("");

  const index = $derived(Math.min(pageIndex, pages.length - 1));
  const page = $derived<Page | undefined>(pages[index]);
  const placed = $derived(page ? usesPlacement(page) : false);
  // Buttons may link to any page of the config, including the ones being edited here.
  const targets = $derived.by(() => {
    const local = collectPages(pages);
    const known = new Set(local.map((p) => p.id));
    return [...local, ...linkTargets.filter((p) => !known.has(p.id))];
  });

  const selectedButton = $derived(
    placed ? (page?.buttons.findIndex((b) => b.id === selected) ?? -1) : -1,
  );
  const selectedIndicator = $derived(page?.indicators.find((i) => i.id === selected));
  // A new button on an index-based page is only added when "Apply" is pressed.
  const draft = $derived<Button | null>(
    page && cell !== null ? (page.buttons[cell] ?? null) : null,
  );

  function clearSelection() {
    cell = null;
    selected = null;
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

  function removePage() {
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
      problem = placed
        ? t("error.grid.cut")
        : t("error.grid.small", { count: page.buttons.length });
      return;
    }
    problem = "";
    pages[index] = next;
    if (cell !== null && cell >= c * r) cell = null;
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
    if (!placed) {
      clearSelection();
      if (page.buttons.length >= page.columns * page.rows) problem = t("error.place.room");
      else cell = page.buttons.length;
      return;
    }
    const button = { ...newButton(), label: t("button.new") };
    added(addButton(page, button), button.id);
  }

  function changeRect(id: string, rect: Rect) {
    if (!page) return;
    const next = setRect(page, id, rect);
    problem = next ? "" : t("error.place.blocked");
    if (next) pages[index] = next;
  }

  function remove(id: string) {
    if (!page) return;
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

  function apply(button: Button) {
    if (!page) return;
    if (selectedButton >= 0) {
      pages[index] = replaceButton(page, selectedButton, button);
    } else if (cell !== null) {
      if (cell < page.buttons.length) pages[index] = replaceButton(page, cell, button);
      else {
        page.buttons.push(button);
        cell = page.buttons.length - 1;
      }
    }
  }

  function removeButton() {
    if (!page || cell === null) return;
    page.buttons.splice(cell, 1);
    cell = null;
  }

  function moveButton(delta: -1 | 1) {
    if (!page || cell === null) return;
    page.buttons = moveItem(page.buttons, cell, cell + delta);
    cell += delta;
  }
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
            <input bind:value={page.name} maxlength={LIMITS.name * 2} />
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
          <button type="button" class="danger" onclick={removePage}>{t("page.delete")}</button>
        </div>
        <div aria-live="polite">
          {#if problem}<p class="error">{problem}</p>{/if}
          {#if notice}<p class="muted">{notice}</p>{/if}
        </div>

        {#if placed}
          {#key page.id}
            <PageCanvas
              {page}
              theme={env.theme}
              {selected}
              onselect={(id) => (selected = id)}
              onrect={changeRect}
              onremove={remove}
            />
          {/key}
          <p class="muted">{t("canvas.hint")}</p>
        {:else}
          <GridEditor
            {page}
            selected={cell}
            onselect={(i) => (cell = Math.min(i, page.buttons.length))}
          />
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
              onrect={(rect) => selected && changeRect(selected, rect)}
              onduplicate={duplicate}
              onremove={() => selected && remove(selected)}
            />
          {/key}
        {:else if selectedButton >= 0}
          {#key `${page.id}:${selected}`}
            <ButtonForm
              button={page.buttons[selectedButton]}
              isNew={false}
              {depth}
              linkTargets={targets}
              {keyNames}
              onapply={apply}
              onremove={() => selected && remove(selected)}
              oncancel={() => (selected = null)}
            />
          {/key}
        {:else if cell !== null}
          {#key `${page.id}:${draft?.id ?? `new-${cell}`}`}
            <ButtonForm
              button={draft ?? newButton()}
              isNew={draft === null}
              {depth}
              linkTargets={targets}
              {keyNames}
              canMoveLeft={cell > 0}
              canMoveRight={cell < page.buttons.length - 1}
              onapply={apply}
              onremove={removeButton}
              oncancel={() => (cell = null)}
              onmove={moveButton}
            />
          {/key}
        {:else}
          <p class="muted">{placed ? t("canvas.emptyProps") : t("grid.hint")}</p>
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
