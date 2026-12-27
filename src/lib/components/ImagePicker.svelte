<script lang="ts">
  import {
    type PackIcon,
    iconPack,
    importExeIcon,
    importImageFile,
    importPackIcon,
  } from "#lib/api/images.ts";
  import { isProgramPath, previewUri, searchIcons } from "#lib/editor/images.ts";
  import { validColor } from "#lib/editor/model.ts";
  import { t } from "#lib/i18n/index.ts";
  import ButtonImage from "./ButtonImage.svelte";

  let {
    image = $bindable(),
    icon,
    color,
    target,
  }: {
    /** Id of the chosen picture, empty for none. */
    image: string;
    /** The text icon of the button. */
    icon: string;
    /** The accent color of the button, the default color of pack icons. */
    color: string;
    /** Launch target, empty for other actions. */
    target: string;
  } = $props();

  let busy = $state(false);
  let error = $state("");
  let packOpen = $state(false);
  let pack = $state<PackIcon[]>([]);
  let query = $state("");
  let chosenColor = $state("");
  // `<input type="color">` only takes #rrggbb.
  const iconColor = $derived(
    chosenColor || (validColor(color) && color.length === 7 ? color : "#e6e6e6"),
  );
  const matches = $derived(searchIcons(pack, query));

  function message(e: unknown): string {
    const detail = typeof e === "object" && e !== null && "message" in e ? String(e.message) : "";
    return detail ? `${t("image.error")} (${detail})` : t("image.error");
  }

  async function add(task: () => Promise<string | null>) {
    busy = true;
    error = "";
    try {
      const id = await task();
      if (id) {
        image = id;
        packOpen = false;
      }
    } catch (e) {
      error = message(e);
    } finally {
      busy = false;
    }
  }

  /** Called when a launch target is picked: uses the program icon if the button has none. */
  export async function suggest(path: string) {
    if (image || icon.trim() !== "" || !isProgramPath(path)) return;
    try {
      const id = await importExeIcon(path);
      if (!image) image = id;
    } catch {
      // Only a convenience: the button can still be given an image by hand.
    }
  }

  async function togglePack() {
    packOpen = !packOpen;
    if (!packOpen || pack.length > 0) return;
    try {
      pack = await iconPack();
    } catch (e) {
      error = message(e);
    }
  }
</script>

<fieldset>
  <legend>{t("image.title")}</legend>
  <div class="row">
    {#if image}
      <span class="preview"><ButtonImage id={image} fallback={icon} /></span>
    {/if}
    <button type="button" disabled={busy} onclick={() => add(importImageFile)}>
      {t("image.choose")}
    </button>
    <button
      type="button"
      disabled={busy || !isProgramPath(target)}
      onclick={() => add(() => importExeIcon(target))}
    >
      {t("image.fromProgram")}
    </button>
    <button type="button" aria-expanded={packOpen} onclick={togglePack}>{t("image.pack")}</button>
    {#if image}
      <button type="button" onclick={() => (image = "")}>{t("image.remove")}</button>
    {/if}
  </div>
  <p class="muted">{t("image.hint")}</p>
  {#if error}<p class="error">{error}</p>{/if}

  {#if packOpen}
    <div class="row">
      <input
        class="grow"
        type="search"
        bind:value={query}
        placeholder={t("image.search")}
        aria-label={t("image.search")}
        onkeydown={(e) => {
          if (e.key === "Enter") e.preventDefault();
        }}
      />
      <input
        type="color"
        value={iconColor}
        oninput={(e) => (chosenColor = e.currentTarget.value)}
        aria-label={t("image.color")}
        title={t("image.color")}
      />
    </div>
    <div class="icons">
      {#each matches as entry (entry.name)}
        <button
          type="button"
          disabled={busy}
          title={entry.name}
          aria-label={entry.name}
          onclick={() => add(() => importPackIcon(entry.name, iconColor))}
        >
          <img src={previewUri(entry.svg, iconColor)} alt="" />
        </button>
      {:else}
        <p class="muted">{t("image.noMatch")}</p>
      {/each}
    </div>
  {/if}
</fieldset>

<style>
  fieldset {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 0.4rem;
    min-width: 0;
    margin: 0;
    border: 1px solid var(--color-border);
    border-radius: 8px;
  }
  legend {
    color: var(--color-muted);
    font-size: 0.85rem;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }
  .grow {
    flex: 1;
    min-width: 0;
    color: var(--color-text);
  }
  .preview {
    display: flex;
  }
  .icons {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(2.6rem, 1fr));
    gap: 0.3rem;
    max-height: 14rem;
    overflow-y: auto;
  }
  .icons button {
    display: flex;
    justify-content: center;
    padding: 0.4rem;
    background: var(--color-bg);
  }
  .icons img {
    width: 1.5rem;
    height: 1.5rem;
  }
  p {
    margin: 0;
    font-size: 0.85rem;
  }
  .muted {
    color: var(--color-muted);
  }
  .error {
    color: var(--color-danger);
  }
</style>
