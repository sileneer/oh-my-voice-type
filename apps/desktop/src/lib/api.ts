import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Mode = "dictate" | "translate" | "edit_selection" | "ask" | "notes";
export type SessionState = "idle" | "starting" | "recording" | "processing" | "cancelling" | "error";

export interface AppTone {
  app: string;
  style: string;
  /** Insert the raw transcript for this app instead of running AI cleanup. */
  skip_cleanup?: boolean | null;
  /** Put the result on the clipboard for this app instead of typing it; null follows the global setting. */
  copy_only?: boolean | null;
  /** Output formatting for this app; null or missing follows the global setting. */
  cjk_spacing?: boolean | null;
  drop_trailing_period?: boolean | null;
  /** Recognition language: null follows the global picker, "auto" detects. */
  language?: string | null;
  /** Punctuation width for this app; null follows the global setting. */
  punctuation_style?: PunctuationStyle | null;
  /** Translate-mode target for this app; null follows the global target. */
  translate_target?: string | null;
  /** Mode the primary Dictate action starts in for this app; null follows Home. */
  mode?: Mode | null;
  /** Refuse to start dictation while this app is in front (password managers, games). */
  disabled?: boolean | null;
  /** Insert here but never store the take in local history. */
  skip_history?: boolean | null;
  /** Press Enter after inserting here, sending a chat message right away. */
  press_enter?: boolean | null;
}

/** Voice snippet: saying the cue inserts the saved text. */
export type PunctuationStyle = "keep" | "cjk_full_width" | "half_width";

export interface Snippet {
  trigger: string;
  text: string;
}

/** Deterministic find-and-replace rule applied to dictations. */
export interface Replacement {
  from: string;
  /** Empty removes the matched phrase. */
  to: string;
}

/** Result of restoring a JSON history backup. */
export interface HistoryImportSummary {
  imported: number;
  skipped: number;
  /** Personal-dictionary terms added by the restore. */
  terms: number;
  /** Voice snippets and replacement rules merged by the restore. */
  snippets: number;
  replacements: number;
}

/** Local automatic backups, shown next to the schedule in Settings. */
export interface BackupStatus {
  /** When the newest backup was written, or null for none yet. */
  last_ms: number | null;
  count: number;
}

/** Disk used by the app's local data, shown in Settings → Privacy. */
export interface StorageStatus {
  history_bytes: number;
  audio_bytes: number;
  audio_files: number;
  pending_bytes: number;
  pending_files: number;
  backup_bytes: number;
  backup_files: number;
}

export interface HistoryStats {
  sessions: number;
  words: number;
  sessions_since: number;
  words_since: number;
  first_at_ms: number | null;
}

/** One local day of activity for the Home chart. */
export interface DailyUsage {
  day: string;
  sessions: number;
  words: number;
}

/** One app or mode in the usage breakdown. */
export interface UsageBucket {
  name: string;
  sessions: number;
  words: number;
}

export interface UsageBreakdown {
  apps: UsageBucket[];
  modes: UsageBucket[];
}

export type ProfileRole = "asr" | "llm";
export type ReadinessState =
  | "ready"
  | "missing_profile"
  | "missing_key"
  | "vault_error"
  | "invalid_config";

export interface AsrProfile {
  id: string;
  label: string;
  engine: "unisound_u2" | "openai_compatible";
  base_url: string | null;
  model: string | null;
  extra_options: [string, string][];
  preset: string | null;
  credential_id: string | null;
  credential_hint: string | null;
  allow_insecure_http: boolean;
}

export interface LlmProfile {
  id: string;
  label: string;
  engine: "unisound" | "custom";
  format: "open_ai_chat" | "open_ai_responses" | "anthropic_messages";
  base_url: string | null;
  model: string | null;
  preset: string | null;
  credential_id: string | null;
  credential_hint: string | null;
  allow_insecure_http: boolean;
}

export interface Readiness {
  state: ReadinessState;
  profile_id: string | null;
  credential_id: string | null;
  message: string | null;
}

export interface ApiStatus {
  asr: Readiness;
  llm: Readiness;
}

export interface ProfileTestResult {
  ok: boolean;
  verified: boolean;
  message: string;
  elapsed_ms: number;
}

