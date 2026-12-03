import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  BookmarkPlus, BookPlus, Check, ChevronDown, ChevronRight, Copy, Download, Eraser, FileAudio, FileText, History as HistoryIcon,
  Languages, LoaderCircle, PencilLine, Pin, Replace, RotateCcw, Search, Sparkles, TextCursorInput, Trash2, TriangleAlert,
  Upload, X,
} from "lucide-react";
import {
  api, events, type HistoryEntry, type HistoryQuery, type Mode, type PendingRecord, type Replacement,
} from "../lib/api";
import { notify } from "../lib/notify";
import { localizeHotkey, translationTargets, type Locale, type MessageKey, type TFunc } from "../i18n";
import { type DiffPart, diffWords, formatWhen, buildHistoryCsv, buildHistoryMarkdown, highlightParts, countWords } from "../lib/format";
import { localizeMessage } from "../lib/messages";
import { cn } from "../lib/utils";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Badge } from "./ui/badge";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";
import { Textarea } from "./ui/textarea";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuTrigger } from "./ui/dropdown-menu";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";
import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent,
  AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from "./ui/alert-dialog";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { PageHeader } from "./app/PageHeader";
import { EmptyState } from "./app/EmptyState";
import LanguagePicker from "./LanguagePicker";

/** Tone choices for "rewrite this entry"; the label is also the instruction. */
const REWRITE_TONES: MessageKey[] = [
  "settings.tonePreset.professional",
  "settings.tonePreset.friendly",
  "settings.tonePreset.direct",
  "settings.tonePreset.detailed",
];

const PAGE_SIZE = 50;

