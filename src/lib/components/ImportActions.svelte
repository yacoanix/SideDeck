<script lang="ts">
  import type { ImportAction, ImportEntry } from "#lib/api/backup.ts";
  import type { MacroStep } from "#lib/api/config.ts";
  import { t } from "#lib/i18n/index.ts";

  /** Everything the buttons of a backup would do on the PC, as the user decides on it. */
  let { actions }: { actions: ImportEntry[] } = $props();

  /** Kinds that send input, which can start programs on its own. */
  const types = $derived(actions.some((a) => ["keys", "text", "macro"].includes(a.action.kind)));
</script>

{#snippet detail(action: ImportAction | MacroStep)}
  {#if action.kind === "delay"}
    <span>{t("macro.kind.delay")}: {action.ms} ms</span>
  {:else}
    <span>{t(`action.kind.${action.kind}`)}:</span>
    {#if action.kind === "launch"}
      <code>{action.target}</code>
      {#each action.args as arg, i (i)}
        <span class="muted">{t("backup.preview.arg")} <code>{arg}</code></span>
      {/each}
      {#if action.cwd}
        <span class="muted">{t("backup.preview.cwd")} <code>{action.cwd}</code></span>
      {/if}
    {:else if action.kind === "keys"}
      <code>{action.combo.join(" + ")}</code>
    {:else if action.kind === "text"}
      <code>{action.text}</code>
    {:else if action.kind === "system"}
      <span>{t(`action.system.${action.command}`)}</span>
    {:else if action.kind === "media"}
      <span>{t(`action.media.${action.key}`)}</span>
    {:else if action.kind === "micMute"}
      <span>{t(`action.mic.${action.mode}`)}</span>
    {:else if action.kind === "volume"}
      <span>{action.level} %</span>
    {:else if action.kind === "audioOutput"}
      {#each action.devices as device, i (i)}
        <code>{device.name}</code>
      {/each}
    {:else if action.kind === "macro"}
      <ol>
        {#each action.steps as step, i (i)}
          <li>{@render detail(step)}</li>
        {/each}
      </ol>
    {:else}
      <!-- A kind added on the PC but not here is still shown. -->
      <code>{JSON.stringify(action)}</code>
    {/if}
  {/if}
{/snippet}

{#if actions.length > 0}
  <p class="warn">{t("backup.preview.actions", { count: actions.length })}</p>
  {#if types}<p class="warn">{t("backup.preview.typing")}</p>{/if}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scrolling list needs the keyboard) -->
  <ul tabindex="0">
    {#each actions as entry, i (i)}
      <li>
        <strong>{entry.label || t("backup.preview.noLabel")}</strong>
        {@render detail(entry.action)}
      </li>
    {/each}
  </ul>
{:else}
  <p>{t("backup.preview.noActions")}</p>
{/if}

<style>
  .warn {
    color: var(--color-warn);
  }
  ul {
    max-height: 20rem;
    overflow: auto;
    border: 1px solid var(--color-border);
    border-radius: 6px;
    padding: 0.5rem 0.8rem;
    list-style: none;
  }
  ol {
    margin: 0;
    padding-left: 1.4rem;
  }
  li {
    padding: 0.3rem 0;
  }
  ul > li {
    display: grid;
  }
  strong {
    overflow-wrap: anywhere;
    unicode-bidi: isolate;
  }
  /* Shown in the order it would be typed, whatever the script. */
  code {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    direction: ltr;
    unicode-bidi: isolate-override;
  }
</style>