export interface ProviderModel {
  id: string;
  label?: string;
}

export type ModelListOutcome = "ok" | "unsupported" | "no_matching_models";

export interface ModelListResponse {
  outcome: ModelListOutcome;
  models: ProviderModel[];
}

export interface ListModelsRequest {
  role: ProfileRole;
  protocol: "open_ai" | "anthropic";
  base_url: string | null;
  allow_insecure_http: boolean;
  allow_unfiltered_fallback?: boolean;
  api_key: string | null;
  profile_id: string | null;
}

export interface Settings {
  schema_version: 3;
  asr_profiles: AsrProfile[];
  llm_profiles: LlmProfile[];
  active_asr_profile_id: string | null;
  active_llm_profile_id: string | null;
  cleanup: { max_tokens: number; temperature: number };
  hotkey: {
    dictate: string;
    smart_gestures: boolean;
    dictate_alt: string | null;
    translate?: string | null;
    edit_selection?: string | null;
    ask?: string | null;
    translate_selection?: string | null;
    notes?: string | null;
    undo?: string | null;
    insert_last?: string | null;
    learn_selection?: string | null;
    /** Open the recent-results palette; empty means unbound. */
    recents?: string | null;
    /** Pause or resume voice input; empty means unbound. */
    pause?: string | null;
  };
  dictation: {
    language: string | null;
    cleanup_enabled: boolean;
    preserve_wording: boolean;
    no_list_formatting: boolean;
    app_tones: AppTone[];
    translate_target: string;
    default_mode?: Mode;
    default_tone?: string | null;
    custom_instruction?: string;
    notes_template?: string;
    snippets?: Snippet[];
    replacements?: Replacement[];
    cjk_spacing?: boolean;
    drop_trailing_period?: boolean;
    voice_commands?: boolean;
    spoken_punctuation?: boolean;
    clipboard_context?: boolean;
    copy_only?: boolean;
    auto_learn_terms?: boolean;
    punctuation_style?: PunctuationStyle;
  };
  context: {
    include_app_context: boolean;
    include_caret_context: boolean;
    max_caret_chars: number;
  };
  history: { retention_days: number | null; keep_audio: boolean; audio_budget_mb?: number | null; pending_retention_days?: number; auto_recover_pending?: boolean; auto_backup_days?: number | null };
  audio: {
    mic_device: string | null;
    mute_output_while_dictating: boolean;
    prewarm?: boolean;
    max_recording_seconds?: number;
    auto_stop_silence_seconds?: number | null;
    feedback_sounds?: boolean;
    input_gain_db?: number;
  };
  ui: { locale: string; theme: string; onboarding_completed?: boolean | null; close_to_tray?: boolean; check_for_updates?: boolean; launch_at_login?: boolean; skipped_version?: string | null };
}

export interface HistoryEntry {
  id: string;
  created_at_ms: number;
  mode: string;
  app_name: string | null;
  raw_text: string;
  final_text: string;
  asr_ms: number | null;
  cleanup_ms: number | null;
  insert_ok: boolean;
  pinned: boolean;
  target_language?: string | null;
  audio_path?: string | null;
  delivery_status?: "inserted" | "copied" | "needs_review" | "failed";
  warnings?: string[];
  source_pending_id?: string | null;
}

export interface HistoryQuery {
  limit: number;
  offset: number;
  query?: string;
  mode?: Mode | null;
  delivery?: "inserted" | "copied" | "needs_review" | "failed" | null;
  app_name?: string | null;
  pinned?: boolean | null;
  from_ms?: number | null;
  to_ms?: number | null;
  /** Strict newest-first order instead of pinned entries first. */
  newest_first?: boolean;
}

export interface SessionRequest {
  mode: Mode;
  target_language?: string | null;
  source: "hotkey" | "ui" | "tray";
}

export interface SessionStateEvent {
  state: string;
  message?: string;
  session_id?: string;
  mode?: Mode;
  elapsed_ms?: number;
  pending_id?: string | null;
  /** Long takes are transcribed in parts; 1-based part number. */
  part?: number;
  parts?: number;
}

