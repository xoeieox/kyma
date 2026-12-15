import { invoke } from '@tauri-apps/api/core';

// --- Types matching Rust models ---

export interface World {
  id: string;
  name: string;
  seed_preview: string | null;
  deleted_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface Campaign {
  id: string;
  world_id: string;
  name: string;
  game_system: string | null;
  campaign_seed: string | null;
  campaign_seed_preview: string | null;
  deleted_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface Seed {
  center_text: string;
  axis_above: string | null;
  axis_here: string | null;
  axis_below: string | null;
  sealed: boolean;
  created_at: string;
  updated_at: string;
}

export interface WorldCard {
  id: string;
  card_type: string;
  title: string;
  content: string;
  content_known: string | null;
  content_learned: string | null;
  content_secret: string | null;
  learned_visible: boolean;
  axis_layer: string | null;
  seed_resonance: number | null;
  seed_resonance_note: string | null;
  source: string;
  status: string;
  graph_x: number | null;
  graph_y: number | null;
  metadata_json: string | null;
  is_anchor: boolean;
  created_at: string;
  updated_at: string;
}

export interface WorldEdge {
  id: string;
  source_id: string;
  target_id: string;
  edge_type: string;
  label: string | null;
  weight: number;
  bidirectional: boolean;
  propagates: boolean;
  created_at: string;
}

export interface EntityMatch {
  card_id: string;
  card_title: string;
  matched_text: string;
  similarity: number;
  start: number;
  end: number;
}

export interface StructuralContext {
  card_count: number;
  edge_count: number;
  card_counts_by_type: Record<string, number>;
  gaps: string[];
  entity_matches: EntityMatch[];
  graph_components: number;
  isolated_nodes: string[];
}

export interface ExplorationExchange {
  id: string;
  phase: string;
  turn: number;
  gm_text: string;
  llm_response: string;
  cpu_context_json: string | null;
  cards_extracted_json: string | null;
  model_used: string | null;
  created_at: string;
}

export interface ExploreResponse {
  llm_text: string;
  proposed_cards: WorldCard[];
  proposed_edges: WorldEdge[];
  /** IDs of existing cards that were updated in-place by card evolution. */
  updated_card_ids: string[];
  phase: string;
  exchange_number: number;
  structural_context: StructuralContext | null;
}

// --- World commands (cosmogonic substrate, system-agnostic) ---

export function createWorld(name: string): Promise<World> {
  return invoke('create_world', { name });
}

export function listWorlds(): Promise<World[]> {
  return invoke('list_worlds');
}

export function listTrashedWorlds(): Promise<World[]> {
  return invoke('list_trashed_worlds');
}

export function openWorld(id: string): Promise<World> {
  return invoke('open_world', { id });
}

export function renameWorld(id: string, name: string): Promise<World> {
  return invoke('rename_world', { id, name });
}

export function deleteWorld(id: string): Promise<void> {
  return invoke('delete_world', { id });
}

export function restoreWorld(id: string): Promise<void> {
  return invoke('restore_world', { id });
}

export function purgeWorld(id: string): Promise<void> {
  return invoke('purge_world', { id });
}

// --- Campaign commands (lens over a world) ---

export function createCampaign(
  worldId: string,
  name: string,
  gameSystem?: string | null,
  campaignSeed?: string | null,
): Promise<Campaign> {
  return invoke('create_campaign', {
    worldId,
    name,
    gameSystem: gameSystem ?? null,
    campaignSeed: campaignSeed ?? null,
  });
}

export function listCampaigns(): Promise<Campaign[]> {
  return invoke('list_campaigns');
}

export function listCampaignsInWorld(worldId: string): Promise<Campaign[]> {
  return invoke('list_campaigns_in_world', { worldId });
}

export function openCampaign(id: string): Promise<Campaign> {
  return invoke('open_campaign', { id });
}

export function renameCampaign(id: string, name: string): Promise<Campaign> {
  return invoke('rename_campaign', { id, name });
}

export function deleteCampaign(id: string): Promise<void> {
  return invoke('delete_campaign', { id });
}

export function restoreCampaign(id: string): Promise<void> {
  return invoke('restore_campaign', { id });
}

export function updateCampaignGameSystem(id: string, gameSystem: string | null): Promise<void> {
  return invoke('update_campaign_game_system', { id, gameSystem });
}

export function updateCampaignSeed(id: string, campaignSeed: string): Promise<Campaign> {
  return invoke('update_campaign_seed', { id, campaignSeed });
}

export function listTrashedCampaigns(): Promise<Campaign[]> {
  return invoke('list_trashed_campaigns');
}

export function purgeCampaign(id: string): Promise<void> {
  return invoke('purge_campaign', { id });
}

// --- Seed commands ---

export function setSeed(centerText: string): Promise<Seed> {
  return invoke('set_seed', { centerText });
}

export function setSeedAxis(axis: string, text: string): Promise<Seed> {
  return invoke('set_seed_axis', { axis, text });
}

export function getSeed(): Promise<Seed | null> {
  return invoke('get_seed');
}

// --- Exploration commands ---

export function explore(phase: string, gmText: string, modelOverride?: string): Promise<ExploreResponse> {
  return invoke('explore', { phase, gmText, modelOverride: modelOverride ?? null });
}

export function sealWorld(): Promise<Seed> {
  return invoke('seal_world');
}

export function acceptCards(cardIds: string[]): Promise<void> {
  return invoke('accept_cards', { cardIds });
}

export function rejectCards(cardIds: string[]): Promise<void> {
  return invoke('reject_cards', { cardIds });
}

export function listExplorationExchanges(): Promise<ExplorationExchange[]> {
  return invoke('list_exploration_exchanges');
}

// --- Card commands ---

export interface WorldGraph {
  nodes: WorldCard[];
  edges: WorldEdge[];
}

export interface WorldSummary {
  seed_center: string | null;
  axis_above: string | null;
  axis_here: string | null;
  axis_below: string | null;
  card_count: number;
  edge_count: number;
  cards_by_type: Record<string, number>;
  cards_by_layer: Record<string, number>;
  graph_components: number;
  exchange_count: number;
}

export function listWorldCards(): Promise<WorldCard[]> {
  return invoke('list_world_cards');
}

export function getWorldCard(id: string): Promise<WorldCard | null> {
  return invoke('get_world_card', { id });
}

export function createWorldCard(
  cardType: string, title: string, content: string,
  contentKnown: string | null, contentLearned: string | null, contentSecret: string | null,
  axisLayer: string | null,
): Promise<WorldCard> {
  return invoke('create_world_card', { cardType, title, content, contentKnown, contentLearned, contentSecret, axisLayer });
}

export function updateWorldCard(
  id: string, title: string, content: string,
  contentKnown: string | null, contentLearned: string | null, contentSecret: string | null,
  learnedVisible: boolean, cardType: string, axisLayer: string | null,
): Promise<WorldCard> {
  return invoke('update_world_card', { id, title, content, contentKnown, contentLearned, contentSecret, learnedVisible, cardType, axisLayer });
}

export function toggleLearnedVisible(cardId: string, visible: boolean): Promise<void> {
  return invoke('toggle_learned_visible', { cardId, visible });
}

export function setCardAnchor(cardId: string, isAnchor: boolean): Promise<void> {
  return invoke('set_card_anchor', { cardId, isAnchor });
}

export function listAnchorCards(): Promise<WorldCard[]> {
  return invoke('list_anchor_cards');
}

export function setCampaignPlotSeed(campaignId: string, cardId: string, isPlotSeed: boolean): Promise<void> {
  return invoke('set_campaign_plot_seed', { campaignId, cardId, isPlotSeed });
}

export function listCampaignPlotSeedCards(campaignId: string): Promise<WorldCard[]> {
  return invoke('list_campaign_plot_seed_cards', { campaignId });
}

export function getPlayerWorldCards(): Promise<WorldCard[]> {
  return invoke('get_player_world_cards');
}

export function getPlayerWorldCard(id: string): Promise<WorldCard | null> {
  return invoke('get_player_world_card', { id });
}

// --- Per-character Known visibility ---

export function setKnownVisibility(cardId: string, characterIds: string[]): Promise<void> {
  return invoke('set_known_visibility', { cardId, characterIds });
}

export function getKnownVisibility(cardId: string): Promise<string[]> {
  return invoke('get_known_visibility', { cardId });
}

export function getCharacterWorldCards(characterId: string): Promise<WorldCard[]> {
  return invoke('get_character_world_cards', { characterId });
}

export function getCharacterWorldCard(characterId: string, cardId: string): Promise<WorldCard | null> {
  return invoke('get_character_world_card', { characterId, cardId });
}

export function deleteWorldCard(id: string): Promise<void> {
  return invoke('delete_world_card', { id });
}

export function getWorldGraph(): Promise<WorldGraph> {
  return invoke('get_world_graph');
}

// --- Wiki navigation commands ---

export interface BreadcrumbItem {
  id: string;
  title: string;
}

export function resolveEntityLinks(text: string): Promise<EntityMatch[]> {
  return invoke('resolve_entity_links', { text });
}

export function getCardBreadcrumb(cardId: string): Promise<BreadcrumbItem[]> {
  return invoke('get_card_breadcrumb', { cardId });
}

// --- Edge commands ---

export function createEdge(sourceId: string, targetId: string, edgeType: string, label: string | null): Promise<WorldEdge> {
  return invoke('create_edge', { sourceId, targetId, edgeType, label });
}

export function updateEdge(id: string, edgeType: string, label: string | null): Promise<void> {
  return invoke('update_edge', { id, edgeType, label });
}

export function deleteEdge(id: string): Promise<void> {
  return invoke('delete_edge', { id });
}

export function listEdgesForCard(cardId: string): Promise<WorldEdge[]> {
  return invoke('list_edges_for_card', { cardId });
}

// --- Summary ---

export function getWorldSummary(): Promise<WorldSummary> {
  return invoke('get_world_summary');
}

// --- Search types ---

export interface CardSearchResult {
  card: WorldCard;
  relevance: number;
  match_reason: string;
  connected_cards: WorldCard[];
}

export function searchWorld(query: string): Promise<CardSearchResult[]> {
  return invoke('search_world', { query });
}

// --- Session types ---

export interface Session {
  id: string;
  title: string;
  session_number: number;
  status: string; // "active", "reviewing", "closed"
  summary: string | null;
  summary_edited: boolean;
  started_at: string;
  ended_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface SessionEntry {
  id: string;
  session_id: string;
  content: string;
  tag: string;
  custom_tag: string | null;
  sort_order: number;
  created_at: string;
}

export interface SessionFlag {
  id: string;
  session_id: string;
  flag_type: string;
  title: string;
  description: string;
  reference_entry_id: string | null;
  reference_card_id: string | null;
  resolution: string; // "pending", "accepted", "dismissed"
  resolved_card_id: string | null;
  created_at: string;
}

// --- Session commands ---

export function createSession(
  title: string,
  characterId?: string,
  greetingIndex?: number,
): Promise<Session> {
  return invoke('create_session', { title, characterId, greetingIndex });
}

export function listSessions(): Promise<Session[]> {
  return invoke('list_sessions');
}

export function getSession(id: string): Promise<Session | null> {
  return invoke('get_session', { id });
}

export function getActiveSession(): Promise<Session | null> {
  return invoke('get_active_session');
}

export function endSession(id: string): Promise<Session> {
  return invoke('end_session', { id });
}

export function closeSession(id: string): Promise<Session> {
  return invoke('close_session', { id });
}

export function updateSessionSummary(id: string, summary: string): Promise<Session> {
  return invoke('update_session_summary', { id, summary });
}

// --- Session entry commands ---

export function addSessionEntry(sessionId: string, content: string, tag: string, customTag?: string): Promise<SessionEntry> {
  return invoke('add_session_entry', { sessionId, content, tag, customTag: customTag ?? null });
}

// A2 §Design A: the chat reply leg - returns the appended GM entry (CPU owns
// ids/sort_order; the UI never fabricates the reply row).
export function sessionGmReply(sessionId: string, characterId?: string): Promise<SessionEntry> {
  return invoke('session_gm_reply', { sessionId, characterId: characterId ?? null });
}

export function listSessionEntries(sessionId: string): Promise<SessionEntry[]> {
  return invoke('list_session_entries', { sessionId });
}

export function updateSessionEntry(id: string, content: string, tag: string): Promise<SessionEntry> {
  return invoke('update_session_entry', { id, content, tag });
}

export function deleteSessionEntry(id: string): Promise<void> {
  return invoke('delete_session_entry', { id });
}

// --- Review commands ---

export function generateSessionFlags(sessionId: string): Promise<SessionFlag[]> {
  return invoke('generate_session_flags', { sessionId });
}

export function listSessionFlags(sessionId: string): Promise<SessionFlag[]> {
  return invoke('list_session_flags', { sessionId });
}

export interface SurfacedThread {
  title: string;
  description: string;
  thread_type: string;
  related_card_ids: string[];
  weight: number;
}

export function generateSessionSummary(sessionId: string): Promise<string> {
  return invoke('generate_session_summary', { sessionId });
}

export function surfaceThreads(): Promise<SurfacedThread[]> {
  return invoke('surface_threads');
}

// --- Audio / Transcription commands ---

export interface ModelStatus {
  downloaded: boolean;
  size_bytes: number;
  path: string;
}

export function getModelStatus(): Promise<ModelStatus> {
  return invoke('get_model_status');
}

export function downloadModel(): Promise<void> {
  return invoke('download_model');
}

export function isRecording(): Promise<boolean> {
  return invoke('is_recording');
}

export function startRecording(sessionId: string): Promise<void> {
  return invoke('start_recording', { sessionId });
}

export function stopRecording(): Promise<void> {
  return invoke('stop_recording');
}

export function resetSurfacing(): Promise<void> {
  return invoke('reset_surfacing');
}

// --- Live surfacing types ---

export interface SurfacedCard {
  card_id: string;
  title: string;
  card_type: string;
  axis_layer: string | null;
  content_snippet: string;
  score: number;
  hit_count: number;
  brightness: number;
  connected_titles: string[];
}

export interface CardPoolSnapshot {
  cards: SurfacedCard[];
  removed: string[];
}

// --- Character creation types ---

export interface PlayerCharacter {
  id: string;
  card_id: string | null;
  player_name: string;
  concept: string | null;
  status: string; // "draft", "pending_review", "approved", "rejected"
  metadata_json: string | null;
  created_at: string;
  updated_at: string;
}

export interface CharacterExchange {
  id: string;
  character_id: string;
  phase: string;
  turn: number;
  player_text: string;
  llm_response: string;
  model_used: string | null;
  created_at: string;
}

export interface ProposedCharacterEdge {
  target_title: string;
  edge_type: string;
  label: string | null;
}

export interface ProposedCharacter {
  title: string;
  content: string;
  concept: string | null;
  connects_to: ProposedCharacterEdge[];
}

export interface CharacterExploreResponse {
  llm_text: string;
  phase: string;
  exchange_number: number;
  character: PlayerCharacter;
  proposed_character: ProposedCharacter | null;
}

// --- Character commands ---

export function createCharacter(playerName: string): Promise<PlayerCharacter> {
  return invoke('create_character', { playerName });
}

export function listCharacters(): Promise<PlayerCharacter[]> {
  return invoke('list_characters');
}

export function getCharacter(id: string): Promise<PlayerCharacter | null> {
  return invoke('get_character', { id });
}

export function listCharacterExchanges(characterId: string): Promise<CharacterExchange[]> {
  return invoke('list_character_exchanges', { characterId });
}

export function characterExplore(
  characterId: string,
  phase: string,
  playerText: string,
  modelOverride?: string,
): Promise<CharacterExploreResponse> {
  return invoke('character_explore', {
    characterId, phase, playerText,
    modelOverride: modelOverride ?? null,
  });
}

export function submitCharacter(
  id: string,
  title: string,
  content: string,
  concept: string,
): Promise<PlayerCharacter> {
  return invoke('submit_character', { id, title, content, concept });
}

export function approveCharacter(id: string): Promise<PlayerCharacter> {
  return invoke('approve_character', { id });
}

export function rejectCharacter(id: string): Promise<PlayerCharacter> {
  return invoke('reject_character', { id });
}

// --- Seed QA (character creation Phase 5) ---

export interface Primitive {
  id: string;
  name: string;
  category: string;
  description: string;
}

export interface BehavioralRecord {
  affinities: Record<string, number>;
  answered_count: number;
}

export interface CreationScenario {
  id: string;
  character_id: string;
  plot_seed_card_id: string | null;
  turn: number;
  prompt: string;
  options_json: string;
  model_used: string | null;
  created_at: string;
}

export interface ScenarioOption {
  text: string;
  weights: Record<string, number>;
}

export interface ScenarioWithOptions {
  scenario: CreationScenario;
  options: ScenarioOption[];
  plot_seed_title: string | null;
}

export interface CreationAnswer {
  id: string;
  character_id: string;
  scenario_id: string;
  choice_index: number | null;
  free_text: string | null;
  resolved_deltas_json: string;
  created_at: string;
}

export interface SkeletonReveal {
  dominant: Primitive[];
  narrative: string;
  answered_count: number;
}

export function generateNextScenario(characterId: string, modelOverride?: string): Promise<ScenarioWithOptions> {
  return invoke('generate_next_scenario', {
    characterId,
    modelOverride: modelOverride ?? null,
  });
}

export function submitScenarioAnswer(
  scenarioId: string,
  input: { choice_index: number | null; free_text: string | null },
): Promise<BehavioralRecord> {
  return invoke('submit_scenario_answer', { scenarioId, input });
}

export function getBehavioralRecord(characterId: string): Promise<BehavioralRecord> {
  return invoke('get_behavioral_record', { characterId });
}

export function listCreationScenarios(characterId: string): Promise<CreationScenario[]> {
  return invoke('list_creation_scenarios', { characterId });
}

export function listCreationAnswers(characterId: string): Promise<CreationAnswer[]> {
  return invoke('list_creation_answers', { characterId });
}

export function revealSkeleton(characterId: string): Promise<SkeletonReveal> {
  return invoke('reveal_skeleton', { characterId });
}

export function completeSeedQa(characterId: string): Promise<PlayerCharacter> {
  return invoke('complete_seed_qa', { characterId });
}

export function synthesizeBackstory(
  characterId: string,
  title: string,
  modelOverride?: string,
): Promise<string> {
  return invoke('synthesize_backstory', {
    characterId,
    title,
    modelOverride: modelOverride ?? null,
  });
}

export interface GmNote {
  kind: string; // "player_wish" | "world_contribution" | "open_question" | "hook"
  note: string;
}

export function synthesizeGmNotes(characterId: string, modelOverride?: string): Promise<GmNote[]> {
  return invoke('synthesize_gm_notes', {
    characterId,
    modelOverride: modelOverride ?? null,
  });
}

export function getGmNotes(characterId: string): Promise<GmNote[]> {
  return invoke('get_gm_notes', { characterId });
}

export function setConversationShared(characterId: string, shared: boolean): Promise<PlayerCharacter> {
  return invoke('set_conversation_shared', { characterId, shared });
}

export function getConversationShared(characterId: string): Promise<boolean> {
  return invoke('get_conversation_shared', { characterId });
}

// --- Coherence Propagation ---

export type CardMutability = 'Untouched' | 'SurfaceFrozen' | 'LearnedFrozen';

export interface EdgeHop {
  edge_id: string;
  edge_type: string;
  from_card_id: string;
  from_title: string;
  to_card_id: string;
  to_title: string;
}

export interface AffectedCard {
  card: WorldCard;
  mutability: CardMutability;
  mutable_fields: string[];
  edge_path: EdgeHop[];
  graph_distance: number;
}

export interface PropagationPlan {
  propagation_id: string;
  trigger_card_id: string;
  trigger_card_title: string;
  trigger_field: string;
  old_value: string | null;
  new_value: string | null;
  affected_cards: AffectedCard[];
}

export interface PropagationUpdate {
  card_id: string;
  card_title: string;
  updates: Record<string, string>;
  reasoning: string;
}

export interface PropagationDraft {
  plan: PropagationPlan;
  llm_text: string;
  proposed_updates: PropagationUpdate[];
}

export function propagationPlan(
  cardId: string,
  fieldChanged: string,
  oldValue: string | null,
  newValue: string | null,
  maxDepth?: number,
): Promise<PropagationPlan> {
  return invoke('propagation_plan', {
    cardId, fieldChanged,
    oldValue: oldValue ?? null,
    newValue: newValue ?? null,
    maxDepth: maxDepth ?? null,
  });
}

export function propagationDraft(plan: PropagationPlan): Promise<PropagationDraft> {
  return invoke('propagation_draft', { plan });
}

export function propagationApply(
  propagationId: string,
  acceptedUpdates: PropagationUpdate[],
): Promise<string[]> {
  return invoke('propagation_apply', { propagationId, acceptedUpdates });
}

export function propagationUndo(propagationId: string): Promise<string[]> {
  return invoke('propagation_undo', { propagationId });
}

// --- Digestion commands ---

export interface NarrativeNutrients {
  narrative_momentum: number;
  emotional_weight: number;
  relational_entanglement: number;
  tension_profile: number;
  capability_signature: string[];
}

export interface DigestedCard {
  card_id: string;
  card_type: string;
  title: string;
  nutrients: NarrativeNutrients;
  source_system: string;
}

export interface DigestedCampaign {
  cards: DigestedCard[];
  campaign_nutrients: NarrativeNutrients;
}

export function digestCard(cardId: string): Promise<DigestedCard> {
  return invoke('digest_card', { cardId });
}

export function digestWorld(): Promise<DigestedCampaign> {
  return invoke('digest_world_cmd');
}

export function digestPreview(): Promise<string> {
  return invoke('digest_preview');
}

// --- Game System commands ---

export interface OracleRollResult {
  table_id: string;
  table_name: string;
  result: string;
}

export interface OracleTableSummary {
  id: string;
  name: string;
  category: string;
  row_count: number;
}

export interface AssetSummary {
  id: string;
  name: string;
  category: string;
  requirement: string | null;
  ability_count: number;
}

export interface MoveSummary {
  id: string;
  name: string;
  category: string;
  trigger_text: string;
}

export function rollOracle(tableId: string): Promise<OracleRollResult> {
  return invoke('roll_oracle', { tableId });
}

export function listOracleTables(): Promise<OracleTableSummary[]> {
  return invoke('list_oracle_tables');
}

export function listAssets(): Promise<AssetSummary[]> {
  return invoke('list_assets');
}

export function listMoves(): Promise<MoveSummary[]> {
  return invoke('list_moves');
}

export function updateCardMetadata(cardId: string, metadataJson: string | null): Promise<void> {
  return invoke('update_card_metadata', { cardId, metadataJson });
}

export function markVowProgress(cardId: string): Promise<string> {
  return invoke('mark_vow_progress', { cardId });
}

// --- WWN game system commands ---

export interface WwnClassSummary {
  id: string;
  name: string;
  class_type: string;
  hit_die: string;
  has_arts: boolean;
  art_count: number;
}

export interface WwnFocusSummary {
  id: string;
  name: string;
  description: string;
  has_level_2: boolean;
}

export interface WwnFactionAssetSummary {
  id: string;
  name: string;
  asset_type: string;
  min_rating: number;
  cost: number;
  hp: number;
  magic_requirement: string;
}

export interface SuggestedFactionAction {
  action_id: string;
  action_name: string;
  reasoning: string;
  priority: number;
}

export interface FactionIncomeResult {
  base_income: number;
  upkeep: number;
  net_income: number;
}

export function listWwnClasses(): Promise<WwnClassSummary[]> {
  return invoke('list_wwn_classes');
}

export function listWwnFoci(): Promise<WwnFocusSummary[]> {
  return invoke('list_wwn_foci');
}

export function listWwnFactionAssets(): Promise<WwnFactionAssetSummary[]> {
  return invoke('list_wwn_faction_assets');
}

export function suggestFactionActions(cardId: string): Promise<SuggestedFactionAction[]> {
  return invoke('suggest_faction_actions', { cardId });
}

export function computeFactionIncome(cardId: string): Promise<FactionIncomeResult> {
  return invoke('compute_faction_income', { cardId });
}

export function resolveFlag(
  flagId: string,
  resolution: string,
  cardType?: string,
  cardTitle?: string,
  cardContent?: string,
  axisLayer?: string,
): Promise<SessionFlag> {
  return invoke('resolve_flag', {
    flagId, resolution,
    cardType: cardType ?? null,
    cardTitle: cardTitle ?? null,
    cardContent: cardContent ?? null,
    axisLayer: axisLayer ?? null,
  });
}

// --- Enrichment commands ---

export interface EnrichmentCandidate {
  card: WorldCard;
  mutability: CardMutability;
  mutable_fields: string[];
  enrichment_priority: number;
  priority_reasons: string[];
  nutrients: NarrativeNutrients;
  edge_count: number;
}

export interface EnrichmentPlan {
  enrichment_id: string;
  candidates: EnrichmentCandidate[];
  total_cards: number;
  cards_needing_triage: number;
  cards_needing_deepening: number;
}

export interface EnrichmentUpdate {
  card_id: string;
  card_title: string;
  updates: Record<string, string>;
  reasoning: string;
  change_type: 'triage' | 'deepen' | 'both';
}

export interface EnrichmentChunkResult {
  llm_text: string;
  updates: EnrichmentUpdate[];
  primitive_decomposition: PrimitiveDecompositionEntry[];
}

export function enrichmentPlan(): Promise<EnrichmentPlan> {
  return invoke('enrichment_plan');
}

export function enrichmentDraftChunk(
  enrichmentId: string, chunkCardIds: string[],
): Promise<EnrichmentChunkResult> {
  return invoke('enrichment_draft_chunk', { enrichmentId, chunkCardIds });
}

export function enrichmentApply(
  enrichmentId: string,
  acceptedUpdates: EnrichmentUpdate[],
  primitiveDecomposition?: PrimitiveDecompositionEntry[],
): Promise<string[]> {
  return invoke('enrichment_apply', {
    enrichmentId,
    acceptedUpdates,
    primitiveDecomposition: primitiveDecomposition ?? null,
  });
}

export function enrichmentUndo(enrichmentId: string): Promise<string[]> {
  return invoke('enrichment_undo', { enrichmentId });
}

// --- World primitives (Distributed Grounding) ---

export type PrimitiveLayer = 'tonal' | 'axis' | 'wheel';
export type PrimitiveStatus = 'proposed' | 'accepted' | 'rejected';

export interface WorldPrimitive {
  id: string;
  name: string;
  body: string;
  layer: PrimitiveLayer;
  source: string;
  source_seed_hash: string | null;
  status: PrimitiveStatus;
  embedding: number[] | null;
  created_at: string;
  updated_at: string;
}

export interface PrimitiveDecompositionEntry {
  primitive_id: string;
  weight: number;
}

export interface PrimitiveSummary {
  total: number;
  by_status: Record<string, number>;
  by_layer: Record<string, number>;
}

export function deriveWorldPrimitives(): Promise<WorldPrimitive[]> {
  return invoke('derive_world_primitives');
}

export function listWorldPrimitives(status?: PrimitiveStatus): Promise<WorldPrimitive[]> {
  return invoke('list_world_primitives', { status: status ?? null });
}

export function acceptWorldPrimitive(id: string, editedBody?: string): Promise<WorldPrimitive> {
  return invoke('accept_world_primitive', { id, editedBody: editedBody ?? null });
}

export function rejectWorldPrimitive(id: string): Promise<void> {
  return invoke('reject_world_primitive', { id });
}

export function editAcceptedWorldPrimitive(
  id: string,
  name: string,
  body: string,
  layer: PrimitiveLayer,
): Promise<WorldPrimitive> {
  return invoke('edit_accepted_world_primitive', { id, name, body, layer });
}

export function deleteWorldPrimitive(id: string): Promise<void> {
  return invoke('delete_world_primitive', { id });
}

export function createManualPrimitive(
  layer: PrimitiveLayer,
  name: string,
  body: string,
): Promise<WorldPrimitive> {
  return invoke('create_manual_primitive', { layer, name, body });
}

export function getCardPrimitiveDecomposition(cardId: string): Promise<PrimitiveDecompositionEntry[]> {
  return invoke('get_card_primitive_decomposition', { cardId });
}

export function primitiveSummary(): Promise<PrimitiveSummary> {
  return invoke('primitive_summary');
}

// --- Intent 2: model chooser (ST-style, GW seat registry bound, §2.5) ---

export interface ModelSeat {
  port: number;
  label: string;
  state: string;
  model_root: string | null;
  engine: string | null;
  greyed: boolean;
  selected: boolean;
}

export interface SeatListing {
  registry_reachable: boolean;
  status: string;
  reality: string | null;
  detail: string | null;
  selected_port: number | null;
  registry_url: string;
  seats: ModelSeat[];
}

export function getModelSeats(): Promise<SeatListing> {
  return invoke('model_seats');
}

export function setModelSeat(port: number | null): Promise<SeatListing> {
  return invoke('set_model_seat', { port });
}

// --- Intent 3: SillyTavern character-card import (design §1.3) ---

export interface StImportOutcome {
  outcome: string; // 'created' | 'updated' | 'skipped-unchanged' | 'skipped-protected'
  card_id: string;
  character_id: string | null;
  name: string;
  character_version: string;
  source_sha256: string;
  detail: string | null; // honest triage note (e.g. missing wrapper row)
}

export function importStCard(path: string): Promise<StImportOutcome> {
  return invoke('import_st_card', { path });
}

// --- Playground (direct-to-chat) ---

export interface PlaygroundRosterEntry {
  world_id: string;
  world_name: string;
  character_id: string;
  card_id: string;
  title: string;
}

export interface PlaygroundEntry {
  world_id: string;
  campaign_id: string;
  session_id: string;
}

export function playgroundRoster(): Promise<PlaygroundRosterEntry[]> {
  return invoke('playground_roster');
}

export function playgroundEnter(
  worldId: string,
  characterId: string,
  greetingIndex?: number,
): Promise<PlaygroundEntry> {
  return invoke('playground_enter', { worldId, characterId, greetingIndex });
}

// --- r7 SS1: greeting picker (options carry the same pick-index the
// backend ladder reproduces; UI never fabricates an opener) ---
export interface GreetingOption {
  greeting_index: number;
  content: string;
}

export function playgroundGreetings(worldId: string, characterId: string): Promise<GreetingOption[]> {
  return invoke('playground_greetings', { worldId, characterId });
}

// --- r7 SS2/SS3: world-info / lorebook (AI-free preview -> confirm) ---
export interface LorePreviewRow {
  entry_key: string;
  content: string;
  position: string;
  insertion_order: number;
  enabled: boolean;
  group: string;
}

export interface WorldbookPreview {
  path: string;
  source_kind: string;
  source_format: string | null;
  source_sha256: string | null;
  persona_instructions: string | null;
  greeting_options: number;
  entries: LorePreviewRow[];
  error: string | null;
}

export function worldbookPreview(path: string): Promise<WorldbookPreview> {
  return invoke('worldbook_preview', { path });
}

export function worldbookImportConfirm(path: string, cardId: string): Promise<number> {
  return invoke('worldbook_import_confirm', { path, cardId });
}

export function listCardLoreEntries(cardId: string): Promise<LorePreviewRow[]> {
  return invoke('list_card_lore_entries', { cardId });
}

export function getCardPersonaInstructions(cardId: string): Promise<string | null> {
  return invoke('get_card_persona_instructions', { cardId });
}

export function setCardPersonaInstructions(cardId: string, instructions: string | null): Promise<void> {
  return invoke('set_card_persona_instructions', { cardId, instructions });
}

// --- r7 SS3: bulk card import (preview -> confirm, same pipeline) ---
export interface StCardPreview {
  path: string;
  name: string | null;
  character_version: string | null;
  source_sha256: string | null;
  error: string | null;
}

export function importStCardsPreview(paths: string[]): Promise<StCardPreview[]> {
  return invoke('import_st_cards_preview', { paths });
}

export function importStCardsConfirm(paths: string[]): Promise<StImportOutcome[]> {
  return invoke('import_st_cards_confirm', { paths });
}
