<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import type { WorldCard, WorldEdge } from '$lib/tauri';

  let { nodes, edges }: { nodes: WorldCard[]; edges: WorldEdge[] } = $props();

  let svgEl: SVGSVGElement;
  let containerEl: HTMLDivElement;
  let width = $state(600);
  let height = $state(450);

  // Simple force-directed layout state
  interface SimNode {
    id: string;
    x: number;
    y: number;
    vx: number;
    vy: number;
    title: string;
    cardType: string;
    axisLayer: string | null;
    content: string;
    seedResonance: number | null;
    source: string;
    status: string;
    isSeed: boolean;
    pinned: boolean;
  }

  let simNodes = $state<SimNode[]>([]);
  let animFrame: number | undefined;

  // Zoom & pan state
  let scale = $state(1);
  let viewX = $state(0);
  let viewY = $state(0);
  let isPanning = $state(false);
  let panStartX = 0;
  let panStartY = 0;
  let panStartViewX = 0;
  let panStartViewY = 0;

  // Node drag state
  let dragNodeId: string | null = null;
  let dragStartX = 0;
  let dragStartY = 0;
  let didDrag = false;

  // Card overlay state
  let selectedNode = $state<SimNode | null>(null);
  let overlayX = $state(0);
  let overlayY = $state(0);

  const typeColors: Record<string, string> = {
    seed: '#c9a55a',
    faction: '#58a6ff',
    npc: '#e3a508',
    location: '#4a8c5c',
    tension: '#f85149',
    history: '#a371d6',
    theme: '#da7b26',
  };

  // Build a lookup map for O(1) edge rendering
  let nodeMap = $derived(new Map(simNodes.map(n => [n.id, n])));

  // Re-initialize simulation when props change
  $effect(() => {
    // Establish reactive dependency on nodes and edges only
    const currentNodes = nodes;
    void edges; // track edges for edge-attraction changes

    // Cancel any running animation
    if (animFrame) {
      cancelAnimationFrame(animFrame);
      animFrame = undefined;
    }

    // Measure SVG dimensions into LOCAL variables — never read width/height $state
    // here, or writing them causes a circular re-trigger of this effect.
    let w = 600;
    let h = 450;
    if (svgEl) {
      const rect = svgEl.getBoundingClientRect();
      w = rect.width > 0 ? rect.width : 600;
      h = rect.height > 0 ? Math.max(rect.height, 450) : 450;
    }
    // Update the SVG viewBox state (write-only from this effect's perspective)
    width = w;
    height = h;

    // Reset zoom/pan on new data
    scale = 1;
    viewX = 0;
    viewY = 0;
    selectedNode = null;

    const cx = w / 2;
    const cy = h / 2;
    const nonSeed = currentNodes.filter(n => n.card_type !== 'seed');
    const newNodes = currentNodes.map((n, i) => {
      const isSeed = n.card_type === 'seed';
      // Distribute non-seed nodes evenly around a ring with slight radial jitter
      const nonSeedIdx = nonSeed.indexOf(n);
      const angle = isSeed
        ? 0
        : (2 * Math.PI * nonSeedIdx) / Math.max(nonSeed.length, 1) +
          (Math.random() - 0.5) * 0.3;
      const r = isSeed ? 0 : 130 + Math.random() * 90;
      return {
        id: n.id,
        x: cx + Math.cos(angle) * r,
        y: cy + Math.sin(angle) * r,
        vx: 0,
        vy: 0,
        title: n.title,
        cardType: n.card_type,
        axisLayer: n.axis_layer,
        content: n.content,
        seedResonance: n.seed_resonance,
        source: n.source,
        status: n.status,
        isSeed,
        pinned: isSeed, // Seed stays fixed at center
      };
    });
    simNodes = newNodes;

    // Start simulation via rAF — outside reactive tracking, safe to mutate simNodes
    if (newNodes.length > 0) {
      let tick = 0;
      const maxTicks = 200;
      function simulate() {
        if (tick >= maxTicks) return;
        tick++;
        step();
        animFrame = requestAnimationFrame(simulate);
      }
      animFrame = requestAnimationFrame(simulate);
    }
  });

  onDestroy(() => {
    if (animFrame) cancelAnimationFrame(animFrame);
  });

  function step() {
    const alpha = 0.3;
    const repulsion = 4000;
    const attraction = 0.003;
    const centerGravity = 0.004;
    const cx = width / 2;
    const cy = height / 2;

    // Repulsion between all pairs
    for (let i = 0; i < simNodes.length; i++) {
      for (let j = i + 1; j < simNodes.length; j++) {
        const a = simNodes[i];
        const b = simNodes[j];
        let dx = a.x - b.x;
        let dy = a.y - b.y;
        let dist = Math.sqrt(dx * dx + dy * dy) || 1;
        let force = repulsion / (dist * dist);
        let fx = (dx / dist) * force;
        let fy = (dy / dist) * force;
        if (!a.pinned) { a.vx += fx; a.vy += fy; }
        if (!b.pinned) { b.vx -= fx; b.vy -= fy; }
      }
    }

    // Attraction along edges
    const lookup = new Map(simNodes.map(n => [n.id, n]));
    for (const edge of edges) {
      const a = lookup.get(edge.source_id);
      const b = lookup.get(edge.target_id);
      if (!a || !b) continue;
      let dx = b.x - a.x;
      let dy = b.y - a.y;
      let dist = Math.sqrt(dx * dx + dy * dy) || 1;
      let force = dist * attraction;
      if (!a.pinned) { a.vx += dx * force; a.vy += dy * force; }
      if (!b.pinned) { b.vx -= dx * force; b.vy -= dy * force; }
    }

    // Center gravity
    for (const n of simNodes) {
      if (n.pinned) continue;
      n.vx += (cx - n.x) * centerGravity;
      n.vy += (cy - n.y) * centerGravity;
      // (Seed is pinned so this branch never fires, but kept for safety)
      if (n.isSeed) {
        n.vx += (cx - n.x) * 0.1;
        n.vy += (cy - n.y) * 0.1;
      }
    }

    // Apply velocity with damping
    for (const n of simNodes) {
      if (n.pinned) continue;
      n.vx *= 0.6;
      n.vy *= 0.6;
      n.x += n.vx * alpha;
      n.y += n.vy * alpha;
      // Constrain to bounds
      n.x = Math.max(30, Math.min(width - 30, n.x));
      n.y = Math.max(30, Math.min(height - 30, n.y));
    }

    simNodes = simNodes; // trigger reactivity
  }

  function nodeColor(type: string): string {
    return typeColors[type] ?? '#8b8680';
  }

  function nodeRadius(node: SimNode): number {
    return node.isSeed ? 12 : 8;
  }

  function edgeColor(type: string): string {
    if (type === 'tension') return '#f85149';
    if (type === 'complement') return '#58a6ff';
    if (type === 'related') return '#5a5550';
    return '#4a3f35';
  }

  // Convert screen coordinates to SVG coordinates
  function screenToSvg(clientX: number, clientY: number): { x: number; y: number } {
    const rect = svgEl.getBoundingClientRect();
    const svgX = ((clientX - rect.left) / rect.width) * width;
    const svgY = ((clientY - rect.top) / rect.height) * height;
    return {
      x: (svgX - viewX) / scale,
      y: (svgY - viewY) / scale,
    };
  }

  // Zoom handler
  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    const zoomFactor = 0.1;
    const direction = e.deltaY < 0 ? 1 : -1;
    const newScale = Math.max(0.2, Math.min(5, scale + direction * zoomFactor * scale));

    // Zoom toward cursor position
    const rect = svgEl.getBoundingClientRect();
    const cursorSvgX = ((e.clientX - rect.left) / rect.width) * width;
    const cursorSvgY = ((e.clientY - rect.top) / rect.height) * height;

    viewX = cursorSvgX - (cursorSvgX - viewX) * (newScale / scale);
    viewY = cursorSvgY - (cursorSvgY - viewY) * (newScale / scale);
    scale = newScale;
  }

  // Pan + drag handlers
  function handleMouseDown(e: MouseEvent) {
    // Check if we clicked on a node
    const target = e.target as Element;
    const nodeGroup = target.closest('.graph-node');
    if (nodeGroup) {
      const nodeId = nodeGroup.getAttribute('data-node-id');
      if (nodeId) {
        dragNodeId = nodeId;
        dragStartX = e.clientX;
        dragStartY = e.clientY;
        didDrag = false;
        e.preventDefault();
        return;
      }
    }

    // Otherwise, start panning
    isPanning = true;
    panStartX = e.clientX;
    panStartY = e.clientY;
    panStartViewX = viewX;
    panStartViewY = viewY;
    e.preventDefault();
  }

  function handleMouseMove(e: MouseEvent) {
    if (dragNodeId) {
      const node = simNodes.find(n => n.id === dragNodeId);
      if (node) {
        const dx = e.clientX - dragStartX;
        const dy = e.clientY - dragStartY;
        if (Math.abs(dx) > 3 || Math.abs(dy) > 3) {
          didDrag = true;
        }
        const svgCoord = screenToSvg(e.clientX, e.clientY);
        node.x = svgCoord.x;
        node.y = svgCoord.y;
        node.pinned = true;
        node.vx = 0;
        node.vy = 0;
        simNodes = simNodes; // trigger reactivity
      }
      return;
    }

    if (isPanning) {
      const dx = e.clientX - panStartX;
      const dy = e.clientY - panStartY;
      // Convert screen pixels to SVG units
      const rect = svgEl.getBoundingClientRect();
      viewX = panStartViewX + (dx / rect.width) * width;
      viewY = panStartViewY + (dy / rect.height) * height;
    }
  }

  function handleMouseUp(e: MouseEvent) {
    if (dragNodeId) {
      if (!didDrag) {
        // This was a click, not a drag — show card overlay
        const node = simNodes.find(n => n.id === dragNodeId);
        if (node) {
          showOverlay(node, e.clientX, e.clientY);
        }
      }
      dragNodeId = null;
      return;
    }

    if (isPanning) {
      isPanning = false;
    }
  }

  function showOverlay(node: SimNode, clientX: number, clientY: number) {
    if (selectedNode?.id === node.id) {
      selectedNode = null;
      return;
    }
    selectedNode = node;
    // Position overlay relative to the container
    const containerRect = containerEl.getBoundingClientRect();
    overlayX = Math.min(clientX - containerRect.left + 12, containerRect.width - 300);
    overlayY = Math.min(clientY - containerRect.top - 20, containerRect.height - 200);
    // Clamp to stay in view
    overlayX = Math.max(8, overlayX);
    overlayY = Math.max(8, overlayY);
  }

  function dismissOverlay() {
    selectedNode = null;
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape' && selectedNode) {
      dismissOverlay();
    }
  }

  // Dismiss overlay when clicking empty SVG space
  function handleSvgClick(e: MouseEvent) {
    const target = e.target as Element;
    if (!target.closest('.graph-node') && selectedNode) {
      dismissOverlay();
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={containerEl}
  class="graph-container"
  class:grabbing={isPanning}
>
  <svg
    bind:this={svgEl}
    viewBox="0 0 {width} {height}"
    class="graph-svg"
    onwheel={handleWheel}
    onmousedown={handleMouseDown}
    onmousemove={handleMouseMove}
    onmouseup={handleMouseUp}
    onmouseleave={handleMouseUp}
    onclick={handleSvgClick}
  >
    <g transform="translate({viewX}, {viewY}) scale({scale})">
      <!-- Edges -->
      {#each edges as edge}
        {@const src = nodeMap.get(edge.source_id)}
        {@const tgt = nodeMap.get(edge.target_id)}
        {#if src && tgt}
          <line
            x1={src.x} y1={src.y} x2={tgt.x} y2={tgt.y}
            stroke={edgeColor(edge.edge_type)}
            stroke-width={edge.weight > 0.7 ? 1.5 : 1}
            stroke-opacity="0.5"
          />
        {/if}
      {/each}

      <!-- Nodes -->
      {#each simNodes as node}
        <g class="graph-node" data-node-id={node.id}>
          <circle
            cx={node.x} cy={node.y} r={nodeRadius(node)}
            fill={nodeColor(node.cardType)}
            stroke="#1a1a1a" stroke-width="2"
            opacity="0.9"
            class="node-circle"
          />
          <text
            x={node.x} y={node.y + nodeRadius(node) + 12}
            text-anchor="middle"
            fill="#8b8680"
            font-size="10"
          >
            {node.title.length > 18 ? node.title.slice(0, 16) + '...' : node.title}
          </text>
        </g>
      {/each}
    </g>

    <!-- Legend (outside transform group so it stays fixed) -->
    {#each Object.entries(typeColors) as [type, color], i}
      <g transform="translate(10, {height - 108 + i * 14})">
        <circle cx="5" cy="0" r="4" fill={color} />
        <text x="14" y="3" fill="#6b6560" font-size="9">{type}</text>
      </g>
    {/each}
  </svg>

  <!-- Card overlay (HTML positioned over SVG) -->
  {#if selectedNode}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="card-overlay"
      style="left: {overlayX}px; top: {overlayY}px;"
      onclick={(e: MouseEvent) => e.stopPropagation()}
    >
      <div class="card-overlay-header">
        <span class="card-type-badge" style="background: {nodeColor(selectedNode.cardType)}">
          {selectedNode.cardType}
        </span>
        <button class="card-overlay-close" onclick={dismissOverlay}>x</button>
      </div>
      <h4 class="card-overlay-title">{selectedNode.title}</h4>
      {#if selectedNode.axisLayer}
        <div class="card-overlay-meta">Axis: {selectedNode.axisLayer}</div>
      {/if}
      {#if selectedNode.seedResonance != null}
        <div class="card-overlay-meta">Resonance: {selectedNode.seedResonance.toFixed(2)}</div>
      {/if}
      <div class="card-overlay-meta">Source: {selectedNode.source} | Status: {selectedNode.status}</div>
      {#if selectedNode.content}
        <p class="card-overlay-content">{selectedNode.content}</p>
      {/if}
    </div>
  {/if}
</div>

<style>
  .graph-container {
    position: relative;
    overflow: hidden;
    cursor: grab;
    border-radius: 8px;
  }

  .graph-container.grabbing {
    cursor: grabbing;
  }

  .graph-svg {
    width: 100%;
    height: 450px;
    background: #151515;
    border: 1px solid #2a2a2a;
    border-radius: 8px;
    display: block;
    user-select: none;
  }

  .node-circle {
    cursor: pointer;
  }

  .graph-node {
    cursor: pointer;
  }

  .card-overlay {
    position: absolute;
    background: #1a1a1a;
    border: 1px solid #2a2a2a;
    border-radius: 8px;
    padding: 12px;
    width: 280px;
    max-height: 320px;
    overflow-y: auto;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.6);
    z-index: 10;
  }

  .card-overlay-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 6px;
  }

  .card-type-badge {
    display: inline-block;
    padding: 1px 8px;
    border-radius: 4px;
    font-size: 11px;
    font-weight: 600;
    color: #1a1a1a;
    text-transform: uppercase;
    letter-spacing: 0.5px;
  }

  .card-overlay-close {
    background: none;
    border: none;
    color: #8b8680;
    cursor: pointer;
    font-size: 16px;
    line-height: 1;
    padding: 2px 6px;
    border-radius: 4px;
  }

  .card-overlay-close:hover {
    color: #e8e6e3;
    background: #2a2a2a;
  }

  .card-overlay-title {
    color: #e8e6e3;
    font-size: 15px;
    margin: 0 0 8px 0;
    font-weight: 600;
  }

  .card-overlay-meta {
    color: #8b8680;
    font-size: 11px;
    margin-bottom: 3px;
  }

  .card-overlay-content {
    color: #c5c0b8;
    font-size: 12px;
    line-height: 1.5;
    margin: 8px 0 0 0;
    white-space: pre-wrap;
    word-break: break-word;
  }
</style>
