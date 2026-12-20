<script lang="ts">
  import type { Button, Page } from "$lib/api/config";
  import {
    LIMITS,
    type PageRef,
    collectPages,
    moveItem,
    newButton,
    newPage,
  } from "$lib/editor/model";
  import { t } from "$lib/i18n";
  import ButtonForm from "./ButtonForm.svelte";
  import GridEditor from "./GridEditor.svelte";

  let {
    pages = $bindable(),
    depth,
    linkTargets,
    keyNames,
  }: { pages: Page[]; depth: number; linkTargets: PageRef[]; keyNames: string[] } = $props();

  let pageIndex = $state(0);
  let cell = $state<number | null>(null);
  let gridError = $state("");

  const index = $derived(Math.min(pageIndex, pages.length - 1));
  const page = $derived<Page | undefined>(pages[index]);
  // Buttons may link to any page of the config, including the ones being edited here.
  const targets = $derived.by(() => {
    const local = collectPages(pages);
    const known = new Set(local.map((p) => p.id));
    return [...local, ...linkTargets.filter((p) => !known.has(p.id))];
  });

  function selectPage(i: number) {
    pageIndex = i;
    cell = null;
    gridError = "";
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
    if (c * r < page.buttons.length) {
      gridError = t("error.grid.small", { count: page.buttons.length });
      return;
    }
    gridError = "";
    page.columns = c;
    page.rows = r;
    if (cell !== null && cell >= c * r) cell = null;
  }

  function apply(button: Button) {
    if (!page || cell === null) return;
    if (cell < page.buttons.length) page.buttons[cell] = button;
    else {
      page.buttons.push(button);
      cell = page.buttons.length - 1;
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

  // A new button is only added when "Apply" is pressed; until then it is a blank draft.
  const draft = $derived<Button | null>(
    page && cell !== null ? (page.buttons[cell] ?? null) : null,
  );
</script>

<div class="editor">
  <aside class="pages">
    <ul>
      {#each pages as p, i (p.id)}
        <li>
          <button type="button" class:active={i === index} onclick={() => selectPage(i)}>
            {p.name || t("page.unnamed")}
          </button>
        </li>
      {/each}
    </ul>
    <button type="button" onclick={addPage} disabled={pages.length >= LIMITS.maxPages}>
      + {t("page.add")}
    </button>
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
            onchange={(e) => setGrid(e.currentTarget.valueAsNumber, page.rows)}
          />
        </label>
        <label>
          {t("page.rows")}
          <input
            type="number"
            min="1"
            max={LIMITS.maxGrid}
            value={page.rows}
            onchange={(e) => setGrid(page.columns, e.currentTarget.valueAsNumber)}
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
      {#if gridError}<p class="error">{gridError}</p>{/if}

      <GridEditor
        {page}
        selected={cell}
        onselect={(i) => (cell = Math.min(i, page.buttons.length))}
      />

      {#if cell !== null && page}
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
        <p class="muted">{t("grid.hint")}</p>
      {/if}
    </section>
  {:else}
    <p class="muted">{t("page.none")}</p>
  {/if}
</div>

<style>
  .editor {
    display: grid;
    grid-template-columns: 11rem minmax(0, 1fr);
    gap: 1rem;
    align-items: start;
  }
  .pages ul {
    list-style: none;
    padding: 0;
    margin: 0 0 0.5rem;
    display: grid;
    gap: 0.3rem;
  }
  .pages button {
    width: 100%;
    text-align: left;
  }
  .pages button.active {
    border-color: var(--color-accent);
    color: var(--color-accent);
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
  }
</style>
