<script>
  let { platform = "windows", size = 14 } = $props();
</script>

{#if platform === "linux"}
  <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M12 2c-2.2 0-3.8 1.8-3.8 4.2 0 1.4.4 2.5.9 3.4-.9 1.2-2.4 2.8-2.4 4.7 0 1.3.7 2.3 1.8 2.8-.3.8-1.1 1.3-2.1 1.3v1.6c1.5 0 2.8-.7 3.6-1.8.6.2 1.2.3 1.9.3s1.3-.1 1.9-.3c.8 1.1 2.1 1.8 3.6 1.8v-1.6c-1 0-1.8-.5-2.1-1.3 1.1-.5 1.8-1.5 1.8-2.8 0-1.9-1.5-3.5-2.4-4.7.5-.9.9-2 .9-3.4C15.8 3.8 14.2 2 12 2Zm-1.3 3.1c.2.6.7 1 1.3 1s1.1-.4 1.3-1c-.3.8-.7 1.2-1.3 1.2s-1-.4-1.3-1.2Z" />
  </svg>
{:else}
  <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M3 4.6 10.7 3.5v8H3V4.6Zm8.8-1.3L21 2v9.5h-9.2V3.3ZM3 12.5h7.7v8L3 19.4v-6.9Zm8.8 0H21V22l-9.2-1.3v-8.2Z" />
  </svg>
{/if}
