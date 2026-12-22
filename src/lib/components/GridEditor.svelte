<script lang="ts">
  import type { Page } from "$lib/api/config";
  import { t } from "$lib/i18n";
  import ButtonImage from "./ButtonImage.svelte";

  let {
    page,
    selected,
    onselect,
  }: { page: Page; selected: number | null; onselect: (index: number) => void } = $props();

  const cells = $derived(Array.from({ length: page.columns * page.rows }, (_, i) => i));
</script>

<div
  class="grid"
  style:grid-template-columns={`repeat(${page.columns}, minmax(0, 1fr))`}
  style:aspect-ratio={`${page.columns} / ${page.rows}`}
>
  {#each cells as index (index)}
    {@const button = page.buttons[index]}
    <button
      type="button"
      class="cell"
      class:filled={button !== undefined}
      class:selected={selected === index}
      style:--accent={button?.color ?? null}
      aria-label={button ? button.label || button.id : t("grid.empty")}
      onclick={() => onselect(index)}
    >
      {#if button}
        {#if button.image}
          <ButtonImage id={button.image} fallback={button.icon ?? ""} />
        {:else}
          <span class="icon">{button.icon ?? ""}</span>
        {/if}
        <span class="label">{button.label}</span>
        {#if button.action?.kind === "folder"}<span class="tag">▤</span>{/if}
      {:else}
        <span class="plus">+</span>
      {/if}
    </button>
  {/each}
</div>

<style>
  .grid {
    display: grid;
    gap: 0.5rem;
    width: 100%;
    max-width: 34rem;
  }
  .cell {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.2rem;
    min-width: 0;
    min-height: 3.2rem;
    background: var(--color-surface);
    border: 1px dashed var(--color-border);
    border-radius: 8px;
    color: var(--color-muted);
    padding: 0.2rem;
    overflow: hidden;
  }
  .cell.filled {
    border: 1px solid var(--accent, var(--color-border));
    color: var(--color-text);
    box-shadow: inset 0 -3px 0 var(--accent, transparent);
  }
  .cell.selected {
    outline: 2px solid var(--color-accent);
  }
  .icon {
    font-size: 1.5rem;
    line-height: 1;
  }
  .label {
    font-size: 0.75rem;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .plus {
    font-size: 1.4rem;
  }
  .tag {
    position: absolute;
    top: 2px;
    right: 5px;
    font-size: 0.7rem;
    color: var(--color-muted);
  }
</style>