export interface PendingRecord {
  id: string;
  created_at_ms: number;
  mode: Mode;
  target_language: string | null;
  stage: string;
  attempts: number;
  raw_text: string;
  final_text: string;
  error: string | null;
  has_audio: boolean;
  delivery_uncertain: boolean;
}

export interface DictionaryEntry {
  term: string;
  /** How often the term was used; higher ranks first in the saved order. */
  hits?: number;
}

export type UpdaterStatus =
  | "idle"
  | "checking"
  | "available"
  | "downloading"
  | "installing"
  | "ready"
  | "error"
  | "up-to-date";

export interface UpdateInfo {
  version: string;
  notes: string;
  pub_date: string | null;
}

export interface UpdaterSnapshot {
  status: UpdaterStatus;
  current_version: string;
  update: UpdateInfo | null;
  progress: number | null;
  message: string | null;
  checked_at_ms: number | null;
}

export interface HistoryPage {
  entries: HistoryEntry[];
  total: number;
}

export interface SessionOutcome {
  id: string;
  raw_text: string;
  final_text: string;
  mode: string;
  timings: { asr_ms: number | null; cleanup_ms: number | null; total_ms: number };
  inserted: boolean;
  warnings: string[];
}

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  defaultHotkeys: () => invoke<Settings["hotkey"]>("default_hotkeys"),
  setSettings: (settings: Settings) => invoke<Settings>("set_settings", { settings }),
  listMics: () => invoke<string[]>("list_mics"),
  micTest: (device: string | null) => invoke<{ peak: number; seconds: number; used_device?: string | null; fell_back?: boolean }>("mic_test", { device }),
  permissionStatus: () => invoke<Record<string, string>>("permission_status"),
  toggle: () => invoke<void>("dictation_toggle"),
  dictationPaused: () => invoke<boolean>("dictation_paused"),
  dictationPauseUntil: () => invoke<number | null>("dictation_pause_until"),
  dictationPauseFor: (minutes: number) => invoke<boolean>("dictation_pause_for", { minutes }),
  setDictationPaused: (paused: boolean) => invoke<boolean>("set_dictation_paused", { paused }),
  cancel: () => invoke<void>("dictation_cancel"),
  /** Finish the take and send it for transcription (the pill's primary button). */
  stop: () => invoke<void>("dictation_stop"),
  translateSelection: () => invoke<void>("translate_selection"),
  pillHide: () => invoke<void>("pill_hide"),
  recentsHide: () => invoke<void>("recents_hide"),
  recentsInsert: (id: string) => invoke<void>("recents_insert", { id }),
  sessionStart: (request: SessionRequest) => invoke<{ session_id: string }>("session_start", { request }),
  // Tauri 2 maps every Rust command parameter to a camelCase key; snake_case
  // keys are silently ignored (optional) or rejected (required). Struct-typed
  // parameters (`settings`, `request`, `args`) keep their serde field names.
  historyList: (query: HistoryQuery) =>
    invoke<HistoryPage>("history_list", {
      limit: query.limit,
      offset: query.offset,
      query: query.query,
      mode: query.mode,
      delivery: query.delivery,
      appName: query.app_name,
      pinned: query.pinned,
      fromMs: query.from_ms,
      toMs: query.to_ms,
      newestFirst: query.newest_first,
    }),
  historyStats: (sinceMs: number) => invoke<HistoryStats>("history_stats", { sinceMs }),
  historyDaily: (days: number) => invoke<DailyUsage[]>("history_daily", { days }),
  historyBreakdown: (days: number) => invoke<UsageBreakdown>("history_breakdown", { days }),
  historyApps: () => invoke<string[]>("history_apps"),
  historyDelete: (id: string) => invoke<void>("history_delete", { id }),
  historyDeleteAll: () => invoke<void>("history_delete_all"),
  historyDeleteFiltered: (filter: HistoryQuery) => invoke<number>("history_delete_filtered", { filter }),
  historyPin: (id: string, pinned: boolean) =>
    invoke<void>("history_set_pinned", { id, pinned }),
  historyPinFiltered: (filter: HistoryQuery, pinned: boolean) =>
    invoke<number>("history_pin_filtered", { filter, pinned }),
  historyUpdateText: (id: string, text: string) =>
    invoke<{ entry: HistoryEntry; learned: string[] }>("history_update_text", { id, text }),
  historyReprocess: (id: string, mode: Mode, targetLanguage?: string | null, tone?: string | null) =>
    invoke<HistoryEntry>("history_reprocess", { id, mode, targetLanguage: targetLanguage ?? null, tone: tone ?? null }),
  historySummarize: (filter: HistoryQuery) =>
    invoke<{ text: string; entries: number }>("history_summarize", { filter }),
  insertGeneratedText: (text: string) => invoke<void>("insert_generated_text", { text }),
  historyReinsert: (id: string) => invoke<void>("history_reinsert", { id }),
  transcribeAudioFile: () => invoke<HistoryEntry | null>("transcribe_audio_file"),
  historyRetranscribe: (id: string) => invoke<HistoryEntry | null>("history_retranscribe", { id }),
  previewCleanup: (text: string) => invoke<string>("preview_cleanup", { text }),
  historyExportAudio: (id: string) => invoke<boolean>("history_export_audio", { id }),
  historyAudioPlayback: (id: string) => invoke<string | null>("history_audio_playback", { id }),
  historyDeleteAudio: (id: string) => invoke<boolean>("history_delete_audio", { id }),
  historyDeleteAllAudio: () => invoke<number>("history_delete_all_audio"),
  historyUndoDelete: () => invoke<number>("history_undo_delete"),
  historySuggestTerms: (id: string) => invoke<string[]>("history_suggest_terms", { id }),
  historySuggestReplacement: (id: string) =>
    invoke<Replacement | null>("history_suggest_replacement", { id }),
  historyAddToDictionary: (id: string, term: string) =>
    invoke<DictionaryEntry[]>("history_add_to_dictionary", { id, term }),
  historyAddSnippet: (id: string, trigger: string) =>
    invoke<Snippet[]>("history_add_snippet", { id, trigger }),
  exportHistory: (markdown: string) => invoke<boolean>("export_history", { markdown }),
  exportHistoryCsv: (csv: string) => invoke<boolean>("export_history_csv", { csv }),
  exportHistoryBackup: () => invoke<boolean>("export_history_backup"),
  importHistoryBackup: () => invoke<HistoryImportSummary | null>("import_history_backup"),
  backupStatus: () => invoke<BackupStatus>("backup_status"),
  backupNow: () => invoke<string | null>("backup_now"),
  restoreLatestBackup: () => invoke<HistoryImportSummary | null>("restore_latest_backup"),
  backupDeleteAll: () => invoke<number>("backup_delete_all"),
  storageStatus: () => invoke<StorageStatus>("storage_status"),
  pendingList: () => invoke<PendingRecord[]>("pending_list"),
  pendingRetry: (id: string) => invoke<PendingRecord>("pending_retry", { id }),
  pendingCopy: (id: string) => invoke<void>("pending_copy", { id }),
  pendingInsert: (id: string) => invoke<void>("pending_insert", { id }),
  pendingDiscard: (id: string) => invoke<void>("pending_discard", { id }),
  pendingCleanup: () => invoke<{ deleted_count: number; freed_bytes: number }>("pending_cleanup"),
  dictionaryList: () => invoke<DictionaryEntry[]>("dictionary_list"),
  dictionaryAdd: (term: string) => invoke<DictionaryEntry[]>("dictionary_add", { term }),
  dictionaryRename: (oldTerm: string, newTerm: string) =>
    invoke<DictionaryEntry[]>("dictionary_rename", { oldTerm, newTerm }),
  dictionaryRemove: (term: string) => invoke<DictionaryEntry[]>("dictionary_remove", { term }),
  dictionaryImport: () => invoke<{ entries: DictionaryEntry[]; added: number }>("dictionary_import"),
  dictionaryExport: () => invoke<boolean>("dictionary_export"),
  updaterStatus: () => invoke<UpdaterSnapshot>("updater_status"),
  updaterCheck: () => invoke<UpdaterSnapshot>("updater_check"),
  updaterSkip: () => invoke<UpdaterSnapshot>("updater_skip"),
  updaterInstall: () => invoke<void>("updater_install"),
  updaterRestart: () => invoke<void>("updater_restart"),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  apiStatus: () => invoke<ApiStatus>("api_status"),
  diagnostics: () => invoke<string>("diagnostics"),
  saveAsrProfile: (profile: AsrProfile, apiKey: string | null, confirmHostChange: boolean) =>
    invoke<Settings>("save_asr_profile", { profile, apiKey, confirmHostChange }),
  saveLlmProfile: (profile: LlmProfile, apiKey: string | null, confirmHostChange: boolean) =>
    invoke<Settings>("save_llm_profile", { profile, apiKey, confirmHostChange }),
  deleteProfile: (role: ProfileRole, id: string) =>
    invoke<Settings>("delete_profile", { role, id }),
  setActiveProfile: (role: ProfileRole, id: string) =>
    invoke<Settings>("set_active_profile", { role, id }),
  exportConfig: () => invoke<boolean>("export_config"),
  importConfig: () => invoke<Settings | null>("import_config"),
  exportPersonalization: () => invoke<boolean>("export_personalization"),
  importPersonalization: () =>
    invoke<{ snippets: number; replacements: number; app_rules: number } | null>("import_personalization"),
  testProfile: (role: ProfileRole, id: string, mode: "check" | "request") =>
    invoke<ProfileTestResult>("test_profile", { role, id, mode }),
  listModels: (args: ListModelsRequest) =>
    invoke<ModelListResponse>("list_models", { args }),
  openSettingsFolder: () => invoke<void>("open_settings_folder"),
  openLogsFolder: () => invoke<void>("open_logs_folder"),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
};

