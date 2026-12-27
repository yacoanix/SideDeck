<script lang="ts">
  import { imageUri } from "#lib/api/images.ts";

  /** A stored picture, with the text icon while it loads or when it is missing. */
  let { id, fallback = "" }: { id: string; fallback?: string } = $props();

  let uri = $state<string | null>(null);
  $effect(() => {
    const wanted = id;
    uri = null;
    imageUri(wanted)
      .then((found) => {
        if (wanted === id) uri = found;
      })
      .catch(() => {});
  });
</script>

{#if uri}
  <img src={uri} alt="" />
{:else}
  <span>{fallback}</span>
{/if}

<style>
  img {
    width: 2rem;
    height: 2rem;
    object-fit: contain;
  }
  span {
    font-size: 1.5rem;
    line-height: 1;
  }
</style>
