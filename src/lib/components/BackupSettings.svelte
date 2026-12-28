<script lang="ts">
  import { onMount } from "svelte";
  import {
    type ImportChoice,
    type ImportPreview,
    applyImport,
    canUndoImport,
    cancelImport,
    chooseBackup,
    exportBackup,
    undoImport,
  } from "#lib/api/backup.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import { t } from "#lib/i18n/index.ts";
  import ImportActions from "./ImportActions.svelte";

  /** `dirty`: the editor holds changes the PC does not have. `flush`: sends what is waiting.
   * `onreplaced`: the PC's config was replaced. `exclusive`: runs a replacement without other
   * writes of the config in between. */
  let {
    dirty,
    flush,
    onreplaced,
    exclusive,
  }: {
    dirty: boolean;
    flush: () => Promise<void>;
    onreplaced: () => Promise<void>;
    exclusive: (task: () => Promise<void>) => Promise<void>;
  } = $props();

  type Refused = Extract<ImportChoice, { status: "refused" }>;

  let busy = $state(false);
  let preview = $state.raw<ImportPreview | null>(null);
  let refused = $state.raw<Refused | null>(null);
  let notice = $state("");
  let error = $state("");
  let undoable = $state(false);

  async function refreshUndo() {
    undoable = await canUndoImport().catch(() => false);
  }

  /** One action at a time, with its messages cleared and its failure shown. */
  async function run(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    notice = error = "";
    refused = null;
    try {
      await action();
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
      await refreshUndo();
    }
  }

  const save = () =>
    run(async () => {
      await flush();
      if (dirty) return;
      if (await exportBackup()) notice = t("backup.exported");
    });

  const choose = () =>
    run(async () => {
      preview = null;
      const choice = await chooseBackup();
      if (choice.status === "ready") preview = choice.preview;
      if (choice.status === "refused") refused = choice;
    });

  const confirm = () =>
    run(async () => {
      if (!preview || dirty) return;
      const { id } = preview;
      preview = null;
      await flush();
      if (dirty) return;
      await exclusive(async () => {
        await applyImport(id);
        await onreplaced();
      });
      notice = t("backup.imported");
    });

  const undo = () =>
    run(async () => {
      if (dirty) return;
      await flush();
      if (dirty) return;
      await exclusive(async () => {
        await undoImport();
        await onreplaced();
      });
      notice = t("backup.undone");
    });

  function cancel() {
    preview = null;
    void cancelImport().catch(() => undefined);
  }

  const focus = (node: HTMLElement) => node.focus();

  // A save may end the chance to undo.
  $effect(() => {
    if (!dirty) void refreshUndo();
  });

  onMount(() => () => {
    if (preview) cancel();
  });
</script>

<div class="card">
  <p class="muted">{t("backup.hint")}</p>
  <p class="warn">{t("backup.warning")}</p>
  {#if dirty}<p class="warn">{t("backup.dirty")}</p>{/if}
  <div class="row">
    <button type="button" onclick={save} disabled={busy || dirty}>{t("backup.export")}</button>
    <button type="button" onclick={choose} disabled={busy || dirty}>{t("backup.import")}</button>
    {#if undoable}
      <button type="button" onclick={undo} disabled={busy || dirty}>{t("backup.undo")}</button>
    {/if}
  </div>

  <div aria-live="polite">
    {#if notice}<p class="muted">{notice}</p>{/if}
    {#if error}<p class="error">{t("error.generic", { message: error })}</p>{/if}
    {#if refused}
      <p class="error">{t(`backup.refused.${refused.reason}`)}</p>
      {#if refused.detail}<p class="error detail">{refused.detail}</p>{/if}
    {/if}
  </div>

  {#if preview}
    <div class="preview" role="alertdialog" aria-labelledby="backup-preview-title">
      <h3 id="backup-preview-title">{t("backup.preview.title")}</h3>
      <p>
        {t("backup.preview.summary", {
          pages: preview.pages,
          buttons: preview.buttons,
          images: preview.images,
        })}
      </p>
      <ImportActions actions={preview.actions} />
      <p>{t("backup.preview.replace")}</p>
      <div class="row">
        <button type="button" class="danger" onclick={confirm} disabled={busy || dirty}>
          {t("backup.confirm")}
        </button>
        <button type="button" onclick={cancel} use:focus>{t("button.cancel")}</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .card {
    padding-bottom: 1rem;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }
  .warn {
    color: var(--color-warn);
  }
  .preview {
    border-top: 1px solid var(--color-border);
    margin-top: 0.8rem;
  }
  h3 {
    font-size: 1rem;
  }
  .detail {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    unicode-bidi: isolate;
  }
</style>