/** Safe status used before the first IPC response or when status loading fails. */
export function missingProfileStatus(): ApiStatus {
  const readiness = (): Readiness => ({
    state: "missing_profile",
    profile_id: null,
    credential_id: null,
    message: null,
  });
  return { asr: readiness(), llm: readiness() };
}

// -- Event payload decoding ---------------------------------------------------
// IPC payloads are untrusted at the boundary: check each consumed field with
// typeof/Array.isArray before reading it.

/** Every mode the backend can report; keep in sync with `SessionMode`. */
export function isMode(value: unknown): value is Mode {
  return value === "dictate" || value === "translate" || value === "edit_selection" || value === "ask" || value === "notes";
}

export function decodeSessionState(payload: unknown): SessionStateEvent {
  if (typeof payload !== "object" || payload === null) {
    return { state: "error" };
  }
  const state =
    "state" in payload && typeof payload.state === "string"
      ? payload.state
      : "error";
  const message =
    "message" in payload && typeof payload.message === "string"
      ? payload.message
      : undefined;
  const sessionId =
    "session_id" in payload && typeof payload.session_id === "string"
      ? payload.session_id
      : undefined;
  const mode = "mode" in payload && isMode(payload.mode) ? payload.mode : undefined;
  const elapsed =
    "elapsed_ms" in payload && typeof payload.elapsed_ms === "number"
      ? payload.elapsed_ms
      : undefined;
  const pendingId =
    "pending_id" in payload && typeof payload.pending_id === "string"
      ? payload.pending_id
      : null;
  const part =
    "part" in payload && typeof payload.part === "number" ? payload.part : undefined;
  const parts =
    "parts" in payload && typeof payload.parts === "number" ? payload.parts : undefined;
  return { state, message, session_id: sessionId, mode, elapsed_ms: elapsed, pending_id: pendingId, part, parts };
}

