<script lang="ts"></script>

<div class="brand">
  <svg viewBox="0 0 36 36" aria-hidden="true">
    <path
      d="M12 2h22l-5 8H12a2 2 0 0 0 0 4h3l-5 7.8A10 10 0 0 1 12 2ZM24 34H2l5-8h17a2 2 0 0 0 0-4h-3l5-7.8A10 10 0 0 1 24 34Z"
    />
    <path d="M19 14h4l-5 8h-4z" />
  </svg>
  Spil
</div>

<style>
  .brand {
    display: flex;
    align-items: center;
    gap: clamp(var(--space-2), 2vw, var(--space-3));
    line-height: 1;
    font-size: clamp(1.5rem, 4vmin, 2.125rem);
    font-weight: 750;
    letter-spacing: -0.055em;
  }

  svg {
    width: 1.08em;
    fill: var(--accent-ink);
  }
</style>
