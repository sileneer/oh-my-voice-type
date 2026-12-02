import { useCallback, useEffect, useState } from "react";
import { ArrowRight, ClipboardCheck, Copy, Pause, RotateCcw, TextCursorInput } from "lucide-react";
import { api, events, type ApiStatus, type HistoryEntry, type Mode, type SessionState, type Settings } from "@/lib/api";
import { notify } from "@/lib/notify";
import { localizeHotkey, type Locale, type TFunc } from "@/i18n";
import { formatWhen } from "@/lib/format";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { PageHeader } from "@/components/app/PageHeader";
import { PermissionList } from "@/components/app/PermissionList";
import { DictationPanel } from "./DictationPanel";
import { UsageStats } from "./UsageStats";
import SetupBanner from "../SetupBanner";

export function HomePage({
  settings,
  apiStatus,
  permissions,
  session,
  mode,
  targetLanguage,
  level,
  pendingCount,
  paused,
  locale,
  t,
  onOpenSettings,
  onOpenHistory,
  onOpenReview,
  onModeChange,
  onTargetChange,
  onStart,
  onCancel,
  onResumeDictation,
  onOpenHotkeys,
  onTranslateSelection,
  onLanguageChange,
  onToneChange,
  onRefreshPermissions,
}: {
  settings: Settings;
  apiStatus: ApiStatus;
  permissions: Record<string, string>;
  session: SessionState;
  mode: Mode;
  targetLanguage: string;
  level: number;
  pendingCount: number;
  /** Voice input is paused from the tray: no take can start until resumed. */
  paused: boolean;
  locale: Locale;
  t: TFunc;
  onOpenSettings: () => void;
  onOpenHistory: () => void;
  /** Open History filtered to the takes whose delivery was never confirmed. */
  onOpenReview: () => void;
  onModeChange: (mode: Mode) => void;
  onTargetChange: (language: string) => void;
  onStart: () => void;
  onCancel: () => void;
  onResumeDictation: () => void;
  onOpenHotkeys: () => void;
  onTranslateSelection: () => void;
  onLanguageChange: (language: string | null) => void;
  onToneChange: (tone: string) => void;
  onRefreshPermissions: () => Promise<void>;
}) {
  const [recent, setRecent] = useState<HistoryEntry[]>([]);
  const [reviewCount, setReviewCount] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  const loadRecent = useCallback(async () => {
    try {
      // Newest first: pinned-first ordering showed old pinned items as "recent".
      // The second query is one row wide; only its total is used.
      const [page, review] = await Promise.all([
        api.historyList({ limit: 3, offset: 0, newest_first: true }),
        api.historyList({ limit: 1, offset: 0, delivery: "needs_review" }),
      ]);
      setRecent(page.entries);
      setReviewCount(review.total);
    } catch {
      setRecent([]);
      setReviewCount(0);
    }
  }, []);
  useEffect(() => { void loadRecent(); }, [loadRecent, session]);
  // Selection translation and other quick actions finish without a session
  // state change, so refresh the lists on the outcome event too. A background
  // recovery deletes a pending task and then appears here, hence pending:changed.
  useEffect(() => {
    let active = true;
    const unsubscribers: Array<() => void> = [];
    const reload = () => { if (active) void loadRecent(); };
    for (const subscribe of [events.onSessionOutcome, events.onPendingChanged]) {
      void subscribe(reload).then((fn) => { if (active) unsubscribers.push(fn); else fn(); });
    }
    return () => { active = false; unsubscribers.forEach((unsubscribe) => unsubscribe()); };
  }, [loadRecent]);

  const refreshPermissions = async () => {
    setRefreshing(true);
    try { await onRefreshPermissions(); } finally { setRefreshing(false); }
  };
  // A timed pause from the tray names the hour it ends, so "paused" is not a
  // mystery state that might last all day.
  const [pauseUntil, setPauseUntil] = useState<number | null>(null);
  useEffect(() => {
    if (!paused) { setPauseUntil(null); return; }
    let active = true;
    void api.dictationPauseUntil().then((until) => { if (active) setPauseUntil(until); }).catch(() => {});
    return () => { active = false; };
  }, [paused]);
  const copyRecent = async (text: string) => {
    try { await api.copyText(text); notify.success(t("common.copied")); } catch (cause) { notify.error(String(cause)); }
  };
  // Same command as History → Insert again: the window steps aside so the
  // text lands in the app the user came from.
  const insertRecent = async (id: string) => {
    try { await api.historyReinsert(id); notify.success(t("history.insertedAgain")); } catch (cause) { notify.error(String(cause)); }
  };
  // The same timed pause as the tray menu, so a meeting can be paused from Home
  // without hunting for the menu bar.
  const pauseFor = async (minutes: number) => {
    try { await api.dictationPauseFor(minutes); } catch (cause) { notify.error(String(cause)); }
  };

  return (
    <>
      <PageHeader title={t("home.title")} description={t("home.subtitle")} />
      {apiStatus.asr.state !== "ready" && <div className="mb-4"><SetupBanner status={apiStatus} t={t} onOpenSettings={onOpenSettings} /></div>}
      {pendingCount > 0 && (
        <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-warning/25 bg-warning/10 p-4" role="status">
          <div className="flex items-center gap-2 text-sm"><RotateCcw className="size-4 text-warning" aria-hidden="true" />{pendingCount === 1 ? t("home.recoveryOne") : t("home.recovery", { n: pendingCount })}</div>
          <Button type="button" variant="outline" size="sm" onClick={onOpenHistory}>{t("home.openRecovery")}</Button>
        </div>
      )}
      {reviewCount > 0 && (
        <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-primary/25 bg-primary/10 p-4" role="status">
          <div className="flex items-center gap-2 text-sm"><ClipboardCheck className="size-4 text-primary" aria-hidden="true" />{reviewCount === 1 ? t("home.reviewOne") : t("home.review", { n: reviewCount })}</div>
          <Button type="button" variant="outline" size="sm" onClick={onOpenReview}>{t("home.openReview")}</Button>
        </div>
      )}
      {paused && (
        <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-warning/25 bg-warning/10 p-4" role="status">
          <div className="min-w-0">
            <p className="flex items-center gap-2 text-sm font-medium"><Pause className="size-4 text-warning" aria-hidden="true" />{t("home.pausedTitle")}</p>
            <p className="mt-1 text-xs leading-relaxed text-muted-foreground">{pauseUntil ? t("home.pausedUntil", { time: new Date(pauseUntil).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" }) }) : t("home.pausedHint")}</p>
          </div>
          <Button type="button" variant="outline" size="sm" onClick={onResumeDictation}>{t("home.resumeDictation")}</Button>
        </div>
      )}
      {!paused && (
        <div className="mb-3 flex justify-end">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button type="button" variant="ghost" size="sm"><Pause className="size-4" aria-hidden="true" />{t("home.pauseFor")}</Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {[30, 60, 120].map((minutes) => (
                <DropdownMenuItem key={minutes} onSelect={() => void pauseFor(minutes)}>{t("home.pauseMinutes", { n: minutes })}</DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      )}
      <DictationPanel
        settings={settings}
        apiStatus={apiStatus}
        session={session}
        mode={mode}
        targetLanguage={targetLanguage}
        level={level}
        paused={paused}
        locale={locale}
        t={t}
        onModeChange={onModeChange}
        onTargetChange={onTargetChange}
        onStart={onStart}
        onCancel={onCancel}
        onOpenHotkeys={onOpenHotkeys}
        onTranslateSelection={onTranslateSelection}
        onLanguageChange={onLanguageChange}
        onToneChange={onToneChange}
      />
      <UsageStats session={session} locale={locale} t={t} />
      <div className="mt-5 grid gap-5 lg:grid-cols-2">
        <PermissionList permissions={permissions} locale={locale} t={t} onRefresh={() => void refreshPermissions()} refreshing={refreshing} />
        <section className="rounded-lg border border-border bg-card p-4">
          <div className="flex items-center justify-between gap-3">
            <h2 className="text-sm font-semibold">{t("home.recent")}</h2>
            <Button type="button" variant="ghost" size="sm" onClick={onOpenHistory}>{t("common.viewAll")}<ArrowRight className="size-4" aria-hidden="true" /></Button>
          </div>
          {recent.length === 0 ? (
            <p className="mt-4 text-sm text-muted-foreground">
              {t("history.empty", { hotkey: localizeHotkey(locale, settings.hotkey.dictate) })}
            </p>
          ) : (
            <ul className="mt-3 divide-y divide-border">
              {recent.map((entry) => (
                <li key={entry.id} className="flex items-start justify-between gap-3 py-3">
                  <div className="min-w-0">
                    <p className="line-clamp-2 text-sm leading-relaxed text-secondary-foreground">{entry.final_text || entry.raw_text}</p>
                    <p className="mt-1 text-xs text-muted-foreground">{formatWhen(entry.created_at_ms, locale)}{entry.app_name ? ` · ${entry.app_name}` : ""}</p>
                  </div>
                  <div className="flex shrink-0 gap-1">
                    <Button type="button" variant="ghost" size="icon" className="size-8" aria-label={t("common.copy")} title={t("common.copy")} onClick={() => void copyRecent(entry.final_text || entry.raw_text)}><Copy className="size-4" aria-hidden="true" /></Button>
                    <Button type="button" variant="ghost" size="icon" className="size-8" aria-label={t("history.insertAgain")} title={t("history.insertAgainHint")} onClick={() => void insertRecent(entry.id)}><TextCursorInput className="size-4" aria-hidden="true" /></Button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    </>
  );
}
