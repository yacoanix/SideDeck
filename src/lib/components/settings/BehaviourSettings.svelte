<script lang="ts">
  import { onMount } from "svelte";
  import { getAutostart, onAutostartChanged, setAutostart } from "#lib/api/config.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import type { ConfigStore } from "#lib/editor/config-store.svelte.ts";
  import { t } from "#lib/i18n/index.ts";
  import SettingRow from "./SettingRow.svelte";

  let { store }: { store: ConfigStore } = $props();
  const view = $derived(store.view!);

  /** Kept by Windows, not in the config. */
  let autostart = $state(false);

  async function toggleAutostart(input: HTMLInputElement) {
    const wanted = input.checked;
    autostart = wanted;
    try {
      autostart = await setAutostart(wanted);
      store.report("autostart", null);
    } catch (e) {
      autostart = await getAutostart().catch(() => !wanted);
      store.report("autostart", errorMessage(e));
    }
  }

  onMount(() => {
    void getAutostart()
      .then((on) => (autostart = on))
      .catch(() => undefined);
    let off: (() => void) | undefined;
    void onAutostartChanged((on) => (autostart = on)).then((fn) => (off = fn));
    return () => off?.();
  });
</script>

<div class="card">
  <SettingRow
    title={t("settings.autostart")}
    hint={t("settings.autostart.hint")}
    for="autostart"
    note={store.notes.autostart}
  >
    <input
      id="autostart"
      class="switch"
      type="checkbox"
      role="switch"
      checked={autostart}
      onchange={(e) => void toggleAutostart(e.currentTarget)}
    />
  </SettingRow>
  <SettingRow
    title={t("settings.autoPages")}
    hint={t("settings.autoPages.hint")}
    for="auto-pages"
    note={store.notes.autoPages}
  >
    <input
      id="auto-pages"
      class="switch"
      type="checkbox"
      role="switch"
      checked={view.autoPages}
      onchange={(e) => store.change("autoPages", { autoPages: e.currentTarget.checked })}
    />
  </SettingRow>
</div>