export default function HistoryList({ locale, t, hotkey = "right-alt", defaultTarget, filter }: { locale: Locale; t: TFunc; hotkey?: string; defaultTarget?: string; filter?: { delivery: NonNullable<HistoryEntry["delivery_status"]> | null; nonce: number } | null }) {
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [pending, setPending] = useState<PendingRecord[]>([]);
  const [total, setTotal] = useState(0);
  const [query, setQuery] = useState("");
  const [mode, setMode] = useState<"all" | Mode>("all");
  const [delivery, setDelivery] = useState<"all" | NonNullable<HistoryEntry["delivery_status"]>>(filter?.delivery ?? "all");
  const [appFilter, setAppFilter] = useState<"all" | string>("all");
  const [apps, setApps] = useState<string[]>([]);
  const [pinnedOnly, setPinnedOnly] = useState(false);
  const [dateRange, setDateRange] = useState<"all" | "today" | "week" | "month" | "custom">("all");
  // "YYYY-MM-DD" from the date inputs; empty means unbounded on that side.
  const [customFrom, setCustomFrom] = useState("");
  const [customTo, setCustomTo] = useState("");
  const [loading, setLoading] = useState(true);
  const [loaded, setLoaded] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<HistoryEntry | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<HistoryEntry | "all" | "filtered" | null>(null);
  const [discardTarget, setDiscardTarget] = useState<PendingRecord | null>(null);
  const [dictionaryOpen, setDictionaryOpen] = useState(false);
  const [dictionaryTerm, setDictionaryTerm] = useState("");
  const [snippetOpen, setSnippetOpen] = useState(false);
  const [snippetCue, setSnippetCue] = useState("");
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [replacementSuggestion, setReplacementSuggestion] = useState<Replacement | null>(null);
  const [retrying, setRetrying] = useState<Set<string>>(() => new Set());
  const [retryingAll, setRetryingAll] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [transcribing, setTranscribing] = useState(false);
  const [summaryOpen, setSummaryOpen] = useState(false);
  const [summarizing, setSummarizing] = useState(false);
  const [summaryText, setSummaryText] = useState("");
  const [summaryError, setSummaryError] = useState<string | null>(null);
  const [summaryEntries, setSummaryEntries] = useState(0);
  const requestId = useRef(0);
  const entriesRef = useRef(0);
  // Arrow keys move between the row buttons; the search box is the way back.
  const rowRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const searchRef = useRef<HTMLInputElement>(null);
  const focusRow = (index: number) => {
    const clamped = Math.max(0, Math.min(index, entries.length - 1));
    rowRefs.current[clamped]?.focus();
  };
  useEffect(() => { entriesRef.current = entries.length; }, [entries.length]);
  // A review link can arrive while History is already open; the object changes
  // on every request, so the new filter applies without remounting the page.
  useEffect(() => {
    if (filter) setDelivery(filter.delivery ?? "all");
  }, [filter]);

  const loadPending = useCallback(async () => {
    try { setPending(await api.pendingList()); } catch { setPending([]); }
  }, []);
  const loadApps = useCallback(async () => {
    try { setApps(await api.historyApps()); } catch { setApps([]); }
  }, []);
  // Suggest vocabulary and a deterministic replacement from the cleanup's own
  // corrections for the open entry.
  useEffect(() => {
    if (!selected) {
      setSuggestions([]);
      setReplacementSuggestion(null);
      return;
    }
    let active = true;
    void api.historySuggestTerms(selected.id).then((terms) => {
      if (active) setSuggestions(terms);
    }).catch(() => {
      if (active) setSuggestions([]);
    });
    void api.historySuggestReplacement(selected.id).then((rule) => {
      if (active) setReplacementSuggestion(rule);
    }).catch(() => {
      if (active) setReplacementSuggestion(null);
    });
    return () => { active = false; };
  }, [selected]);

  // The list, the exports and "delete matched" all have to use the same
  // filter, so it is built in one place.
  const buildQuery = useCallback((offset: number): HistoryQuery => {
    const now = new Date();
    // Local midnight for a picked calendar day; an unparsable value means the
    // user has not finished typing, so that side stays unbounded.
    const dayStart = (value: string, dayOffset = 0) => {
      const [year, month, day] = value.split("-").map(Number);
      if (!year || !month || !day) return null;
      const date = new Date(year, month - 1, day + dayOffset);
      return Number.isNaN(date.getTime()) ? null : date.getTime();
    };
    const from = dateRange === "today"
      ? new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
      : dateRange === "week" ? now.getTime() - 7 * 24 * 60 * 60 * 1000
      : dateRange === "month" ? now.getTime() - 30 * 24 * 60 * 60 * 1000
      : dateRange === "custom" ? dayStart(customFrom)
      : null;
    // A custom range includes the whole "to" day, so tomorrow's local midnight
    // is exclusive (DST-safe across 23h/25h days).
    const to = dateRange === "custom"
      ? (customTo ? dayStart(customTo, 1) : null)
      : dateRange === "all" ? null : now.getTime();
    return {
      limit: PAGE_SIZE,
      offset,
      query: query.trim() || undefined,
      mode: mode === "all" ? null : mode,
      delivery: delivery === "all" ? null : delivery,
      app_name: appFilter === "all" ? null : appFilter,
      pinned: pinnedOnly ? true : null,
      from_ms: from,
      to_ms: to,
    };
  }, [appFilter, customFrom, customTo, dateRange, delivery, mode, pinnedOnly, query]);

  const load = useCallback(async (append = false) => {
    const id = ++requestId.current;
    append ? setLoadingMore(true) : setLoading(true);
    setError(null);
    const request = buildQuery(append ? entriesRef.current : 0);
    try {
      const page = await api.historyList(request);
      if (id !== requestId.current) return;
      setEntries((current) => append ? [...current, ...page.entries] : page.entries);
      setTotal(page.total);
      setLoaded(true);
    } catch (cause) {
      if (id === requestId.current) setError(String(cause));
    } finally {
      if (id === requestId.current) { setLoading(false); setLoadingMore(false); }
    }
  }, [buildQuery]);

  useEffect(() => {
    const timer = window.setTimeout(() => void load(), 250);
    return () => window.clearTimeout(timer);
  }, [load]);
  useEffect(() => { void loadPending(); }, [loadPending]);
  useEffect(() => { void loadApps(); }, [loadApps]);
  useEffect(() => {
    let active = true;
    let unsubscribe = () => {};
    void events.onPendingChanged(() => { if (active) void loadPending(); }).then((fn) => {
      if (active) unsubscribe = fn; else fn();
    });
    return () => { active = false; unsubscribe(); };
  }, [loadPending]);
  // A dictation finished while this page is open: show it without a reload.
  useEffect(() => {
    let active = true;
    let unsubscribe = () => {};
    void events.onSessionOutcome(() => { if (active) { void load(); void loadApps(); } }).then((fn) => {
      if (active) unsubscribe = fn; else fn();
    });
    return () => { active = false; unsubscribe(); };
  }, [load, loadApps]);

  // Action failures go to a toast; the inline banner is kept for load failures.
  const fail = (cause: unknown) => { notify.error(String(cause)); };
  const copy = async (text: string) => {
    try { await api.copyText(text); notify.success(t("common.copied")); } catch (cause) { fail(cause); }
  };
  const pin = async (entry: HistoryEntry) => {
    try {
      await api.historyPin(entry.id, !entry.pinned);
      setEntries((current) => current.map((item) => item.id === entry.id ? { ...item, pinned: !entry.pinned } : item));
      if (pinnedOnly) await load();
    } catch (cause) { fail(cause); }
  };
  // Pinning one row at a time is busywork when a search already isolates the
  // keepers; the whole match is protected from retention cleanup together.
  const pinMatched = async (pinned: boolean) => {
    try {
      const updated = await api.historyPinFiltered(buildQuery(0), pinned);
      notify.success(pinned ? t("history.pinnedMatched", { n: updated }) : t("history.unpinnedMatched", { n: updated }));
      await load();
    } catch (cause) { fail(cause); }
  };
  // A deletion is final once the toast is gone, so offer one step back for the
  // batch that was just removed.
  const undoDelete = async () => {
    try {
      const restored = await api.historyUndoDelete();
      // Nothing comes back when the batch was too large to keep for undo.
      if (restored > 0) notify.success(t("history.undoRestored", { n: restored }));
      else notify.error(t("history.undoUnavailable"));
      await load();
      await loadApps();
    } catch (cause) { fail(cause); }
  };
  const confirmDelete = async () => {
    if (!deleteTarget) return;
    try {
      if (deleteTarget === "all") {
        await api.historyDeleteAll();
        notify.success(t("history.deletedAll"), { action: { label: t("common.undo"), onClick: () => void undoDelete() } });
      } else if (deleteTarget === "filtered") {
        const deleted = await api.historyDeleteFiltered(buildQuery(0));
        notify.success(t("history.deletedMatched", { n: deleted }), { action: { label: t("common.undo"), onClick: () => void undoDelete() } });
      } else {
        await api.historyDelete(deleteTarget.id);
        notify.success(t("history.deletedOne"), { action: { label: t("common.undo"), onClick: () => void undoDelete() } });
      }
      setDeleteTarget(null);
      setSelected(null);
      await load();
    } catch (cause) { fail(cause); }
  };
  // The window steps aside so the text lands in the app the user came from;
  // the toast is only visible if that hand-off fails and focus stays here.
  const reinsert = async (entry: HistoryEntry) => {
    try {
      await api.historyReinsert(entry.id);
      notify.success(t("history.insertedAgain"));
    } catch (cause) { fail(cause); }
  };
  // Fixing a misheard word here also feeds "Insert again" and the next copy.
  // With automatic term learning on, the correction teaches the dictionary too.
  const updateText = async (entry: HistoryEntry, text: string) => {
    try {
      const updated = await api.historyUpdateText(entry.id, text);
      setSelected(updated.entry);
      setEntries((current) => current.map((item) => item.id === entry.id ? updated.entry : item));
      if (updated.learned.length > 0) notify.success(t("history.textSavedAndLearned", { terms: updated.learned.join(", ") }));
      else notify.success(t("history.textSaved"));
      return true;
    } catch (cause) { fail(cause); return false; }
  };
  // Reprocess keeps the entry: the result is a new row, so the user can
  // compare the two and delete whichever they do not need.
  const reprocess = async (entry: HistoryEntry, nextMode: Mode, targetLanguage?: string | null, tone?: string | null) => {
    try {
      const created = await api.historyReprocess(entry.id, nextMode, targetLanguage ?? null, tone ?? null);
      setSelected(created);
      await load();
      notify.success(t("history.reprocessed"));
    } catch (cause) { fail(cause); }
  };
  // Recognition is re-run on the entry's own WAV, so a better model can be
  // applied to an old take without speaking it again.
  const retranscribe = async (entry: HistoryEntry) => {
    try {
      const created = await api.historyRetranscribe(entry.id);
      if (!created) { notify.info(t("history.retranscribeUnavailable")); return; }
      setSelected(created);
      await load();
      notify.success(t("history.retranscribed"));
    } catch (cause) { fail(cause); }
  };
  // A saved voice memo or meeting clip goes through the same ASR + cleanup
  // pipeline and lands in history; nothing is typed into another app.
  const transcribeFile = async () => {
    setTranscribing(true);
    try {
      const created = await api.transcribeAudioFile();
      if (created) {
        setSelected(created);
        await load();
        notify.success(t("history.transcribed"));
      }
    } catch (cause) { fail(cause); } finally { setTranscribing(false); }
  };
  // The AI reads whatever the filters select and writes a summary; nothing is
  // stored, so the result can be read, copied and discarded.
  const summaryRequestId = useRef(0);
  const summarize = async () => {
    const id = ++summaryRequestId.current;
    setSummaryOpen(true);
    setSummarizing(true);
    setSummaryError(null);
    setSummaryText("");
    setSummaryEntries(total);
    try {
      const result = await api.historySummarize(buildQuery(0));
      if (id !== summaryRequestId.current) return;
      setSummaryText(result.text);
      setSummaryEntries(result.entries);
    } catch (cause) {
      if (id === summaryRequestId.current) setSummaryError(String(cause));
    } finally {
      if (id === summaryRequestId.current) setSummarizing(false);
    }
  };
  const insertSummary = async () => {
    try {
      await api.insertGeneratedText(summaryText);
      setSummaryOpen(false);
      notify.success(t("history.summaryInserted"));
    } catch (cause) {
      setSummaryError(String(cause));
    }
  };
  const addDictionary = async () => {
    if (!dictionaryTerm.trim()) return;
    try { await api.dictionaryAdd(dictionaryTerm.trim()); setDictionaryOpen(false); setDictionaryTerm(""); } catch (cause) { fail(cause); }
  };
  // The text of a good dictation often becomes boilerplate; a snippet makes it
  // reusable by voice without touching Settings.
  const saveSnippet = async () => {
    if (!selected || !snippetCue.trim()) return;
    try {
      await api.historyAddSnippet(selected.id, snippetCue.trim());
      setSnippetOpen(false);
      setSnippetCue("");
      notify.success(t("history.snippetSaved"));
    } catch (cause) { fail(cause); }
  };
  const learnTerm = async (term: string) => {
    if (!selected) return;
    try {
      await api.historyAddToDictionary(selected.id, term);
      setSuggestions((current) => current.filter((value) => value !== term));
      notify.success(t("history.termAdded"));
    } catch (cause) { fail(cause); }
  };
  // Save through the normal settings command so validation and the
  // settings:changed event happen exactly once.
  const addReplacement = async (rule: Replacement) => {
    try {
      const settings = await api.getSettings();
      const existing = settings.dictation.replacements ?? [];
      if (!existing.some((item) => item.from.trim().toLowerCase() === rule.from.trim().toLowerCase())) {
        await api.setSettings({ ...settings, dictation: { ...settings.dictation, replacements: [...existing, rule] } });
      }
      setReplacementSuggestion(null);
      notify.success(t("history.replacementAdded"));
    } catch (cause) { fail(cause); }
  };
  const retryPending = async (record: PendingRecord) => {
    if (retrying.has(record.id)) return;
    setRetrying((current) => new Set(current).add(record.id));
    try {
      const result = await api.pendingRetry(record.id);
      // An app kept out of history leaves the text on this list instead.
      notify.success(t(result.stage === "needs_delivery" ? "history.pendingRetriedKept" : "history.pendingRetried"));
      // The recovered text is a new history entry, not just a removed row.
      await load();
    } catch (cause) {
      fail(cause);
    } finally {
      setRetrying((current) => { const next = new Set(current); next.delete(record.id); return next; });
      await loadPending();
    }
  };
  // A result that could not be delivered can be typed by hand instead of being
  // retried; the row leaves the list only once the insertion succeeded.
  const insertPending = async (record: PendingRecord) => {
    if (retrying.has(record.id)) return;
    setRetrying((current) => new Set(current).add(record.id));
    try {
      await api.pendingInsert(record.id);
      notify.success(t("history.insertedAgain"));
      await load();
    } catch (cause) {
      fail(cause);
    } finally {
      setRetrying((current) => { const next = new Set(current); next.delete(record.id); return next; });
      await loadPending();
    }
  };
  // After an outage several recordings can be waiting at once; retrying them
  // one by one is busywork. Sequential on purpose: each retry hits the same
  // providers and the queue stays small.
  const retryAllPending = async () => {
    if (retryingAll) return;
    const retryable = pending.filter((record) => record.has_audio || (record.final_text || record.raw_text) !== "");
    if (retryable.length === 0) return;
    setRetryingAll(true);
    let failed = 0;
    for (const record of retryable) {
      try {
        await api.pendingRetry(record.id);
      } catch {
        failed += 1;
      }
    }
    setRetryingAll(false);
    await load();
    await loadPending();
    if (failed > 0) {
      notify.error(t("history.pendingRetryAllFailed", { n: failed }));
    } else {
      notify.success(t("history.pendingRetryAllDone"));
    }
  };
  // Dictionary entries are words, not whole sentences: offer the text the user
  // highlighted in the details sheet, otherwise start empty.
  const openDictionary = () => {
    setDictionaryTerm(window.getSelection()?.toString().trim().slice(0, 80) ?? "");
    setDictionaryOpen(true);
  };
  const exportAudio = async (id: string) => {
    try { if (await api.historyExportAudio(id)) notify.success(t("history.audioExported")); } catch (cause) { fail(cause); }
  };
  // Listening to a take is often the last step: keep the text, drop the file.
  const deleteAudio = async (entry: HistoryEntry) => {
    try {
      await api.historyDeleteAudio(entry.id);
      setEntries((list) => list.map((item) => item.id === entry.id ? { ...item, audio_path: null } : item));
      setSelected((current) => current && current.id === entry.id ? { ...current, audio_path: null } : current);
    } catch (cause) { fail(cause); }
  };
  // Export what the page currently shows: with filters active only the
  // matching entries are written, otherwise every stored entry.
  const collectAllEntries = async () => {
    const all: HistoryEntry[] = [];
    for (let offset = 0; ; offset += 200) {
      const page = await api.historyList({ ...buildQuery(offset), limit: 200, newest_first: true });
      all.push(...page.entries);
      if (page.entries.length === 0 || all.length >= page.total) break;
    }
    return all;
  };
  const exportAll = async () => {
    if (exporting) return;
    setExporting(true);
    try {
      const all = await collectAllEntries();
      const markdown = buildHistoryMarkdown(all, { locale, modeLabel: (value) => modeLabel(value, t) });
      if (await api.exportHistory(markdown)) notify.success(t("history.exported"));
    } catch (cause) {
      fail(cause);
    } finally {
      setExporting(false);
    }
  };
  const exportCsv = async () => {
    if (exporting) return;
    setExporting(true);
    try {
      const all = await collectAllEntries();
      const csv = buildHistoryCsv(all, { modeLabel: (value) => modeLabel(value, t) });
      if (await api.exportHistoryCsv(csv)) notify.success(t("history.exported"));
    } catch (cause) {
      fail(cause);
    } finally {
      setExporting(false);
    }
  };
  // The takes the filters match as one clipboard blob: pasting a week of
  // dictations into a document should not require an exported file.
  const copyMatched = async () => {
    if (exporting) return;
    setExporting(true);
    try {
      const all = await collectAllEntries();
      const texts = all
        .map((entry) => entry.final_text || entry.raw_text)
        .filter((value) => value.trim() !== "");
      if (texts.length === 0) return;
      await api.copyText(texts.join("\n\n"));
      notify.success(t("history.copiedEntries", { n: texts.length }));
    } catch (cause) {
      fail(cause);
    } finally {
      setExporting(false);
    }
  };
  const exportBackup = async () => {
    if (exporting) return;
    setExporting(true);
    try { if (await api.exportHistoryBackup()) notify.success(t("history.backupSaved")); } catch (cause) { fail(cause); } finally { setExporting(false); }
  };
  // A restore merges into the current history, so the list has to be reloaded
  // and the app picker refreshed; nothing is deleted or overwritten.
  const restoreBackup = async () => {
    if (restoring) return;
    setRestoring(true);
    try {
      const summary = await api.importHistoryBackup();
      if (summary) {
        const extras = summary.snippets + summary.replacements;
        notify.success(summary.terms > 0 || extras > 0
          ? t("history.restoredWithPersonalization", {
              imported: summary.imported, skipped: summary.skipped, terms: summary.terms,
              snippets: summary.snippets, replacements: summary.replacements,
            })
          : t("history.restored", { imported: summary.imported, skipped: summary.skipped }));
        await load();
        await loadApps();
        await loadPending();
      }
    } catch (cause) { fail(cause); } finally { setRestoring(false); }
  };
  const discardPending = async () => {
    if (!discardTarget) return;
    try { await api.pendingDiscard(discardTarget.id); setDiscardTarget(null); await loadPending(); } catch (cause) { fail(cause); }
  };
  const clearFilters = () => { setQuery(""); setMode("all"); setDelivery("all"); setAppFilter("all"); setPinnedOnly(false); setDateRange("all"); setCustomFrom(""); setCustomTo(""); };
  const filtered = query.trim() !== "" || mode !== "all" || delivery !== "all" || appFilter !== "all" || pinnedOnly || dateRange !== "all";

  return (
    <>
      <PageHeader
        title={t("history.title")}
        description={t("history.subtitle")}
        actions={<div className="flex flex-wrap gap-2">
          {total > 0 && <Button type="button" variant="outline" size="sm" onClick={() => void summarize()} disabled={summarizing}>
            {summarizing ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Sparkles className="size-4" aria-hidden="true" />}{t("history.summarize", { n: total })}
          </Button>}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button type="button" variant="outline" size="sm" disabled={exporting || total === 0}>
                {exporting ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Download className="size-4" aria-hidden="true" />}{t("history.export")}
                <ChevronDown className="size-3.5" aria-hidden="true" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {filtered && <DropdownMenuLabel className="max-w-64 text-xs font-normal text-muted-foreground">{t("history.exportFilteredHint", { n: total })}</DropdownMenuLabel>}
              <DropdownMenuItem disabled={total === 0} onSelect={() => void exportAll()}>{t("history.exportMarkdown")}</DropdownMenuItem>
              <DropdownMenuItem disabled={total === 0} onSelect={() => void exportCsv()}>{t("history.exportCsv")}</DropdownMenuItem>
              <DropdownMenuItem disabled={total === 0} onSelect={() => void copyMatched()}>{t("history.copyEntries", { n: total })}</DropdownMenuItem>
              <DropdownMenuItem disabled={total === 0} onSelect={() => void exportBackup()}>{t("history.exportBackup")}</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          <Button type="button" variant="outline" size="sm" onClick={() => void transcribeFile()} disabled={transcribing} title={t("history.transcribeFileHint")}>
            {transcribing ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <FileAudio className="size-4" aria-hidden="true" />}{t("history.transcribeFile")}
          </Button>
          <Button type="button" variant="outline" size="sm" onClick={() => void restoreBackup()} disabled={restoring}>
            {restoring ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Upload className="size-4" aria-hidden="true" />}{t("history.restore")}
          </Button>
          {filtered && total > 0 && <Button type="button" variant="outline" size="sm" onClick={() => void pinMatched(!pinnedOnly)} title={pinnedOnly ? undefined : t("history.pinMatchedHint")}>
            <Pin className="size-4" aria-hidden="true" />{pinnedOnly ? t("history.unpinMatched", { n: total }) : t("history.pinMatched", { n: total })}
          </Button>}
          {filtered && total > 0 && <Button type="button" variant="outline" size="sm" onClick={() => setDeleteTarget("filtered")}><Trash2 className="size-4" aria-hidden="true" />{t("history.deleteMatched", { n: total })}</Button>}
          {entries.length > 0 && <Button type="button" variant="outline" size="sm" onClick={() => setDeleteTarget("all")}><Trash2 className="size-4" aria-hidden="true" />{t("history.deleteAll")}</Button>}
        </div>}
      />

      <div className="rounded-lg border border-border bg-card p-4">
        <div className="flex flex-col gap-3 xl:flex-row xl:items-center">
          <div className="relative min-w-0 flex-1">
            <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
            <Input ref={searchRef} value={query} onChange={(event) => setQuery(event.target.value)} onKeyDown={(event) => {
              // Down from the search box enters the list, like a command palette.
              if (event.key === "ArrowDown" && entries.length > 0) {
                event.preventDefault();
                focusRow(0);
              }
            }} placeholder={t("history.searchPlaceholder")} className="pl-9" aria-label={t("history.searchPlaceholder")} />
          </div>
          <div className="grid grid-cols-2 gap-2 sm:flex">
            <FilterSelect value={mode} onChange={(value) => setMode(value as typeof mode)} label={t("history.filter.all")} options={[
              ["all", t("history.filter.all")], ["dictate", t("home.mode.dictate")], ["translate", t("home.mode.translate")], ["edit_selection", t("home.mode.edit_selection")], ["ask", t("home.mode.ask")], ["notes", t("home.mode.notes")],
            ]} />
            <FilterSelect value={delivery} onChange={(value) => setDelivery(value as typeof delivery)} label={t("history.filter.delivery")} options={[
              ["all", t("history.filter.delivery")], ["inserted", t("history.delivery.inserted")], ["copied", t("history.delivery.copied")], ["needs_review", t("history.delivery.needs_review")], ["failed", t("history.delivery.failed")],
            ]} />
            <FilterSelect value={dateRange} onChange={(value) => setDateRange(value as typeof dateRange)} label={t("history.filter.date")} options={[
              ["all", t("history.filter.date")], ["today", t("history.filter.today")], ["week", t("history.filter.week")],
              ["month", t("history.filter.month")], ["custom", t("history.filter.custom")],
            ]} />
            {apps.length > 0 && <FilterSelect value={appFilter} onChange={setAppFilter} label={t("history.filter.app")} options={[
              ["all", t("history.filter.app")], ...apps.map((app) => [app, app] as [string, string]),
            ]} />}
            <Button type="button" variant={pinnedOnly ? "secondary" : "outline"} size="sm" className="col-span-2 sm:col-span-1" onClick={() => setPinnedOnly((value) => !value)} aria-pressed={pinnedOnly}>
              <Pin className="size-4" aria-hidden="true" />{t("history.filter.pinned")}
            </Button>
          </div>
        </div>
        {dateRange === "custom" && (
          <div className="mt-3 flex flex-wrap items-end gap-3">
            <label className="flex items-center gap-2 text-xs text-muted-foreground">
              {t("history.filter.from")}
              <Input type="date" value={customFrom} max={customTo || undefined} onChange={(event) => setCustomFrom(event.target.value)} className="h-9 w-40" aria-label={t("history.filter.fromDate")} />
            </label>
            <label className="flex items-center gap-2 text-xs text-muted-foreground">
              {t("history.filter.to")}
              <Input type="date" value={customTo} min={customFrom || undefined} onChange={(event) => setCustomTo(event.target.value)} className="h-9 w-40" aria-label={t("history.filter.toDate")} />
            </label>
            {(customFrom || customTo) && (
              <Button type="button" variant="ghost" size="sm" onClick={() => { setCustomFrom(""); setCustomTo(""); }}>
                <X className="size-3.5" aria-hidden="true" />{t("history.filter.clearDates")}
              </Button>
            )}
          </div>
        )}
        <div className="mt-3 flex min-h-8 items-center justify-between gap-3 text-xs text-muted-foreground">
          <span aria-live="polite">{loaded ? (total === 1 ? t("history.count.one") : t("history.count.other", { n: total })) : ""}</span>
          {filtered && <Button type="button" variant="link" size="sm" onClick={clearFilters}><X className="size-3.5" aria-hidden="true" />{t("common.clearFilters")}</Button>}
        </div>
      </div>

      {error && <p className="mt-4 rounded-md border border-destructive/25 bg-destructive/10 p-3 text-sm text-destructive" role="alert">{error}</p>}

      {pending.length > 0 && (
        <section className="mt-6">
          <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-sm font-semibold">{t("history.pendingTitle")}</h2>
            {pending.filter((record) => record.has_audio || (record.final_text || record.raw_text) !== "").length > 1 && (
              <Button type="button" variant="outline" size="sm" onClick={() => void retryAllPending()} disabled={retryingAll}>
                {retryingAll ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <RotateCcw className="size-4" aria-hidden="true" />}{t("history.pendingRetryAll")}
              </Button>
            )}
          </div>
          <div className="flex flex-col gap-2">
            {pending.map((record) => {
              const text = record.final_text || record.raw_text;
              // Without audio or a transcript there is nothing to retry.
              const retryable = record.has_audio || text !== "";
              const busy = retrying.has(record.id);
              return (
                <div key={record.id} className="flex flex-wrap items-center gap-3 rounded-lg border border-warning/25 bg-warning/10 p-3">
                  <TriangleAlert className="size-4 shrink-0 text-warning" aria-hidden="true" />
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-sm font-medium">{text || t("history.notInserted")}</p>
                    <p className="mt-0.5 text-xs text-muted-foreground">{formatWhen(record.created_at_ms, locale)} · {t("history.pendingStage", { stage: stageLabel(record.stage, t) })}</p>
                    {!retryable
                      ? <p className="mt-1 text-xs text-warning">{t("history.pendingNoAudio")}</p>
                      // The backend stores the bare stage name ("interrupted")
                      // when there is no real error; the stage is shown already.
                      : record.error && record.error !== record.stage && <p className="mt-1 line-clamp-2 break-words text-xs text-warning">{localizeMessage(record.error, locale, t)}</p>}
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    <Button type="button" variant="outline" size="sm" disabled={!retryable || busy} onClick={() => void retryPending(record)}>{busy ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <RotateCcw className="size-4" aria-hidden="true" />}{t("history.pendingRetry")}</Button>
                    <Button type="button" variant="ghost" size="sm" disabled={text === "" || busy} onClick={() => void insertPending(record)} title={t("history.pendingInsertHint")}><TextCursorInput className="size-4" aria-hidden="true" />{t("history.pendingInsert")}</Button>
                    <Button type="button" variant="ghost" size="sm" disabled={text === ""} onClick={() => void copy(text)}><Copy className="size-4" aria-hidden="true" />{t("history.pendingCopy")}</Button>
                    <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={() => setDiscardTarget(record)}><Trash2 className="size-4" aria-hidden="true" />{t("history.pendingDiscard")}</Button>
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      )}

      <div className="mt-6">
        {loading ? (
          <div className="flex items-center justify-center gap-2 py-12 text-sm text-muted-foreground" role="status"><LoaderCircle className="size-4 animate-spin" aria-hidden="true" />{t("history.loading")}</div>
        ) : entries.length === 0 ? (
          filtered
            ? <EmptyState icon={Search} title={t("history.emptyFiltered")} description={t("history.emptyFilteredHint")} action={<Button type="button" variant="outline" size="sm" onClick={clearFilters}>{t("common.clearFilters")}</Button>} />
            : <EmptyState icon={HistoryIcon} title={t("history.emptyTitle")} description={t("history.empty", { hotkey: localizeHotkey(locale, hotkey) })} />
        ) : (
          <ul className="flex flex-col gap-2" aria-label={t("history.title")}>
            {entries.map((entry, index) => (
              <li key={entry.id} className={cn("rounded-lg border bg-card p-4 transition-colors hover:border-input", entry.pinned ? "border-primary/30" : "border-border")}>
                <Button
                  type="button"
                  variant="ghost"
                  data-history-row={index}
                  ref={(node) => { rowRefs.current[index] = node; }}
                  onKeyDown={(event) => {
                    if (event.key === "ArrowDown") { event.preventDefault(); focusRow(index + 1); }
                    else if (event.key === "ArrowUp") { event.preventDefault(); if (index === 0) searchRef.current?.focus(); else focusRow(index - 1); }
                    else if (event.key === "Home") { event.preventDefault(); focusRow(0); }
                    else if (event.key === "End") { event.preventDefault(); focusRow(entries.length - 1); }
                    else if (event.key === "Escape") { event.preventDefault(); searchRef.current?.focus(); }
                  }}
                  onClick={() => setSelected(entry)}
                  className="block h-auto w-full whitespace-normal rounded-none p-0 text-left font-normal hover:bg-transparent"
                >
                  <p className="line-clamp-3 whitespace-pre-wrap text-sm leading-relaxed text-secondary-foreground"><HighlightedText text={entry.final_text || entry.raw_text} query={query} /></p>
                </Button>
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  <Badge variant="secondary">{modeLabel(entry.mode, t)}</Badge>
                  <span className="text-xs text-muted-foreground">{formatWhen(entry.created_at_ms, locale)}{entry.app_name ? ` · ${entry.app_name}` : ""}</span>
                  <DeliveryBadge entry={entry} t={t} />
                  <div className="ml-auto flex items-center gap-0.5">
                    <Button type="button" variant="ghost" size="sm" onClick={() => void copy(entry.final_text || entry.raw_text)}><Copy className="size-4" aria-hidden="true" />{t("history.copy")}</Button>
                    <Button type="button" variant="ghost" size="icon" className={cn("size-8", entry.pinned && "text-primary")} onClick={() => void pin(entry)} aria-pressed={entry.pinned} aria-label={t(entry.pinned ? "history.unpin" : "history.pin")} title={t(entry.pinned ? "history.unpin" : "history.pin")}><Pin className={cn("size-4", entry.pinned && "fill-current")} aria-hidden="true" /></Button>
                    <Button type="button" variant="ghost" size="icon" className="size-8" onClick={() => setSelected(entry)} aria-label={t("common.details")} title={t("common.details")}><ChevronRight className="size-4" aria-hidden="true" /></Button>
                  </div>
                </div>
              </li>
            ))}
          </ul>
        )}
        {!loading && entries.length < total && <div className="mt-4 flex justify-center"><Button type="button" variant="outline" onClick={() => void load(true)} disabled={loadingMore}>{loadingMore && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}{t("history.loadMore")}</Button></div>}
      </div>

      <HistoryDetailSheet
        entry={selected}
        locale={locale}
        t={t}
        onClose={() => setSelected(null)}
        onCopy={(text) => void copy(text)}
        onDelete={(entry) => setDeleteTarget(entry)}
        onReinsert={(entry) => void reinsert(entry)}
        onUpdateText={updateText}
        onReprocess={reprocess}
        onRetranscribe={retranscribe}
        defaultTarget={defaultTarget}
        onExportAudio={(id) => void exportAudio(id)}
        onDeleteAudio={(entry) => void deleteAudio(entry)}
        onAddDictionary={openDictionary}
        onSaveSnippet={() => { setSnippetCue(""); setSnippetOpen(true); }}
        suggestions={suggestions}
        onLearnTerm={(term) => void learnTerm(term)}
        replacement={replacementSuggestion}
        onAddReplacement={(rule) => void addReplacement(rule)}
      />

      <Dialog open={summaryOpen} onOpenChange={(open) => { if (!open) setSummaryOpen(false); }}>
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>{t("history.summaryTitle")}</DialogTitle>
            <DialogDescription>{t("history.summaryHint", { n: summaryEntries })}</DialogDescription>
          </DialogHeader>
          {summarizing ? (
            <div className="flex items-center gap-2 py-6 text-sm text-muted-foreground" role="status"><LoaderCircle className="size-4 animate-spin" aria-hidden="true" />{t("history.summaryRunning")}</div>
          ) : summaryError ? (
            <p className="rounded-md border border-destructive/25 bg-destructive/10 p-3 text-sm text-destructive" role="alert">{summaryError}</p>
          ) : (
            <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-words rounded-md border border-border bg-background p-3 text-sm leading-relaxed">{summaryText}</pre>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setSummaryOpen(false)}>{t("common.close")}</Button>
            {!summarizing && summaryText !== "" && <Button type="button" variant="outline" onClick={() => void insertSummary()}><TextCursorInput className="size-4" aria-hidden="true" />{t("history.summaryInsert")}</Button>}
            {!summarizing && summaryText !== "" && <Button type="button" onClick={() => void copy(summaryText)}><Copy className="size-4" aria-hidden="true" />{t("history.summaryCopy")}</Button>}
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <AlertDialog open={deleteTarget !== null} onOpenChange={(open) => !open && setDeleteTarget(null)}>
        <AlertDialogContent>
          <AlertDialogHeader><AlertDialogTitle>{t("common.delete")}</AlertDialogTitle><AlertDialogDescription>{deleteTarget === "all" ? t("history.deleteAllConfirm") : deleteTarget === "filtered" ? t("history.deleteMatchedConfirm", { n: total }) : t("history.deleteConfirm")}</AlertDialogDescription></AlertDialogHeader>
          <AlertDialogFooter><AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel><AlertDialogAction onClick={() => void confirmDelete()} className="bg-destructive text-destructive-foreground hover:bg-destructive/90">{t("common.delete")}</AlertDialogAction></AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <AlertDialog open={discardTarget !== null} onOpenChange={(open) => !open && setDiscardTarget(null)}>
        <AlertDialogContent>
          <AlertDialogHeader><AlertDialogTitle>{t("history.pendingDiscard")}</AlertDialogTitle><AlertDialogDescription>{t("history.deleteConfirm")}</AlertDialogDescription></AlertDialogHeader>
          <AlertDialogFooter><AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel><AlertDialogAction onClick={() => void discardPending()} className="bg-destructive text-destructive-foreground hover:bg-destructive/90">{t("common.discard")}</AlertDialogAction></AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <Dialog open={snippetOpen} onOpenChange={setSnippetOpen}>
        <DialogContent>
          <DialogHeader><DialogTitle>{t("history.saveAsSnippet")}</DialogTitle><DialogDescription>{t("history.snippetDialogHint")}</DialogDescription></DialogHeader>
          <Input value={snippetCue} onChange={(event) => setSnippetCue(event.target.value)} placeholder={t("settings.snippetCue")} aria-label={t("settings.snippetCue")} />
          <DialogFooter><Button type="button" variant="outline" onClick={() => setSnippetOpen(false)}>{t("common.cancel")}</Button><Button type="button" onClick={() => void saveSnippet()} disabled={!snippetCue.trim()}><BookmarkPlus className="size-4" aria-hidden="true" />{t("common.save")}</Button></DialogFooter>
        </DialogContent>
      </Dialog>
      <Dialog open={dictionaryOpen} onOpenChange={setDictionaryOpen}>
        <DialogContent>
          <DialogHeader><DialogTitle>{t("history.addDictionary")}</DialogTitle><DialogDescription>{t("settings.dictionaryHint")}</DialogDescription></DialogHeader>
          <Input value={dictionaryTerm} onChange={(event) => setDictionaryTerm(event.target.value)} placeholder={t("settings.dictionaryPlaceholder")} />
          <DialogFooter><Button type="button" variant="outline" onClick={() => setDictionaryOpen(false)}>{t("common.cancel")}</Button><Button type="button" onClick={() => void addDictionary()} disabled={!dictionaryTerm.trim()}><BookPlus className="size-4" aria-hidden="true" />{t("common.add")}</Button></DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

function HistoryDetailSheet({ entry, locale, t, onClose, onCopy, onDelete, onReinsert, onUpdateText, onReprocess, onRetranscribe, defaultTarget, onExportAudio, onDeleteAudio, onAddDictionary, onSaveSnippet, suggestions, onLearnTerm, replacement, onAddReplacement }: {
  entry: HistoryEntry | null;
  locale: Locale;
  t: TFunc;
  onClose: () => void;
  onCopy: (text: string) => void;
  onDelete: (entry: HistoryEntry) => void;
  onReinsert: (entry: HistoryEntry) => void;
  onUpdateText: (entry: HistoryEntry, text: string) => Promise<boolean>;
  onReprocess: (entry: HistoryEntry, mode: Mode, targetLanguage?: string | null, tone?: string | null) => Promise<void>;
  onRetranscribe: (entry: HistoryEntry) => Promise<void>;
  defaultTarget?: string;
  onExportAudio: (id: string) => void;
  onDeleteAudio: (entry: HistoryEntry) => void;
  onAddDictionary: () => void;
  onSaveSnippet: () => void;
  suggestions: string[];
  onLearnTerm: (term: string) => void;
  replacement: Replacement | null;
  onAddReplacement: (rule: Replacement) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const [reprocessing, setReprocessing] = useState(false);
  const [translateOpen, setTranslateOpen] = useState(false);
  const [toneOpen, setToneOpen] = useState(false);
  const [translateTarget, setTranslateTarget] = useState("English");
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [audioLoading, setAudioLoading] = useState(false);
  const [audioError, setAudioError] = useState<string | null>(null);
  // The retained WAV lives outside the webview, so the backend hands it over
  // base64 and it becomes a blob URL for the native player. Unloaded again
  // when the sheet switches entries, so a long history does not pile up.
  useEffect(() => {
    setAudioUrl(null);
    setAudioError(null);
    setAudioLoading(false);
    const id = entry?.id;
    if (!id || !entry?.audio_path) return;
    let cancelled = false;
    let url: string | null = null;
    setAudioLoading(true);
    void (async () => {
      try {
        const encoded = await api.historyAudioPlayback(id);
        if (cancelled) return;
        if (!encoded) return;
        const bytes = Uint8Array.from(atob(encoded), (char) => char.charCodeAt(0));
        url = URL.createObjectURL(new Blob([bytes], { type: "audio/wav" }));
        setAudioUrl(url);
      } catch (cause) {
        if (!cancelled) setAudioError(String(cause));
      } finally {
        if (!cancelled) setAudioLoading(false);
      }
    })();
    return () => {
      cancelled = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [entry?.id, entry?.audio_path]);
  // Word-level diff so the sheet can show what AI cleanup changed.
  const diff = useMemo(
    () => entry && entry.raw_text && entry.raw_text !== entry.final_text
      ? diffWords(entry.raw_text, entry.final_text)
      : null,
    [entry?.id, entry?.raw_text, entry?.final_text],
  );
  useEffect(() => {
    setEditing(false);
    setDraft("");
    setSaving(false);
    setTranslateOpen(false);
    setToneOpen(false);
    setReprocessing(false);
    setTranslateTarget(entry?.target_language || defaultTarget || "English");
  }, [entry?.id, entry?.target_language, defaultTarget]);
  const startEditing = () => {
    if (!entry) return;
    setDraft(entry.final_text || entry.raw_text);
    setEditing(true);
  };
  const entryMode: Mode = entry?.mode === "translate" || entry?.mode === "ask" || entry?.mode === "notes" ? entry.mode : "dictate";
  const runReprocess = async (mode: Mode, targetLanguage?: string | null, tone?: string | null) => {
    if (!entry || reprocessing) return;
    setReprocessing(true);
    try {
      await onReprocess(entry, mode, targetLanguage, tone);
      setTranslateOpen(false);
      setToneOpen(false);
    } finally {
      setReprocessing(false);
    }
  };
  const runRetranscribe = async () => {
    if (!entry || reprocessing) return;
    setReprocessing(true);
    try {
      await onRetranscribe(entry);
    } finally {
      setReprocessing(false);
    }
  };
  const saveText = async () => {
    if (!entry) return;
    setSaving(true);
    const ok = await onUpdateText(entry, draft.trim());
    setSaving(false);
    if (ok) setEditing(false);
  };
  return (
    <Sheet open={entry !== null} onOpenChange={(open) => !open && onClose()}>
      <SheetContent className="w-full overflow-y-auto sm:max-w-lg">
        {entry && <SheetHeader><SheetTitle>{t("common.details")}</SheetTitle><SheetDescription>{new Date(entry.created_at_ms).toLocaleString(locale)} · {modeLabel(entry.mode, t)}{entry.app_name ? ` · ${entry.app_name}` : ""}</SheetDescription></SheetHeader>}
        {entry && <div className="mt-6 space-y-5">
          <section>
            <div className="mb-2 flex items-center justify-between gap-2">
              <h3 className="text-xs font-medium text-muted-foreground">{t("history.final")}</h3>
              {!editing && <Button type="button" variant="ghost" size="sm" className="h-7 px-2 text-xs" onClick={startEditing}><PencilLine className="size-3.5" aria-hidden="true" />{t("history.editText")}</Button>}
            </div>
            {editing ? (
              <div>
                <Textarea value={draft} onChange={(event) => setDraft(event.target.value)} rows={6} aria-label={t("history.editText")} />
                <div className="mt-2 flex justify-end gap-2">
                  <Button type="button" variant="outline" size="sm" onClick={() => setEditing(false)} disabled={saving}>{t("common.cancel")}</Button>
                  <Button type="button" size="sm" onClick={() => void saveText()} disabled={saving || !draft.trim() || draft.trim() === (entry.final_text || entry.raw_text).trim()}>{saving && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}{t("history.saveText")}</Button>
                </div>
              </div>
            ) : (
              <p className="whitespace-pre-wrap rounded-md border border-border bg-muted/40 p-3 text-sm leading-relaxed text-secondary-foreground">
                {diff ? <DiffText parts={diff.after} tone="added" /> : entry.final_text || entry.raw_text}
              </p>
            )}
          </section>
          {entry.raw_text && entry.raw_text !== entry.final_text && (
            <section>
              <h3 className="mb-2 text-xs font-medium text-muted-foreground">{t("history.raw")}</h3>
              <p className="whitespace-pre-wrap rounded-md border border-border bg-muted/40 p-3 text-sm leading-relaxed text-secondary-foreground">
                {diff ? <DiffText parts={diff.before} tone="removed" /> : entry.raw_text}
              </p>
              {diff && <p className="mt-1.5 text-xs text-muted-foreground">{t("history.diffHint")}</p>}
            </section>
          )}
          <dl className="grid grid-cols-2 gap-3 text-sm">
            <div><dt className="text-xs text-muted-foreground">{t("history.words")}</dt><dd>{countWords(entry.final_text || entry.raw_text)}</dd></div>
            <div><dt className="text-xs text-muted-foreground">ASR</dt><dd>{entry.asr_ms == null ? "—" : `${entry.asr_ms} ms`}</dd></div>
            <div><dt className="text-xs text-muted-foreground">LLM</dt><dd>{entry.cleanup_ms == null ? "—" : `${entry.cleanup_ms} ms`}</dd></div>
            <div><dt className="text-xs text-muted-foreground">{t("history.filter.delivery")}</dt><dd><DeliveryBadge entry={entry} t={t} /></dd></div>
            <div><dt className="text-xs text-muted-foreground">{t("home.translateTarget")}</dt><dd>{entry.target_language || "—"}</dd></div>
          </dl>
          {entry.warnings && entry.warnings.length > 0 && <div className="whitespace-pre-line rounded-md border border-warning/25 bg-warning/10 p-3 text-sm text-warning">{entry.warnings.map((warning) => localizeMessage(warning, locale, t)).join("\n")}</div>}
          {entry.audio_path && (
            <section>
              <h3 className="mb-2 text-xs font-medium text-muted-foreground">{t("history.playAudio")}</h3>
              {audioLoading && <p className="flex items-center gap-2 text-xs text-muted-foreground"><LoaderCircle className="size-3.5 animate-spin" aria-hidden="true" />{t("history.audioLoading")}</p>}
              {audioError && <p className="text-xs leading-relaxed text-warning">{audioError}</p>}
              {audioUrl && <audio controls src={audioUrl} className="w-full" aria-label={t("history.playAudio")} />}
            </section>
          )}
          {(suggestions.length > 0 || replacement) && (
            <section className="rounded-md border border-border bg-muted/40 p-3">
              <h3 className="text-xs font-medium text-muted-foreground">{t("history.suggestedTerms")}</h3>
              <p className="mt-1 text-xs leading-relaxed text-muted-foreground">{t("history.suggestedTermsHint")}</p>
              <div className="mt-2 flex flex-wrap gap-2">
                {suggestions.map((term) => (
                  <Button key={term} type="button" variant="outline" size="sm" onClick={() => onLearnTerm(term)}>
                    <BookPlus className="size-3.5" aria-hidden="true" />{term}
                  </Button>
                ))}
                {replacement && (
                  <Button type="button" variant="outline" size="sm" onClick={() => onAddReplacement(replacement)}>
                    <Replace className="size-3.5" aria-hidden="true" />{t("history.alwaysReplace", { from: replacement.from, to: replacement.to })}
                  </Button>
                )}
              </div>
            </section>
          )}
          <div className="flex flex-wrap gap-2 border-t border-border pt-4">
            <Button type="button" variant="outline" size="sm" onClick={() => onCopy(entry.final_text || entry.raw_text)}><Copy className="size-4" aria-hidden="true" />{t("history.copy")}</Button>
            {entry.raw_text && entry.raw_text !== entry.final_text && <Button type="button" variant="outline" size="sm" onClick={() => onCopy(entry.raw_text)}><Copy className="size-4" aria-hidden="true" />{t("history.copyOriginal")}</Button>}
            <Button type="button" variant="outline" size="sm" title={t("history.insertAgainHint")} onClick={() => onReinsert(entry)}><TextCursorInput className="size-4" aria-hidden="true" />{t("history.insertAgain")}</Button>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="outline" size="sm" disabled={reprocessing || entry.mode === "edit_selection"} title={entry.mode === "edit_selection" ? t("history.reprocessNoSelection") : undefined}>
                  {reprocessing ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <RotateCcw className="size-4" aria-hidden="true" />}
                  {t("history.reprocess")}
                  <ChevronDown className="size-3.5 opacity-60" aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start" className="w-56">
                <DropdownMenuItem disabled={reprocessing || entry.mode === "edit_selection"} onSelect={() => void runReprocess(entryMode, entry.target_language)}>
                  <RotateCcw aria-hidden="true" />{t("history.reprocessSame")}
                </DropdownMenuItem>
                <DropdownMenuItem disabled={reprocessing} onSelect={() => void runReprocess("notes", null)}>
                  <FileText aria-hidden="true" />{t("history.reprocessNotes")}
                </DropdownMenuItem>
                <DropdownMenuItem disabled={reprocessing} onSelect={() => setTranslateOpen(true)}>
                  <Languages aria-hidden="true" />{t("history.reprocessTranslate")}
                </DropdownMenuItem>
                <DropdownMenuItem disabled={reprocessing} onSelect={() => setToneOpen(true)}>
                  <Sparkles aria-hidden="true" />{t("history.reprocessTone")}
                </DropdownMenuItem>
                {entry.audio_path && (
                  <DropdownMenuItem disabled={reprocessing} onSelect={() => void runRetranscribe()}>
                    <FileAudio aria-hidden="true" />{t("history.retranscribe")}
                  </DropdownMenuItem>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
            <Button type="button" variant="outline" size="sm" onClick={onAddDictionary}><BookPlus className="size-4" aria-hidden="true" />{t("history.addDictionary")}</Button>
            <Button type="button" variant="outline" size="sm" onClick={onSaveSnippet}><BookmarkPlus className="size-4" aria-hidden="true" />{t("history.saveAsSnippet")}</Button>
            {entry.audio_path && <Button type="button" variant="outline" size="sm" onClick={() => onExportAudio(entry.id)}><Download className="size-4" aria-hidden="true" />{t("history.exportAudio")}</Button>}
            {entry.audio_path && <Button type="button" variant="outline" size="sm" onClick={() => onDeleteAudio(entry)}><Eraser className="size-4" aria-hidden="true" />{t("history.deleteAudio")}</Button>}
            <Button type="button" variant="ghost" size="sm" className="text-destructive" onClick={() => onDelete(entry)}><Trash2 className="size-4" aria-hidden="true" />{t("common.delete")}</Button>
          </div>
        </div>}
        {entry && (
          <Dialog open={translateOpen} onOpenChange={setTranslateOpen}>
            <DialogContent className="sm:max-w-sm">
              <DialogHeader>
                <DialogTitle>{t("history.reprocessDialogTitle")}</DialogTitle>
                <DialogDescription>{t("history.reprocessDialogHint")}</DialogDescription>
              </DialogHeader>
              <LanguagePicker
                value={translateTarget}
                onChange={setTranslateTarget}
                options={translationTargets(translateTarget).map((language) => ({ value: language, label: language }))}
                label={t("home.translateTarget")}
                placeholder={t("languagePicker.search")}
                emptyLabel={t("languagePicker.empty")}
              />
              <DialogFooter>
                <Button type="button" variant="outline" size="sm" onClick={() => setTranslateOpen(false)} disabled={reprocessing}>{t("common.cancel")}</Button>
                <Button type="button" size="sm" onClick={() => void runReprocess("translate", translateTarget)} disabled={reprocessing}>
                  {reprocessing && <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />}{t("history.translateAction")}
                </Button>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        )}
        {entry && (
          <Dialog open={toneOpen} onOpenChange={setToneOpen}>
            <DialogContent className="sm:max-w-sm">
              <DialogHeader>
                <DialogTitle>{t("history.reprocessTone")}</DialogTitle>
                <DialogDescription>{t("history.reprocessToneHint")}</DialogDescription>
              </DialogHeader>
              <div className="grid grid-cols-2 gap-2">
                {REWRITE_TONES.map((key) => (
                  <Button key={key} type="button" variant="outline" size="sm" disabled={reprocessing} onClick={() => void runReprocess(entryMode, null, t(key))}>
                    {t(key)}
                  </Button>
                ))}
              </div>
              <DialogFooter>
                <Button type="button" variant="outline" size="sm" onClick={() => setToneOpen(false)} disabled={reprocessing}>{t("common.cancel")}</Button>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        )}
      </SheetContent>
    </Sheet>
  );
}

/** Search hits stay visible inside long transcripts. */
function HighlightedText({ text, query }: { text: string; query: string }) {
  return (
    <>
      {highlightParts(text, query).map((part, index) => part.match
        ? <mark key={index} className="rounded-sm bg-warning/30 px-0.5 text-inherit">{part.text}</mark>
        : <span key={index}>{part.text}</span>)}
    </>
  );
}

function DiffText({ parts, tone }: { parts: DiffPart[]; tone: "added" | "removed" }) {
  return (
    <>
      {parts.map((part, index) => part.changed
        ? <span key={index} className={cn("rounded-sm px-0.5", tone === "added" ? "bg-success/20" : "bg-destructive/20")}>{part.text}</span>
        : <span key={index}>{part.text}</span>)}
    </>
  );
}

function DeliveryBadge({ entry, t }: { entry: HistoryEntry; t: TFunc }) {
  const status = entry.delivery_status ?? (entry.insert_ok ? "inserted" : "failed");
  const labels = { inserted: "history.delivery.inserted", copied: "history.delivery.copied", needs_review: "history.delivery.needs_review", failed: "history.delivery.failed" } as const;
  return <Badge variant={status === "inserted" ? "outline" : "secondary"} className={cn(status === "inserted" && "border-success/25 bg-success/10 text-success", status === "failed" && "border-destructive/25 bg-destructive/10 text-destructive", status === "needs_review" && "border-warning/25 bg-warning/10 text-warning")}>{status === "inserted" && <Check className="size-3" aria-hidden="true" />}{t(labels[status])}</Badge>;
}

function FilterSelect({ value, onChange, label, options }: { value: string; onChange: (value: string) => void; label: string; options: Array<[string, string]> }) {
  return <Select value={value} onValueChange={onChange}><SelectTrigger className="h-9 min-w-36" aria-label={label}><SelectValue /></SelectTrigger><SelectContent>{options.map(([id, text]) => <SelectItem key={id} value={id}>{text}</SelectItem>)}</SelectContent></Select>;
}

const stageKeys: Record<string, MessageKey> = {
  capturing: "pending.stage.capturing",
  queued: "pending.stage.queued",
  transcribing: "pending.stage.transcribing",
  rewriting: "pending.stage.rewriting",
  needs_delivery: "pending.stage.needs_delivery",
  delivering: "pending.stage.delivering",
  completed: "pending.stage.completed",
  failed: "pending.stage.failed",
  interrupted: "pending.stage.interrupted",
  needs_review: "pending.stage.needs_review",
};

function stageLabel(stage: string, t: TFunc) {
  const key = stageKeys[stage];
  return key ? t(key) : stage.replace(/_/g, " ");
}

function modeLabel(mode: string, t: TFunc) {
  if (mode === "translate") return t("home.mode.translate");
  if (mode === "edit_selection") return t("home.mode.edit_selection");
  if (mode === "ask") return t("home.mode.ask");
  if (mode === "notes") return t("home.mode.notes");
  return t("home.mode.dictate");
}
