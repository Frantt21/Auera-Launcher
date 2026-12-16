<script>
  let { size = 14, label = "" } = $props();
</script>

<span
  class="spinner"
  class:with-label={label}
  style={`--spinner-size:${size}px`}
  role={label ? "status" : undefined}
  aria-label={label || undefined}
  aria-hidden={label ? undefined : "true"}
>
  <span class="spinner-ring"></span>
  {#if label}<span class="spinner-label">{label}</span>{/if}
</span>

<style>
  .spinner {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    line-height: 0;
  }

  .spinner-ring {
    width: var(--spinner-size);
    height: var(--spinner-size);
    flex: 0 0 auto;
    border: 2px solid currentColor;
    border-right-color: transparent;
    border-radius: 50%;
    opacity: 0.9;
    animation: spinner-spin 0.7s linear infinite;
  }

  .spinner-label {
    line-height: 1.2;
  }

  @keyframes spinner-spin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spinner-ring {
      animation-duration: 1.4s;
    }
  }
</style>
