import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { Check, Copy, History as HistoryIcon, LoaderCircle, Pin, Search, Trash2, Undo2, X } from "lucide-react";
import { api, events, type HistoryEntry } from "./lib/api";
import { useTheme } from "./lib/theme";
import { makeT, resolveLocale, type Locale, type MessageKey } from "./i18n";
import { formatWhen } from "./lib/format";
import { cn } from "./lib/utils";
import { Button } from "./components/ui/button";
import { Input } from "./components/ui/input";

/** Newest takes offered by the palette; enough to pick from without scrolling. */
const LIMIT = 20;

const modeKeys: Record<string, MessageKey> = {
  dictate: "home.mode.dictate",
  translate: "home.mode.translate",
  edit_selection: "home.mode.edit_selection",
  ask: "home.mode.ask",
  notes: "home.mode.notes",
};

const textOf = (entry: HistoryEntry) => entry.final_text.trim() !== "" ? entry.final_text : entry.raw_text;

/**
 * The recent-results palette: a focused, keyboard-driven list of the newest
 * takes, opened from its own hotkey. Enter types the selected result into the
 * app the palette was opened over; Escape closes it.
 */
export default function Recents() {
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const [loading, setLoading] = useState(true);
  const [searching, setSearching] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);
  const [undoVisible, setUndoVisible] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [locale, setLocale] = useState<Locale>(() => resolveLocale("auto"));
  const [theme, setTheme] = useState("system");
  const searchRef = useRef<HTMLInputElement>(null);
  // While an insert runs, hiding the window is expected; the blur handler must
  // not race it with a second hide.
  const inserting = useRef(false);
  useTheme(theme);
  const t = useMemo(() => makeT(locale), [locale]);

  // The query the visible list was fetched for, so the debounce below does not
  // refetch the list the palette just opened with.
  const loadedQuery = useRef("");
  const request = useRef(0);
  // Searching covers the whole history, not just the newest takes: the palette
  // is a launcher, and limiting it to twenty rows hid older results.
  const load = useCallback(async (search = "", showSpinner = false) => {
    const current = ++request.current;
    const needle = search.trim();
    loadedQuery.current = needle;
    setLoading(showSpinner);
    setSearching(true);
    try {
      const page = await api.historyList({
        limit: LIMIT,
        offset: 0,
        newest_first: true,
        query: needle || undefined,
      });
      if (current !== request.current) return;
      setEntries(page.entries.filter((entry) => textOf(entry).trim() !== ""));
      setSelected(0);
      setError(null);
    } catch (cause) {
      if (current !== request.current) return;
      setEntries([]);
      setError(String(cause));
    } finally {
      if (current === request.current) {
        setLoading(false);
        setSearching(false);
      }
    }
  }, []);

  useEffect(() => { void load("", true); }, [load]);
  useEffect(() => {
    void api.getSettings().then((settings) => {
      setLocale(resolveLocale(settings.ui.locale));
      setTheme(settings.ui.theme);
    }).catch(() => undefined);
    let active = true;
    const unsubscribers: Array<() => void> = [];
    const track = (promise: Promise<() => void>) => {
      void promise.then((unsubscribe) => {
        if (active) unsubscribers.push(unsubscribe);
        else unsubscribe();
      });
    };
    track(events.onSettingsChanged((settings) => {
      setLocale(resolveLocale(settings.ui.locale));
      setTheme(settings.ui.theme);
    }));
    // The window is reused every time the hotkey fires, so the list has to
    // refresh and the search has to start clean.
    track(events.onRecentsShow(() => {
      inserting.current = false;
      setQuery("");
      setUndoVisible(false);
      void load("", true);
      window.setTimeout(() => searchRef.current?.focus(), 30);
    }));
    return () => { active = false; unsubscribers.forEach((unsubscribe) => unsubscribe()); };
  }, [load]);
  // Closing on blur keeps the palette from lingering over the app once the
  // user clicks elsewhere, like every other command palette.
  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let seenFocus = false;
    let unlisten: (() => void) | undefined;
    void import("@tauri-apps/api/window")
      .then(({ getCurrentWindow }) => getCurrentWindow().onFocusChanged(({ payload }) => {
        if (payload) {
          seenFocus = true;
          return;
        }
        if (active && seenFocus && !inserting.current) void api.recentsHide().catch(() => undefined);
      }))
      .then((fn) => { if (active) unlisten = fn; else fn(); })
      .catch(() => undefined);
    return () => { active = false; unlisten?.(); };
  }, []);

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return needle === ""
      ? entries
      : entries.filter((entry) => (
        textOf(entry).toLowerCase().includes(needle)
        || entry.raw_text.toLowerCase().includes(needle)
      ));
  }, [entries, query]);
  const queryPending = query.trim() !== loadedQuery.current;
  // Typing searches the whole history once the user pauses, instead of only
  // filtering the twenty rows that happen to be loaded.
  useEffect(() => {
    const needle = query.trim();
    if (needle === loadedQuery.current) return;
    const timer = window.setTimeout(() => { void load(needle); }, 150);
    return () => window.clearTimeout(timer);
  }, [query, load]);
  const current = Math.min(selected, Math.max(0, filtered.length - 1));
  useEffect(() => {
    setSelected((value) => Math.min(value, Math.max(0, filtered.length - 1)));
  }, [filtered.length]);

  const insert = async (entry: HistoryEntry) => {
    if (inserting.current) return;
    inserting.current = true;
    try {
      await api.recentsInsert(entry.id);
    } catch (cause) {
      inserting.current = false;
      setError(String(cause));
    }
  };
  const copy = async (entry: HistoryEntry) => {
    try {
      await api.copyText(textOf(entry));
      setCopied(entry.id);
      window.setTimeout(() => setCopied((id) => id === entry.id ? null : id), 1500);
    } catch (cause) {
      setError(String(cause));
    }
  };
  // Pinning here protects a good result from the retention cleanup without
  // opening History; the list stays newest-first either way.
  const togglePin = async (entry: HistoryEntry) => {
    const pinned = !entry.pinned;
    try {
      await api.historyPin(entry.id, pinned);
      setEntries((current) => current.map((item) => item.id === entry.id ? { ...item, pinned } : item));
    } catch (cause) {
      setError(String(cause));
    }
  };
  // A wrong take is removed here too; the backend keeps the last deletion in
  // memory, so the same undo as History is offered inline for a few seconds.
  const remove = async (entry: HistoryEntry) => {
    try {
      await api.historyDelete(entry.id);
      setEntries((current) => current.filter((item) => item.id !== entry.id));
      setUndoVisible(true);
    } catch (cause) {
      setError(String(cause));
    }
  };
  const undoDelete = async () => {
    try {
      const restored = await api.historyUndoDelete();
      if (restored > 0) await load(query.trim());
      setUndoVisible(false);
    } catch (cause) {
      setError(String(cause));
    }
  };
  useEffect(() => {
    if (!undoVisible) return;
    const timer = window.setTimeout(() => setUndoVisible(false), 8000);
    return () => window.clearTimeout(timer);
  }, [undoVisible]);
  const hide = () => { void api.recentsHide().catch(() => undefined); };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      hide();
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (filtered.length === 0) return;
      event.preventDefault();
      setSelected((value) => event.key === "ArrowDown"
        ? (value + 1) % filtered.length
        : (value - 1 + filtered.length) % filtered.length);
      return;
    }
    if (event.key === "Enter") {
      const target = event.target as HTMLElement | null;
      if (target?.closest("button")) return;
      event.preventDefault();
      const entry = filtered[current];
      if (entry) void insert(entry);
      return;
    }
    // Delete only acts when the list has focus: while typing in the search
    // box it must keep deleting characters.
    if (event.key === "Delete" && (event.target as HTMLElement).tagName !== "INPUT") {
      const entry = filtered[current];
      if (entry) { event.preventDefault(); void remove(entry); }
      return;
    }
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "z" && undoVisible) {
      event.preventDefault();
      void undoDelete();
      return;
    }
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "c") {
      const target = event.target as HTMLElement | null;
      const inputHasSelection = target instanceof HTMLInputElement
        && target.selectionStart != null
        && target.selectionEnd != null
        && target.selectionStart !== target.selectionEnd;
      if (inputHasSelection || window.getSelection()?.toString()) return;
      const entry = filtered[current];
      if (entry) { event.preventDefault(); void copy(entry); }
    }
  };

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden rounded-xl border border-border bg-card text-foreground shadow-2xl" onKeyDown={onKeyDown}>
      <header className="flex items-start gap-2 border-b border-border px-4 py-3">
        <HistoryIcon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <h1 className="text-sm font-semibold">{t("recents.title")}</h1>
          <p className="mt-0.5 text-[11px] text-muted-foreground">{t("recents.hint")}</p>
        </div>
        <Button type="button" variant="ghost" size="icon" aria-label={t("common.close")} onClick={hide}><X className="size-4" aria-hidden="true" /></Button>
      </header>

      <div className="relative px-4 py-3">
        <Search className="pointer-events-none absolute left-7 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
        <Input ref={searchRef} autoFocus value={query} onChange={(event) => setQuery(event.target.value)} placeholder={t("recents.searchPlaceholder")} aria-label={t("recents.searchPlaceholder")} className="pl-9" />
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        {loading ? (
          <div className="flex items-center justify-center gap-2 py-10 text-sm text-muted-foreground" role="status"><LoaderCircle className="size-4 animate-spin" aria-hidden="true" />{t("common.loading")}</div>
        ) : filtered.length === 0 ? (
          searching || queryPending ? (
            <div className="flex items-center justify-center gap-2 py-10 text-sm text-muted-foreground" role="status"><LoaderCircle className="size-4 animate-spin" aria-hidden="true" />{t("recents.searching")}</div>
          ) : (
            <p className="px-2 py-10 text-center text-sm text-muted-foreground">{query.trim() ? t("recents.noMatch", { query: query.trim() }) : t("recents.empty")}</p>
          )
        ) : (
          <ul role="listbox" aria-label={t("recents.title")} aria-activedescendant={filtered[current] ? `recents-option-${filtered[current].id}` : undefined} className="flex flex-col gap-0.5">
            {filtered.map((entry, index) => (
              <li
                key={entry.id}
                id={`recents-option-${entry.id}`}
                role="option"
                aria-selected={index === current}
                className={cn("flex items-start gap-2 rounded-lg px-2 py-2", index === current ? "bg-muted" : "hover:bg-muted/60")}
                onMouseEnter={() => setSelected(index)}
              >
                <button type="button" className="min-w-0 flex-1 text-left focus-visible:outline-none" onClick={() => void insert(entry)}>
                  <p className="line-clamp-2 whitespace-pre-wrap break-words text-sm leading-relaxed">{textOf(entry)}</p>
                  <p className="mt-1 text-[11px] text-muted-foreground">
                    {formatWhen(entry.created_at_ms, locale)}
                    {entry.app_name ? ` · ${entry.app_name}` : ""}
                    {` · ${t(modeKeys[entry.mode] ?? "home.mode.dictate")}`}
                  </p>
                </button>
                <Button type="button" variant="ghost" size="icon" aria-label={entry.pinned ? t("recents.unpin") : t("recents.pin")} title={entry.pinned ? t("recents.unpin") : t("recents.pin")} aria-pressed={entry.pinned} onClick={() => void togglePin(entry)}>
                  <Pin className={cn("size-4", entry.pinned && "text-primary")} fill={entry.pinned ? "currentColor" : "none"} aria-hidden="true" />
                </Button>
                <Button type="button" variant="ghost" size="icon" aria-label={t("recents.copy")} title={t("recents.copy")} onClick={() => void copy(entry)}>
                  {copied === entry.id ? <Check className="size-4 text-success" aria-hidden="true" /> : <Copy className="size-4" aria-hidden="true" />}
                </Button>
                <Button type="button" variant="ghost" size="icon" aria-label={t("recents.delete")} title={t("recents.delete")} onClick={() => void remove(entry)}>
                  <Trash2 className="size-4" aria-hidden="true" />
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>

      {undoVisible && (
        <div className="flex items-center justify-between gap-2 border-t border-border px-4 py-2 text-xs" role="status">
          <span className="text-muted-foreground">{t("recents.deleted")}</span>
          <Button type="button" variant="link" size="sm" onClick={() => void undoDelete()}><Undo2 className="size-3.5" aria-hidden="true" />{t("common.undo")}</Button>
        </div>
      )}

      {error && <p className="border-t border-border px-4 py-2 text-xs text-destructive" role="alert">{error}</p>}
    </div>
  );
}
