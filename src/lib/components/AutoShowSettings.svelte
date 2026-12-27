<script lang="ts">
  import { type AutoShow, listPrograms } from "#lib/api/config.ts";
  import { errorMessage } from "#lib/api/status.ts";
  import { autoShowRule, notChosen, programIssue } from "#lib/editor/model.ts";
  import { t } from "#lib/i18n/index.ts";

  let {
    rule,
    onchange,
  }: { rule: AutoShow | null | undefined; onchange: (rule: AutoShow | null) => void } = $props();

  let name = $state("");
  let problem = $state("");
  /** The programs open on the PC while the picker is shown. */
  let open = $state<string[] | null>(null);

  const programs = $derived(rule?.programs ?? []);
  const games = $derived(rule?.games ?? false);
  const offered = $derived(open ? notChosen(open, programs) : []);

  function add(program: string): boolean {
    const issue = programIssue(program, programs);
    problem = issue ? t(issue) : "";
    if (!issue) onchange(autoShowRule([...programs, program], games));
    return !issue;
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (add(name.trim())) name = "";
  }

  function remove(program: string) {
    problem = "";
    onchange(
      autoShowRule(
        programs.filter((p) => p !== program),
        games,
      ),
    );
  }

  async function pick() {
    if (open) {
      open = null;
      return;
    }
    try {
      open = await listPrograms();
      problem = "";
    } catch (e) {
      problem = errorMessage(e);
    }
  }
</script>

<fieldset>
  <legend>{t("auto.title")}</legend>
  <label class="inline">
    <input
      type="checkbox"
      checked={games}
      onchange={(e) => onchange(autoShowRule(programs, e.currentTarget.checked))}
    />
    {t("auto.games")}
  </label>
  <p>{t("auto.programs")}</p>
  {#if programs.length > 0}
    <ul>
      {#each programs as program (program)}
        <li>
          <span>{program}</span>
          <button
            type="button"
            aria-label={t("auto.remove", { name: program })}
            onclick={() => remove(program)}
          >
            ×
          </button>
        </li>
      {/each}
    </ul>
  {/if}
  <form onsubmit={submit}>
    <label>
      {t("auto.program")}
      <input bind:value={name} placeholder="obs64.exe" autocomplete="off" spellcheck="false" />
    </label>
    <button type="submit" disabled={name.trim() === ""}>{t("auto.add")}</button>
    <button type="button" aria-expanded={open !== null} onclick={pick}>
      {open ? t("auto.pick.close") : t("auto.pick")}
    </button>
  </form>
  {#if open}
    {#if offered.length > 0}
      <ul class="offered">
        {#each offered as program (program)}
          <li>
            <button
              type="button"
              aria-label={t("auto.pick.add", { name: program })}
              onclick={() => add(program)}
            >
              + {program}
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="muted">{t("auto.pick.none")}</p>
    {/if}
  {/if}
  <div aria-live="polite">
    {#if problem}<p class="error">{problem}</p>{/if}
  </div>
  <p class="muted">{t("auto.hint")}</p>
</fieldset>

<style>
  fieldset {
    display: grid;
    gap: 0.5rem;
    min-width: 0;
    margin: 0;
    border: 1px solid var(--color-border);
    border-radius: 8px;
  }
  legend {
    color: var(--color-accent);
    padding: 0 0.4rem;
  }
  p {
    margin: 0;
    font-size: 0.85rem;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }
  li {
    display: flex;
    gap: 0.4rem;
    align-items: center;
  }
  li span {
    overflow-wrap: anywhere;
  }
  ul:not(.offered) li {
    border: 1px solid var(--color-border);
    border-radius: 6px;
    padding: 0.1rem 0.2rem 0.1rem 0.5rem;
  }
  ul:not(.offered) li button {
    padding: 0.1rem 0.45rem;
  }
  .offered {
    max-height: 10rem;
    overflow-y: auto;
  }
  form {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: end;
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
  .inline {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    color: var(--color-text);
  }
  .muted {
    color: var(--color-muted);
  }
  .error {
    color: var(--color-danger);
  }
</style>
