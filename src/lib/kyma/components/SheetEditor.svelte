<script lang="ts">
  // The numbers a pack uses for one combatant (d20 core): HP, AC, initiative
  // from agility, and up to four moves. Edits the sheet in place.
  import type { CombatSheet } from '$lib/kyma/encounter';

  // `who` starts every control's label ("Brick: HP"), so two sheets open at
  // once are told apart by the computer-use lane.
  let { sheet = $bindable(), heals = true, who = '' }: { sheet: CombatSheet; heals?: boolean; who?: string } = $props();
</script>

<div class="ed">
  <div class="row">
    <label>HP <input aria-label="{who ? `${who}: ` : ''}HP" type="number" bind:value={sheet.hp} min="1" max="200" /></label>
    <label>AC <input aria-label="{who ? `${who}: ` : ''}AC" type="number" bind:value={sheet.ac} min="5" max="25" /></label>
    <label title="Initiative bonus from agility: d20 + this decides turn order">Init <input aria-label="{who ? `${who}: ` : ''}Initiative" type="number" bind:value={sheet.init} min="-2" max="4" /></label>
  </div>
  {#each sheet.actions as a, i (i)}
    <div class="move">
      <input class="mv" bind:value={a.name} aria-label="{who ? `${who}: ` : ''}Move {i + 1} name" />
      <label title="Added to the d20">+<input aria-label="{who ? `${who}: ` : ''}{a.name || `Move ${i + 1}`} bonus" type="number" bind:value={a.bonus} min="-5" max="10" /></label>
      <label title="Damage dice such as 1d8+2 (a heal's dice is how much it heals). Blank uses the fixed number.">{a.amount < 0 ? 'heal' : 'dmg'} <input aria-label="{who ? `${who}: ` : ''}{a.name || `Move ${i + 1}`} dice" class="dice" bind:value={a.dice} placeholder={String(Math.abs(a.amount))} /></label>
      <button class="x" onclick={() => sheet.actions.splice(i, 1)} aria-label="{who ? `${who}: ` : ''}Remove {a.name || `move ${i + 1}`}">×</button>
      {#if a.effect}
        <span class="eff">
          <input bind:value={a.effect.name} aria-label="{who ? `${who}: ` : ''}{a.name || `Move ${i + 1}`} effect" />
          <label><input aria-label="{who ? `${who}: ` : ''}{a.name || `Move ${i + 1}`} effect chance" type="number" bind:value={a.effect.chance} min="1" max="100" />%</label>
          <label>+<input aria-label="{who ? `${who}: ` : ''}{a.name || `Move ${i + 1}`} effect extra" type="number" bind:value={a.effect.extra} min="1" max="12" /></label>
          <button class="x" onclick={() => (a.effect = null)} aria-label="{who ? `${who}: ` : ''}Remove the effect from {a.name || `move ${i + 1}`}">×</button>
        </span>
      {:else if a.amount >= 0}
        <button aria-label="{who ? `${who}: ` : ''}Add an effect to {a.name || `move ${i + 1}`}" class="lk" onclick={() => (a.effect = { name: 'Poison', chance: 30, extra: 2 })}>+ effect</button>
      {/if}
    </div>
  {/each}
  {#if sheet.actions.length < 4}
    <div class="row">
      <button aria-label="{who ? `${who}: ` : ''}Add an attack" class="lk" onclick={() => sheet.actions.push({ name: 'Strike', bonus: 2, amount: 4, dice: '1d6+1', reach: 'engaged' })}>+ attack</button>
      {#if heals}<button aria-label="{who ? `${who}: ` : ''}Add a heal" class="lk" onclick={() => sheet.actions.push({ name: 'Heal', bonus: 0, amount: -4, dice: '1d6+1', reach: 'near' })}>+ heal</button>{/if}
    </div>
  {/if}
</div>

<style>
  .ed {
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-top: 1px solid var(--line);
    padding-top: 7px;
    font: 12px var(--ui);
    color: var(--ink2);
  }
  .row,
  .move {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 3px;
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  input {
    font: 12px var(--ui);
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--raise);
    color: var(--ink);
    padding: 2px 4px;
    min-width: 0;
  }
  input[type='number'] {
    width: 38px;
  }
  .dice {
    width: 54px;
  }
  .mv {
    flex: 1 1 70px;
  }
  .eff {
    display: flex;
    gap: 5px;
    align-items: center;
    width: 100%;
    padding-left: 10px;
  }
  .eff input:not([type='number']) {
    width: 80px;
  }
  .lk,
  .x {
    background: none;
    border: none;
    color: var(--kyma);
    cursor: pointer;
    font: 12px var(--ui);
    padding: 1px 3px;
  }
  .x {
    color: var(--muted);
  }
</style>
