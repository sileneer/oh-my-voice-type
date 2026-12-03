import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type { HistoryEntry, Settings } from "./api";

const now = Date.now();
export const mockSettings: Settings = {
  schema_version: 3,
  asr_profiles: [{
    id: "asr-demo", label: "OpenAI Whisper", engine: "openai_compatible", preset: "openai",
    base_url: "https://api.openai.com/v1", model: "gpt-transcribe",
    extra_options: [["response_format", "json"]], credential_id: "cred-asr", credential_hint: "1234", allow_insecure_http: false,
  }],
  llm_profiles: [{
    id: "llm-demo", label: "DeepSeek", engine: "custom", format: "open_ai_chat", preset: "deepseek",
    base_url: "https://api.deepseek.com/v1", model: "deepseek-flash",
    credential_id: "cred-llm", credential_hint: "5678", allow_insecure_http: false,
  }],
  active_asr_profile_id: "asr-demo",
  active_llm_profile_id: "llm-demo",
  cleanup: { max_tokens: 1024, temperature: 0 },
  hotkey: { dictate: "right-alt", smart_gestures: true, dictate_alt: null, translate: "f8", edit_selection: "f9", ask: "f10", translate_selection: "f6", notes: "f7", undo: "", insert_last: "", learn_selection: "", recents: "", pause: "" },
  dictation: {
    language: null, cleanup_enabled: true, preserve_wording: true, no_list_formatting: false,
    app_tones: [{ app: "Slack", style: " concise and friendly" }, { app: "Visual Studio Code", style: "", skip_cleanup: true }, { app: "Remote Desktop", style: "", copy_only: true }], translate_target: "English",
    default_mode: "dictate", default_tone: "Clear and natural",
    custom_instruction: "Use British spelling and avoid em dashes.",
    notes_template: "",
    snippets: [{ trigger: "my email", text: "me@example.com" }, { trigger: "today", text: "{date}" }],
    replacements: [{ from: "my company", to: "Acme Inc." }],
    cjk_spacing: true, drop_trailing_period: false, voice_commands: true, spoken_punctuation: true, punctuation_style: "cjk_full_width",
  },
  context: { include_app_context: true, include_caret_context: false, max_caret_chars: 300 },
  history: { retention_days: 30, keep_audio: false, audio_budget_mb: null, pending_retention_days: 7, auto_recover_pending: true, auto_backup_days: 7 },
  audio: { mic_device: null, mute_output_while_dictating: false, prewarm: true, max_recording_seconds: 540, auto_stop_silence_seconds: null, feedback_sounds: false, input_gain_db: 0 },
  ui: { locale: "en", theme: "system", onboarding_completed: true, close_to_tray: true, check_for_updates: true, launch_at_login: false, skipped_version: null },
};

/** Backup timestamps written in this mock session; seeded so the UI has a date. */
const mockBackups: number[] = [now - 2 * 86_400_000, now - 9 * 86_400_000];

const sampleTexts = [
  "Ship the release notes before the standup and keep the summary concise.",
  "The standby power consumption is 1.2 watts, so the battery estimate needs to be recalculated.",
  "Can you review the migration plan and flag any compatibility risks?",
  "今天的会议改到下午三点，请同步更新日历邀请。",
];
const history: HistoryEntry[] = Array.from({ length: 55 }, (_, index) => ({
  id: `history-${index}`,
  created_at_ms: now - index * 3_600_000,
  mode: index % 5 === 0 ? "translate" : index % 7 === 0 ? "edit_selection" : index % 11 === 0 ? "ask" : index % 13 === 0 ? "notes" : "dictate",
  app_name: index % 2 ? "Visual Studio Code" : "Slack",
  raw_text: index === 3 ? "We use cube cronets for orchestration." : index === 40 ? "Quarterly planning notes for the design team." : sampleTexts[index % sampleTexts.length],
  final_text: index === 3 ? "We use Kubernetes for orchestration." : index === 40 ? "Quarterly planning notes for the design team." : sampleTexts[index % sampleTexts.length],
  asr_ms: 280 + index,
  cleanup_ms: index % 3 ? 420 + index : null,
  insert_ok: index % 9 !== 0,
  pinned: index === 2 || index === 8,
  target_language: index % 5 === 0 ? "English" : null,
  delivery_status: index % 9 === 0 ? "copied" : "inserted",
  warnings: index % 9 === 0 ? ["Clipboard fallback used"] : [],
  audio_path: index === 1 ? "audio/history-1.wav" : null,
}));