export function decodeLevel(payload: unknown): number {
  if (
    typeof payload === "object" &&
    payload !== null &&
    "level" in payload &&
    typeof payload.level === "number" &&
    Number.isFinite(payload.level)
  ) {
    return Math.min(1, Math.max(0, payload.level));
  }
  return 0;
}

export function decodeOutcome(payload: unknown): SessionOutcome | null {
  if (typeof payload !== "object" || payload === null) {
    return null;
  }
  const p: object = payload;
  if (!("final_text" in p) || typeof p.final_text !== "string") {
    return null;
  }
  const finalText: string = p.final_text;
  const timings =
    "timings" in p && typeof p.timings === "object" && p.timings !== null
      ? p.timings
      : null;
  const num = (holder: object | null, key: string): number | null => {
    if (!holder || !(key in holder)) return null;
    const v: unknown = (holder as Record<string, unknown>)[key];
    return typeof v === "number" ? v : null;
  };
  return {
    id: "id" in p && typeof p.id === "string" ? p.id : "",
    raw_text: "raw_text" in p && typeof p.raw_text === "string" ? p.raw_text : "",
    final_text: finalText,
    mode: "mode" in p && typeof p.mode === "string" ? p.mode : "dictate",
    timings: {
      asr_ms: num(timings, "asr_ms"),
      cleanup_ms: num(timings, "cleanup_ms"),
      total_ms: num(timings, "total_ms") ?? 0,
    },
    inserted: "inserted" in p && p.inserted === true,
    warnings:
      "warnings" in p && Array.isArray(p.warnings)
        ? p.warnings.filter((w): w is string => typeof w === "string")
        : [],
  };
}

