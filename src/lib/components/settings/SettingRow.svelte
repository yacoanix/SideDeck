<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Note } from "#lib/editor/config-store.svelte.ts";
  import SaveNote from "./SaveNote.svelte";

  /** One setting: what it is on the left, its control on the right. `for` names a single input. */
  let {
    title,
    hint,
    note,
    for: target,
    children,
  }: {
    title: string;
    hint?: string;
    note?: Note;
    for?: string;
    children: Snippet;
  } = $props();
</script>

<div class="setting">
  <div class="text">
    <div class="title">
      {#if target}<label for={target}>{title}</label>{:else}<span>{title}</span>{/if}
      <SaveNote {note} />
    </div>
    {#if hint}<p class="hint">{hint}</p>{/if}
  </div>
  <div class="control">{@render children()}</div>
</div>

<style>
  .setting {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.4rem 1.5rem;
    padding: 0.7rem 0;
  }
  .setting:not(:first-child) {
    border-top: 1px solid var(--color-border);
  }
  .text {
    flex: 1 1 18rem;
    min-width: 0;
  }
  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.2rem 0.8rem;
  }
  .control {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.6rem;
  }
</style>