/** A quarter second of silence, so the mock details sheet can show the player. */
function mockWavBase64() {
  const rate = 8000;
  const samples = rate / 4;
  const bytes = new Uint8Array(44 + samples * 2);
  const view = new DataView(bytes.buffer);
  const ascii = (offset: number, text: string) => {
    for (let index = 0; index < text.length; index += 1) bytes[offset + index] = text.charCodeAt(index);
  };
  ascii(0, "RIFF");
  view.setUint32(4, 36 + samples * 2, true);
  ascii(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  ascii(36, "data");
  view.setUint32(40, samples * 2, true);
  return btoa(String.fromCharCode(...bytes));
}

let activeMockSession: string | null = null;
let createdHistoryIds = 0;
/** Mirrors the runtime pause switch; not part of settings. */
let dictationPaused = new URLSearchParams(window.location.search).get("paused") === "1";
let dictationPauseUntil: number | null = null;
const cancelledSessions = new Set<string>();

/** Same word counting as the backend: CJK characters count one word each. */
const mockWords = (text: string) => (text.match(/[぀-ヿ㐀-鿿]|[\p{L}\p{N}]+/gu) ?? []).length;

/** A server on this machine needs no key, matching the backend readiness rule. */
const isLocalEndpoint = (url?: string | null) => {
  if (!url) return false;
  try {
    const host = new URL(url).hostname.replace(/^\[|\]$/g, "").toLowerCase();
    return host === "localhost" || host === "::1" || /^127\./.test(host);
  } catch {
    return false;
  }
};

export function installTauriMock() {
  const params = new URLSearchParams(window.location.search);
  const state = structuredClone(mockSettings);
  if (params.get("locale") === "zh-CN") state.ui.locale = "zh-CN";
  const themeParam = params.get("theme");
  if (themeParam === "dark" || themeParam === "light") state.ui.theme = themeParam;
  if (params.get("onboarding") === "1") state.ui.onboarding_completed = false;
  const emptyMock = params.get("empty") === "1";
  if (emptyMock) {
    state.asr_profiles = [];
    state.llm_profiles = [];
    state.active_asr_profile_id = null;
    state.active_llm_profile_id = null;
  }
  const activeHistory = emptyMock ? [] : structuredClone(history);
  /** Put back by `history_undo_delete`, mirroring the backend's last batch. */
  let mockLastDeleted: HistoryEntry[] = [];
  const pending = emptyMock ? [] : [
    { id: "pending-1", created_at_ms: now - 900_000, mode: "translate", target_language: "English", stage: "interrupted", attempts: 0, raw_text: "请把这段文字翻译成英文。", final_text: "", error: "Interrupted by restart", has_audio: true, delivery_uncertain: false },
    { id: "pending-2", created_at_ms: now - 1_800_000, mode: "dictate", target_language: null, stage: "needs_review", attempts: 1, raw_text: "Check the deployment status.", final_text: "Check the deployment status.", error: null, has_audio: false, delivery_uncertain: true },
  ];
  const readinessFor = (role: "asr" | "llm") => {
    const activeId = role === "asr" ? state.active_asr_profile_id : state.active_llm_profile_id;
    const list = role === "asr" ? state.asr_profiles : state.llm_profiles;
    const active = list.find((item) => item.id === activeId);
    if (!active) return { state: "missing_profile", profile_id: null, credential_id: null, message: null };
    if (!active.credential_id && !isLocalEndpoint(active.base_url)) return { state: "missing_key", profile_id: active.id, credential_id: null, message: null };
    return { state: "ready", profile_id: active.id, credential_id: active.credential_id, message: null };
  };
  mockWindows("main", "pill");
  // The list and "delete matched" share one filter, so they must agree on
  // what matches. `history_list` receives camelCase command parameters while
  // the filter struct keeps serde's snake_case keys; read both so a key
  // regression fails here instead of only in the app.
  const filterEntries = (raw: Record<string, unknown>) => {
    const query = typeof raw.query === "string" ? raw.query.toLowerCase() : "";
    const mode = typeof raw.mode === "string" ? raw.mode : null;
    const delivery = typeof raw.delivery === "string" ? raw.delivery : null;
    const appName = typeof raw.appName === "string"
      ? raw.appName
      : typeof raw.app_name === "string" ? raw.app_name : null;
    const pinned = raw.pinned === true;
    const from = typeof raw.fromMs === "number"
      ? raw.fromMs
      : typeof raw.from_ms === "number" ? raw.from_ms : 0;
    const to = typeof raw.toMs === "number"
      ? raw.toMs
      : typeof raw.to_ms === "number" ? raw.to_ms : Number.MAX_SAFE_INTEGER;
    return activeHistory.filter((entry) =>
      (!query || entry.final_text.toLowerCase().includes(query) || entry.raw_text.toLowerCase().includes(query)) &&
      (!mode || entry.mode === mode) && (!delivery || entry.delivery_status === delivery) &&
      (!appName || entry.app_name === appName) &&
      (!pinned || entry.pinned) && entry.created_at_ms >= from && entry.created_at_ms < to,
    );
  };
  mockIPC((command, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    switch (command) {
      case "get_settings": return structuredClone(state);
      case "default_hotkeys": return { dictate: "right-alt", smart_gestures: true, dictate_alt: null, translate: "", edit_selection: "", ask: "", translate_selection: "", notes: "", undo: "", insert_last: "", learn_selection: "", recents: "", pause: "" };
      case "diagnostics": return [
        "oh-my-voice-type 0.1.5 (windows x86_64)",
        "ASR: OpenAI-compatible · Custom · whisper-1",
        "LLM: OpenAI · gpt-4o-mini",
        "History: 55 entries · 2 interrupted",
        "Dictation: idle · cleanup on · language auto",
        "UI: en · system · hotkey right-alt",
      ].join("\n");
      case "set_settings": {
        Object.assign(state, structuredClone(args.settings));
        // The backend emits this so every open view picks up the new settings;
        // without it the preview kept showing stale values after a save.
        void emit("settings:changed", structuredClone(state));
        return structuredClone(state);
      }
      case "permission_status": return { platform: "windows", microphone: "granted_at_first_capture", accessibility: "not_required" };
      case "api_status": return {
        asr: readinessFor("asr"),
        llm: readinessFor("llm"),
      };
      case "list_mics": return ["Default microphone", "Studio Microphone"];
      case "mic_test": return { peak: 0.28, seconds: 1.8, used_device: null, fell_back: false };
      case "history_list": {
        const limit = Number(args.limit ?? 50);
        const offset = Number(args.offset ?? 0);
        const filtered = filterEntries(args).sort((a, b) => (args.newestFirst === true ? 0 : Number(b.pinned) - Number(a.pinned)) || b.created_at_ms - a.created_at_ms);
        return { entries: structuredClone(filtered.slice(offset, offset + limit)), total: filtered.length };
      }
      case "history_apps":
        return [...new Set(activeHistory.map((entry) => entry.app_name).filter((app): app is string => Boolean(app)))];
      case "history_stats": {
        const since = typeof args.sinceMs === "number" ? args.sinceMs : 0;
        const counted = activeHistory.filter((entry) => entry.final_text);
        const today = counted.filter((entry) => entry.created_at_ms >= since);
        return {
          sessions: counted.length,
          words: counted.reduce((sum, entry) => sum + mockWords(entry.final_text), 0),
          sessions_since: today.length,
          words_since: today.reduce((sum, entry) => sum + mockWords(entry.final_text), 0),
          first_at_ms: counted.length ? Math.min(...counted.map((entry) => entry.created_at_ms)) : null,
        };
      }
      // Same shape as the backend: one row per local day, oldest first.
      case "history_daily": {
        const days = Math.max(1, Math.min(30, Number(args.days ?? 7)));
        return Array.from({ length: days }, (_, index) => {
          const date = new Date();
          date.setHours(0, 0, 0, 0);
          date.setDate(date.getDate() - (days - 1 - index));
          const rows = activeHistory.filter((entry) => {
            const at = new Date(entry.created_at_ms);
            return at.getFullYear() === date.getFullYear() && at.getMonth() === date.getMonth() && at.getDate() === date.getDate();
          });
          const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
          return { day: key, sessions: rows.length, words: rows.reduce((sum, entry) => sum + mockWords(entry.final_text), 0) };
        });
      }
      // Same shape as the backend: top apps and modes over a window.
      case "history_breakdown": {
        const days = Math.max(1, Math.min(90, Number(args.days ?? 30)));
        const since = Date.now() - days * 86_400_000;
        const recent = activeHistory.filter((entry) => entry.final_text && entry.created_at_ms >= since);
        const groups = new Map<string, { name: string; sessions: number; words: number }>();
        const bucket = (name: string | null | undefined, entry: HistoryEntry) => {
          if (!name) return;
          const found = groups.get(name) ?? { name, sessions: 0, words: 0 };
          found.sessions += 1;
          found.words += mockWords(entry.final_text);
          groups.set(name, found);
        };
        for (const entry of recent) bucket(entry.app_name, entry);
        const apps = [...groups.values()].sort((a, b) => b.sessions - a.sessions).slice(0, 5);
        groups.clear();
        for (const entry of recent) bucket(entry.mode, entry);
        const modes = [...groups.values()].sort((a, b) => b.sessions - a.sessions).slice(0, 6);
        return { apps, modes };
      }
      case "history_delete": {
        const index = activeHistory.findIndex((entry) => entry.id === args.id);
        if (index >= 0) mockLastDeleted = [structuredClone(activeHistory[index])];
        if (index >= 0) activeHistory.splice(index, 1);
        return undefined;
      }
      case "history_delete_all": {
        mockLastDeleted = structuredClone(activeHistory);
        activeHistory.splice(0);
        return undefined;
      }
      case "history_delete_filtered": {
        const match = new Set(filterEntries((args.filter ?? {}) as Record<string, unknown>).map((entry) => entry.id));
        const kept = activeHistory.filter((entry) => !match.has(entry.id));
        const deleted = activeHistory.length - kept.length;
        mockLastDeleted = structuredClone(activeHistory.filter((entry) => match.has(entry.id)));
        activeHistory.splice(0, activeHistory.length, ...kept);
        return deleted;
      }
      case "history_undo_delete": {
        let restored = 0;
        for (const entry of mockLastDeleted) {
          if (!activeHistory.some((item) => item.id === entry.id)) {
            activeHistory.push(entry);
            restored += 1;
          }
        }
        mockLastDeleted = [];
        return restored;
      }
      case "history_set_pinned": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (entry) entry.pinned = Boolean(args.pinned);
        return undefined;
      }
      case "history_pin_filtered": {
        const match = new Set(filterEntries((args.filter ?? {}) as Record<string, unknown>).map((entry) => entry.id));
        let updated = 0;
        for (const entry of activeHistory) {
          if (!match.has(entry.id)) continue;
          entry.pinned = Boolean(args.pinned);
          updated += 1;
        }
        return updated;
      }
      case "history_update_text": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (!entry) throw new Error("history entry not found");
        entry.final_text = String(args.text);
        return { entry: structuredClone(entry), learned: [] };
      }
      case "history_reprocess": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (!entry) throw new Error("history entry not found");
        const mode = typeof args.mode === "string" ? args.mode : entry.mode;
        const target = typeof args.targetLanguage === "string" ? args.targetLanguage : null;
        const tone = typeof args.tone === "string" ? args.tone : null;
        // Like the backend: a new row is appended and the original is kept.
        const created: HistoryEntry = {
          ...structuredClone(entry),
          id: `history-reprocessed-${createdHistoryIds++}`,
          created_at_ms: Date.now(),
          mode,
          target_language: mode === "translate" ? (target ?? "English") : null,
          final_text: tone
            ? `${entry.final_text} [${tone}]`
            : mode === "notes"
              ? `- ${entry.raw_text}`
              : mode === "translate" ? `[${target ?? "English"}] ${entry.raw_text}` : `${entry.final_text} (reprocessed)`,
          pinned: false,
          delivery_status: "needs_review",
        };
        activeHistory.unshift(created);
        return structuredClone(created);
      }
      case "history_export_audio": return false;
      case "insert_generated_text": return undefined;
      case "history_summarize": {
        const matched = filterEntries((args.filter ?? {}) as Record<string, unknown>);
        return {
          text: `Summary of ${matched.length} entries.\n\n- The release is on track.`,
          entries: matched.length,
        };
      }
      case "history_retranscribe": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (!entry) throw new Error("history entry not found");
        if (!entry.audio_path) throw new Error("this entry has no saved recording");
        const created: HistoryEntry = {
          ...structuredClone(entry),
          id: `history-retranscribed-${createdHistoryIds++}`,
          created_at_ms: Date.now(),
          final_text: `${entry.raw_text} (retranscribed)`,
          pinned: false,
          delivery_status: "needs_review",
        };
        activeHistory.unshift(created);
        return structuredClone(created);
      }
      case "preview_cleanup": {
        const text = String(args.text ?? "")
          .replace(/\b(uh|um|you know|like)\b/gi, "")
          .replace(/\s+/g, " ")
          .trim();
        if (!text) return "";
        const capitalized = text.charAt(0).toUpperCase() + text.slice(1);
        return `${capitalized.replace(/[.,!?]+$/, "")}.`;
      }
      case "history_audio_playback": return mockWavBase64();
      case "history_delete_audio": {
        const target = activeHistory.find((entry) => entry.id === args.id);
        if (!target || !target.audio_path) return false;
        target.audio_path = null;
        return true;
      }
      case "history_delete_all_audio": {
        const removed = activeHistory.filter((entry) => entry.audio_path).length;
        activeHistory.forEach((entry) => { entry.audio_path = null; });
        return removed;
      }
      case "transcribe_audio_file": {
        const base = activeHistory[0];
        const created: HistoryEntry = {
          ...structuredClone(base),
          id: `history-file-${Date.now()}`,
          created_at_ms: Date.now(),
          app_name: null,
          raw_text: "Imported recording",
          final_text: "Transcript from the imported audio file.",
          delivery_status: "needs_review",
          pinned: false,
        };
        activeHistory.unshift(created);
        return structuredClone(created);
      }
      case "history_reinsert": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (!entry) throw new Error("history entry not found");
        return undefined;
      }
      case "history_suggest_terms": {
        const entry = activeHistory.find((item) => item.id === args.id);
        return entry && entry.raw_text !== entry.final_text ? ["Kubernetes"] : [];
      }
      case "history_suggest_replacement": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (!entry || (entry.mode !== "dictate" && entry.mode !== "notes") || entry.raw_text === entry.final_text) return null;
        // Like the backend: an already configured rule is not offered again.
        const configured = (state.dictation.replacements ?? []).some((rule) => rule.from.trim().toLowerCase() === "cube cronets");
        return configured ? null : { from: "cube cronets", to: "Kubernetes" };
      }
      case "history_add_to_dictionary": return [{ term: String(args.term) }];
      case "history_add_snippet": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (!entry) throw new Error("history entry not found");
        const trigger = String(args.trigger).trim();
        if (!trigger) throw new Error("a snippet needs a spoken cue");
        const snippets = state.dictation.snippets ?? [];
        if (snippets.some((snippet) => snippet.trigger.toLowerCase() === trigger.toLowerCase())) {
          throw new Error("a snippet with this cue already exists");
        }
        snippets.push({ trigger, text: entry.final_text || entry.raw_text });
        state.dictation.snippets = snippets;
        return structuredClone(snippets);
      }
      case "export_history": return true;
      case "export_history_csv": return true;
      case "export_history_backup": return true;
      case "import_history_backup": return { imported: 2, skipped: 1, terms: 3, snippets: 2, replacements: 1 };
      case "backup_status": return { last_ms: mockBackups.length ? Math.max(...mockBackups) : null, count: mockBackups.length };
      case "backup_now": {
        const at = Date.now();
        mockBackups.push(at);
        return `C:\\Users\\you\\AppData\\Roaming\\ovt\\backups\\history-${at}.json`;
      }
      case "restore_latest_backup": return mockBackups.length ? { imported: 2, skipped: 3, terms: 1, snippets: 0, replacements: 0 } : null;
      case "backup_delete_all": {
        const removed = mockBackups.length;
        mockBackups.length = 0;
        return removed;
      }
      case "storage_status": return {
        history_bytes: 2_412_000, audio_bytes: 18_700_000, audio_files: 12,
        pending_bytes: 320_000, pending_files: 1,
        backup_bytes: mockBackups.length * 1_850_000, backup_files: mockBackups.length,
      };
      case "copy_text": return undefined;
      case "pending_list": return structuredClone(pending);
      case "pending_retry": {
        const index = pending.findIndex((task) => task.id === args.id);
        if (index >= 0) pending.splice(index, 1);
        void emit("pending:changed", { count: pending.length });
        return undefined;
      }
      case "pending_copy": return undefined;
      case "pending_insert": {
        const index = pending.findIndex((task) => task.id === args.id);
        if (index < 0) throw new Error("pending task not found");
        if (!(pending[index].final_text || pending[index].raw_text)) {
          throw new Error("this task has no processed text to insert");
        }
        pending.splice(index, 1);
        void emit("pending:changed", { count: pending.length });
        return undefined;
      }
      // Like the backend, deletes emit `pending:changed` so every count updates.
      case "pending_discard": {
        const index = pending.findIndex((task) => task.id === args.id);
        if (index >= 0) pending.splice(index, 1);
        void emit("pending:changed", { count: pending.length });
        return undefined;
      }
      case "pending_cleanup": {
        const deleted = pending.splice(0).length;
        void emit("pending:changed", { count: 0 });
        return { deleted_count: deleted, freed_bytes: deleted * 512 };
      }
      case "pill_hide": return undefined;
      case "recents_hide": return undefined;
      case "recents_insert": {
        const entry = activeHistory.find((item) => item.id === args.id);
        if (!entry) throw new Error("history entry not found");
        return undefined;
      }
      case "dictionary_list": return [{ term: "Qoder", hits: 7 }, { term: "WebView2", hits: 2 }, { term: "standby power", hits: 1 }];
      case "dictation_pause_for": {
        const minutes = typeof args.minutes === "number" ? args.minutes : 60;
        dictationPaused = true;
        dictationPauseUntil = Date.now() + minutes * 60_000;
        void emit("dictation:paused", { paused: true });
        return true;
      }
      case "dictionary_import": {
        const entries = [{ term: "Qoder" }, { term: "WebView2" }, { term: "standby power" }, { term: "Kubernetes" }];
        return { entries, added: 1 };
      }
      case "dictionary_export": return true;
      case "dictionary_add": return [{ term: String(args.term) }];
      case "dictionary_rename":
        if (typeof args.oldTerm !== "string" || typeof args.newTerm !== "string") throw new Error("command dictionary_rename missing required key oldTerm/newTerm");
        return [{ term: args.newTerm }];
      case "dictionary_remove": return [];
      case "updater_status": return { status: "idle", current_version: "0.1.0", update: null, progress: null, message: null, checked_at_ms: null };
      case "updater_check": return params.get("update") === "1"
        ? { status: "available", current_version: "0.1.0", update: { version: "0.2.0", notes: "## What's Changed\n- Faster dictation start\n- Signed in-app updates", pub_date: new Date().toISOString() }, progress: null, message: null, checked_at_ms: Date.now() }
        : { status: "up-to-date", current_version: "0.1.0", update: null, progress: null, message: null, checked_at_ms: Date.now() };
      case "updater_install": return undefined;
      case "updater_skip": return { status: "up-to-date", current_version: "0.1.0", update: null, progress: null, message: null, checked_at_ms: Date.now() };
      case "updater_restart": return undefined;
      case "session_start": {
        if (dictationPaused) throw new Error("dictation is paused — resume it from the tray menu or the Home banner");
        const request = args.request as { mode?: string; target_language?: string };
        const sessionId = `session-${Date.now()}`;
        activeMockSession = sessionId;
        cancelledSessions.delete(sessionId);
        void (async () => {
          if (cancelledSessions.has(sessionId)) return;
          await emit("session:state", { session_id: sessionId, mode: request.mode, state: "starting" });
          if (cancelledSessions.has(sessionId)) return;
          await emit("session:state", { session_id: sessionId, mode: request.mode, state: "recording" });
          await new Promise((resolve) => setTimeout(resolve, 900));
          if (cancelledSessions.has(sessionId)) return;
          await emit("session:state", { session_id: sessionId, mode: request.mode, state: "processing" });
          if (cancelledSessions.has(sessionId)) return;
          await emit("session:outcome", { id: `outcome-${Date.now()}`, raw_text: "Ship the release notes.", final_text: "Ship the release notes before standup.", mode: request.mode, timings: { asr_ms: 280, cleanup_ms: 410, total_ms: 980 }, inserted: true, warnings: [] });
          await emit("session:state", { session_id: sessionId, mode: request.mode, state: "idle" });
          activeMockSession = null;
        })();
        return { session_id: sessionId };
      }
      case "dictation_toggle": return undefined;
      case "translate_selection": return undefined;
      case "dictation_cancel":
        if (activeMockSession) {
          cancelledSessions.add(activeMockSession);
          void emit("session:state", { session_id: activeMockSession, state: "idle" });
          activeMockSession = null;
        }
        return undefined;
      case "dictation_stop": {
        const sessionId = activeMockSession;
        if (!sessionId) return undefined;
        // Finish the scripted take now instead of waiting out its timer.
        cancelledSessions.add(sessionId);
        void (async () => {
          await emit("session:state", { session_id: sessionId, mode: "dictate", state: "processing" });
          await emit("session:outcome", { id: `outcome-${Date.now()}`, raw_text: "Ship the release notes.", final_text: "Ship the release notes before standup.", mode: "dictate", timings: { asr_ms: 280, cleanup_ms: 410, total_ms: 690 }, inserted: true, warnings: [] });
          await emit("session:state", { session_id: sessionId, mode: "dictate", state: "idle" });
          activeMockSession = null;
        })();
        return undefined;
      }
      case "dictation_paused":
        return dictationPaused;
      case "dictation_pause_until":
        return dictationPauseUntil;
      case "set_dictation_paused": {
        dictationPaused = args.paused === true;
        if (!dictationPaused) dictationPauseUntil = null;
        void emit("dictation:paused", { paused: dictationPaused });
        return dictationPaused;
      }
      case "save_asr_profile": {
        const incoming = structuredClone(args.profile) as Settings["asr_profiles"][number];
        if (!incoming.id) incoming.id = `asr-${Date.now()}`;
        if (typeof args.apiKey === "string" && args.apiKey.trim()) {
          incoming.credential_id = `cred-${Date.now()}`;
          incoming.credential_hint = args.apiKey.trim().slice(-4);
        }
        const index = state.asr_profiles.findIndex((item) => item.id === incoming.id);
        if (index >= 0) state.asr_profiles[index] = incoming;
        else state.asr_profiles.push(incoming);
        if (!state.active_asr_profile_id) state.active_asr_profile_id = incoming.id;
        return structuredClone(state);
      }
      case "save_llm_profile": {
        const incoming = structuredClone(args.profile) as Settings["llm_profiles"][number];
        if (!incoming.id) incoming.id = `llm-${Date.now()}`;
        if (typeof args.apiKey === "string" && args.apiKey.trim()) {
          incoming.credential_id = `cred-${Date.now()}`;
          incoming.credential_hint = args.apiKey.trim().slice(-4);
        }
        const index = state.llm_profiles.findIndex((item) => item.id === incoming.id);
        if (index >= 0) state.llm_profiles[index] = incoming;
        else state.llm_profiles.push(incoming);
        if (!state.active_llm_profile_id) state.active_llm_profile_id = incoming.id;
        return structuredClone(state);
      }
      case "delete_profile": {
        const role = args.role as "asr" | "llm";
        const id = String(args.id ?? "");
        if (role === "asr") {
          state.asr_profiles = state.asr_profiles.filter((item) => item.id !== id);
          if (state.active_asr_profile_id === id) state.active_asr_profile_id = null;
        } else {
          state.llm_profiles = state.llm_profiles.filter((item) => item.id !== id);
          if (state.active_llm_profile_id === id) state.active_llm_profile_id = null;
        }
        return structuredClone(state);
      }
      case "set_active_profile": {
        const role = args.role as "asr" | "llm";
        const id = String(args.id ?? "");
        if (role === "asr") state.active_asr_profile_id = id;
        else state.active_llm_profile_id = id;
        return structuredClone(state);
      }
      case "test_profile":
        return args.mode === "check"
          ? { ok: true, verified: false, message: "endpoint reachable (HTTP 200); key not verified", elapsed_ms: 85 }
          : { ok: true, verified: true, message: "Mock provider responded", elapsed_ms: 180 };
      case "list_models": {
        const req = (args.args ?? {}) as {
          role?: "asr" | "llm";
          protocol?: "open_ai" | "anthropic";
          base_url?: string | null;
          api_key?: string | null;
        };
        if (req.api_key === "invalid-key") {
          throw new Error("models: authentication failed — check the API key");
        }
        const ok = (models: Array<{ id: string; label?: string }>) => ({ outcome: "ok" as const, models });
        const url = (req.base_url ?? "").toLowerCase();
        if (req.protocol === "anthropic" || url.includes("anthropic")) {
          return ok([
            { id: "claude-haiku-5-5", label: "Claude Haiku 5.5" },
            { id: "claude-sonnet-5-5", label: "Claude Sonnet 5.5" },
            { id: "claude-opus-5-5", label: "Claude Opus 5.5" },
          ]);
        }
        if (req.role === "asr") {
          if (url.includes("groq")) return ok([{ id: "whisper-large-v3-turbo" }, { id: "whisper-large-v3" }]);
          if (url.includes("mistral")) return ok([{ id: "voxtral-mini-transcribe-3" }, { id: "voxtral-small-transcribe-3" }]);
          if (url.includes("siliconflow")) return ok([{ id: "FunAudioLLM/SenseVoiceSmall" }, { id: "TeleAI/TeleSpeechASR" }]);
          if (url.includes("stepfun")) return ok([{ id: "stepaudio-2.5-asr" }, { id: "step-asr" }]);
          if (url.includes("unisound")) return { outcome: "no_matching_models" as const, models: [] };
          if (url.includes("bigmodel") || url.includes("z.ai")) return ok([{ id: "glm-asr-2512" }, { id: "glm-asr" }]);
          if (url.includes("openrouter")) return ok([{ id: "openai/whisper-large-v3-turbo" }, { id: "openai/whisper-large-v3" }, { id: "openai/whisper-1" }]);
          return ok([
            { id: "gpt-transcribe" },
            { id: "gpt-4o-mini-transcribe" },
            { id: "gpt-4o-transcribe" },
            { id: "whisper-1" },
          ]);
        }
        if (url.includes("minimax")) return ok([{ id: "MiniMax-M3.1-Flash" }, { id: "MiniMax-M3" }]);
        if (url.includes("deepseek")) return ok([{ id: "deepseek-flash" }, { id: "deepseek-v4-pro" }, { id: "deepseek-chat" }]);
        if (url.includes("googleapis")) return ok([{ id: "gemini-3.1-flash-lite" }, { id: "gemini-3-flash" }, { id: "gemini-2.5-flash" }]);
        if (url.includes("x.ai")) return ok([{ id: "grok-4.3" }, { id: "grok-4.7" }]);
        if (url.includes("moonshot")) return ok([{ id: "kimi-k2.5" }, { id: "kimi-k2.7-code" }]);
        if (url.includes("dashscope")) return ok([{ id: "qwen-flash" }, { id: "qwen-plus" }, { id: "qwen-max" }]);
        if (url.includes("groq")) return ok([{ id: "openai/gpt-oss-20b" }, { id: "llama-3.1-8b-instant" }, { id: "llama-3.3-70b-versatile" }]);
        if (url.includes("unisound")) return ok([{ id: "u2-flash" }, { id: "u2" }, { id: "u2-med" }, { id: "u2-radimed" }]);
        return ok([
          { id: "gpt-5.4-mini" },
          { id: "gpt-5.4-nano" },
          { id: "gpt-5.4" },
          { id: "gpt-4.1-mini" },
        ]);
      }
      case "export_config": return true;
      case "import_config": return structuredClone(state);
      case "export_personalization": return true;
      case "import_personalization": {
        state.dictation.snippets = [...(state.dictation.snippets ?? []), { trigger: "my address", text: "1 Main St" }];
        state.dictation.replacements = [...(state.dictation.replacements ?? []), { from: "teh", to: "the" }];
        state.dictation.app_tones = [...state.dictation.app_tones, { app: "Notion", style: "brief" }];
        void emit("settings:changed", structuredClone(state));
        return { snippets: 1, replacements: 1, app_rules: 1 };
      }
      case "open_settings_folder": return undefined;
      case "open_logs_folder": return undefined;
      case "open_external_url": return undefined;
      default: return undefined;
    }
  }, { shouldMockEvents: true });

  if (params.get("view") === "pill") {
    void (async () => {
      await new Promise((resolve) => setTimeout(resolve, 250));
      await emit("session:state", { session_id: "pill-demo", mode: "dictate", state: "starting" });
      await emit("session:state", { session_id: "pill-demo", mode: "dictate", state: "recording" });
      await new Promise((resolve) => setTimeout(resolve, 1800));
      await emit("session:state", { session_id: "pill-demo", mode: "dictate", state: "processing" });
      await emit("session:outcome", { id: "pill-outcome", raw_text: "Hello", final_text: "Hello from the floating pill.", mode: "dictate", timings: { asr_ms: 200, cleanup_ms: 300, total_ms: 600 }, inserted: true, warnings: [] });
      await emit("session:state", { session_id: "pill-demo", mode: "dictate", state: "idle" });
    })();
  }
}