export function decodeMessage(payload: unknown): string {
  if (
    typeof payload === "object" &&
    payload !== null &&
    "message" in payload &&
    typeof payload.message === "string"
  ) {
    return payload.message;
  }
  return typeof payload === "string" ? payload : "Unknown error";
}

export const events = {
  onSessionState: (cb: (s: SessionStateEvent) => void) =>
    listen("session:state", (e) => cb(decodeSessionState(e.payload))),
  onSessionLevel: (cb: (level: number) => void) =>
    listen("session:level", (e) => cb(decodeLevel(e.payload))),
  onSessionOutcome: (cb: (o: SessionOutcome) => void) =>
    listen("session:outcome", (e) => {
      const o = decodeOutcome(e.payload);
      if (o) cb(o);
    }),
  onSessionWarning: (cb: (message: string) => void) =>
    listen("session:warning", (e) => cb(decodeMessage(e.payload))),
  onSessionError: (cb: (message: string) => void) =>
    listen("session:error", (e) => cb(decodeMessage(e.payload))),
  /** The learn-selection hotkey added a term to the personal dictionary. */
  onDictionaryLearned: (cb: (term: string) => void) =>
    listen("dictionary:learned", (e) => cb(String((e.payload as { term?: unknown } | null)?.term ?? ""))),
  onSettingsChanged: (cb: (s: Settings) => void) =>
    listen("settings:changed", (e) => cb(e.payload as Settings)),
  onPendingChanged: (cb: (payload: { pending_count?: number; latest_id?: string }) => void) =>
    listen("pending:changed", (e) => cb(e.payload as { pending_count?: number; latest_id?: string })),
  /** A background retry recovered an interrupted take; nothing was typed. */
  onPendingRecovered: (cb: (payload: { final_text: string; mode: string; app_name: string | null; in_history: boolean }) => void) =>
    listen("pending:recovered", (e) => {
      const payload = e.payload as { final_text?: unknown; mode?: unknown; app_name?: unknown; in_history?: unknown } | null;
      cb({
        final_text: typeof payload?.final_text === "string" ? payload.final_text : "",
        mode: typeof payload?.mode === "string" ? payload.mode : "dictate",
        app_name: typeof payload?.app_name === "string" ? payload.app_name : null,
        // Older payloads had no flag and always meant "saved to History".
        in_history: payload?.in_history !== false,
      });
    }),
  /** The recent-results palette was shown again; reload its list. */
  onRecentsShow: (cb: () => void) => listen("recents:show", () => cb()),
  onDictationPaused: (cb: (paused: boolean) => void) =>
    listen("dictation:paused", (e) => cb(Boolean((e.payload as { paused?: unknown } | null)?.paused))),
  onAppNavigate: (cb: (payload: { tab: string; section?: string }) => void) =>
    listen("app:navigate", (e) => {
      const payload = e.payload as { tab?: unknown; section?: unknown } | null;
      if (payload && typeof payload.tab === "string") {
        cb({ tab: payload.tab, section: typeof payload.section === "string" ? payload.section : undefined });
      }
    }),
  onUpdaterChanged: (cb: (snapshot: UpdaterSnapshot) => void) =>
    listen("updater:changed", (e) => cb(e.payload as UpdaterSnapshot)),
  /** Fired when a background check finds a version the user has not seen yet. */
  onUpdaterAvailable: (cb: (update: UpdateInfo) => void) =>
    listen("updater:available", (e) => cb(e.payload as UpdateInfo)),
};

export type { UnlistenFn };
