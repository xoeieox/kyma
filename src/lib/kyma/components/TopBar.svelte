<script lang="ts">
  // 48px app bar: wordmark, Play / Create pills, Settings.
  const { active, crumb = '' }: { active: 'play' | 'create' | 'community' | 'settings'; crumb?: string } = $props();

  // kyma-version-stamp-v1: compile-time build identity (see vite.config.js define).
  const stamp = __KYM_VERSION__;
</script>

<header class="topbar">
  <a aria-label="Kyma home" class="wordmark" href="/">kyma</a>
  <nav class="pills" aria-label="Sections">
    <a aria-label="Play" href="/play" class:on={active === 'play'} aria-current={active === 'play' ? 'page' : undefined}>Play</a>
    <a aria-label="Create" href="/create" class:on={active === 'create'} aria-current={active === 'create' ? 'page' : undefined}>Create</a>
    <a aria-label="Community" href="/community" class:on={active === 'community'} aria-current={active === 'community' ? 'page' : undefined}>Community</a>
  </nav>
  {#if crumb}<span class="crumb">{crumb}</span>{/if}
  <span class="spacer"></span>
  <span class="version-chip" title={stamp}>{stamp}</span>
  <a aria-label="Settings" class="settings" class:on={active === 'settings'} href="/settings" aria-current={active === 'settings' ? 'page' : undefined}>Settings</a>
</header>

<style>
  .topbar {
    height: 48px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 22px;
    padding: 0 20px;
    border-bottom: 1px solid var(--line);
  }
  .wordmark {
    font-family: var(--prose);
    font-style: italic;
    font-size: 21px;
    color: var(--ink) !important;
    text-decoration: none;
  }
  .pills {
    display: flex;
    gap: 4px;
    font-size: 14px;
  }
  .pills a {
    padding: 4px 12px;
    border-radius: 999px;
    border: 1px solid transparent;
    color: var(--ink2);
    text-decoration: none;
  }
  .pills a.on {
    background: var(--panel);
    border-color: var(--line);
    font-weight: 700;
    color: var(--ink);
  }
  .crumb {
    font-size: 13.5px;
    color: var(--muted);
    margin-left: -10px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .spacer {
    flex: 1;
  }
  .version-chip {
    /* kyma-version-stamp-v1: muted, non-interactive build identity chip. */
    font-size: 13.5px;
    color: var(--muted);
    white-space: nowrap;
  }
  @media (max-width: 520px) {
    .version-chip { display: none; }
  }
  .settings {
    color: var(--ink2) !important;
    font-size: 13.5px;
    text-decoration: none;
  }
  .settings.on {
    color: var(--ink) !important;
    font-weight: 700;
  }
</style>
