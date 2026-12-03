import { useEffect, useState } from "react";
import { ArrowRight, CheckCircle2, Keyboard, LoaderCircle, Mic, NotebookPen, Pause, PencilLine, Sparkles, Square, Languages, TriangleAlert } from "lucide-react";
import { type ApiStatus, type Mode, type SessionState, type Settings } from "@/lib/api";
import { localizeHotkey, translationTargets, dictationLanguages, type Locale, type MessageKey, type TFunc } from "@/i18n";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Label } from "@/components/ui/label";
import { AudioLevel } from "./AudioLevel";
import LanguagePicker from "../LanguagePicker";
import { TONE_PRESETS } from "@/lib/tone-presets";

const modes: Array<{ id: Mode; label: MessageKey; start: MessageKey; icon: typeof Mic }> = [
  { id: "dictate", label: "home.mode.dictate", start: "home.start.dictate", icon: Mic },
  { id: "translate", label: "home.mode.translate", start: "home.start.translate", icon: Languages },
  { id: "edit_selection", label: "home.mode.edit_selection", start: "home.start.edit_selection", icon: PencilLine },
  { id: "ask", label: "home.mode.ask", start: "home.start.ask", icon: Sparkles },
  { id: "notes", label: "home.mode.notes", start: "home.start.notes", icon: NotebookPen },
];

export function DictationPanel({
  settings,
  apiStatus,
  session,
  mode,
  targetLanguage,
  level,
  paused,
  locale,
  t,
  onModeChange,
  onTargetChange,
  onStart,
  onCancel,
  onOpenHotkeys,
  onTranslateSelection,
  onLanguageChange,
  onToneChange,
}: {
  settings: Settings;
  apiStatus: ApiStatus;
  session: SessionState;
  mode: Mode;
  targetLanguage: string;
  level: number;
  paused: boolean;
  locale: Locale;
  t: TFunc;
  onModeChange: (mode: Mode) => void;
  onTargetChange: (language: string) => void;
  onStart: () => void;
  onCancel: () => void;
  onOpenHotkeys: () => void;
  onTranslateSelection: () => void;
  onLanguageChange: (language: string | null) => void;
  onToneChange: (tone: string) => void;
}) {
  const [elapsed, setElapsed] = useState(0);
  useEffect(() => {
    if (session !== "recording" && session !== "starting") {
      setElapsed(0);
      return;
    }
    const started = Date.now();
    const timer = window.setInterval(() => setElapsed(Math.floor((Date.now() - started) / 1000)), 250);
    return () => window.clearInterval(timer);
  }, [session]);

  const active = session === "recording" || session === "starting";
  const busy = session === "processing" || session === "cancelling";
  // Translation and selection editing are LLM rewrites; the backend refuses to
  // start either without a ready LLM, so do not offer the button.
  const needsLlm = mode !== "dictate";
  const unavailable = apiStatus.asr.state !== "ready" || (needsLlm && apiStatus.llm.state !== "ready");
  const needsSetup = unavailable && session === "idle" && !paused;
  const pausedIdle = paused && session === "idle";
  const status = session === "recording"
    ? t("hotkey.status.listening")
    : session === "starting"
      ? t("hotkey.status.starting")
      : session === "processing"
        ? t("hotkey.status.processing")
        : session === "cancelling"
          ? t("common.cancel")
          : session === "error"
            ? t("hotkey.status.error")
            : pausedIdle
              ? t("hotkey.status.paused")
              : needsSetup
                ? t("common.notConfigured")
                : t("hotkey.status.ready");
  const StatusIcon = session === "recording"
    ? Mic
    : busy || session === "starting"
      ? LoaderCircle
      : session === "error" || needsSetup
        ? TriangleAlert
        : pausedIdle
          ? Pause
          : CheckCircle2;

  const modeHotkey = mode === "translate"
    ? settings.hotkey.translate
    : mode === "edit_selection"
      ? settings.hotkey.edit_selection
      : mode === "ask"
        ? settings.hotkey.ask
        : mode === "notes"
          ? settings.hotkey.notes
          : settings.hotkey.dictate;
  const current = modes.find((item) => item.id === mode) ?? modes[0];
  const savedLanguage = settings.dictation.language;
  const extraLanguage = savedLanguage && !dictationLanguages.some((language) => language.code === savedLanguage) ? savedLanguage : null;
  // The tone field stores the instruction itself, so a hand-written tone stays
  // selectable next to the presets.
  const toneValue = settings.dictation.default_tone ?? "";
  const customTone = toneValue && !TONE_PRESETS.some((preset) => preset.value === toneValue) ? toneValue : null;

  return (
    <section className="rounded-lg border border-border bg-card p-5 md:p-6">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h2 className="text-base font-semibold tracking-tight">{t("home.session")}</h2>
        </div>
        <div className={cn("flex items-center gap-2 text-sm", session === "error" ? "text-destructive" : needsSetup ? "text-warning" : "text-muted-foreground")} role="status" aria-live="polite">
          <StatusIcon className={cn("size-4", (busy || active) && "animate-pulse motion-reduce:animate-none")} aria-hidden="true" />
          {status}
          {active && <span className="font-mono text-xs tabular-nums">{formatTime(elapsed)}</span>}
        </div>
      </div>

      <div className="mt-5 grid gap-2 sm:grid-cols-2 lg:grid-cols-3" role="radiogroup" aria-label={t("settings.defaultMode")}>
        {modes.map(({ id, label, icon: Icon }) => (
          <Button
            key={id}
            type="button"
            variant="ghost"
            role="radio"
            aria-checked={mode === id}
            disabled={active || busy}
            onClick={() => onModeChange(id)}
            className={cn(
              "flex h-10 items-center justify-center gap-2 rounded-md border text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50",
              mode === id ? "border-primary/40 bg-primary/10 text-primary" : "border-border text-muted-foreground hover:bg-accent hover:text-accent-foreground",
            )}
          >
            <Icon className="size-4" aria-hidden="true" />
            {t(label)}
          </Button>
        ))}
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-x-5 gap-y-2">
        <div className="flex items-center gap-2">
          <span className="text-xs text-muted-foreground">{t("settings.language.dictation")}</span>
          <LanguagePicker
            className="h-8 w-48 text-xs"
            value={savedLanguage ?? "auto"}
            options={[
              { value: "auto", label: t("settings.language.auto") },
              ...(extraLanguage ? [{ value: extraLanguage, label: extraLanguage }] : []),
              ...dictationLanguages.map((language) => ({ value: language.code, label: language.native })),
            ]}
            onChange={(value) => onLanguageChange(value === "auto" ? null : value)}
            label={t("settings.language.dictation")}
            placeholder={t("languagePicker.search")}
            emptyLabel={t("languagePicker.empty")}
            disabled={active || busy}
          />
        </div>
        {mode !== "ask" && (
          <div className="flex items-center gap-2">
            <span className="text-xs text-muted-foreground">{t("home.tone")}</span>
            <Select value={toneValue || "__default__"} onValueChange={(value) => onToneChange(value === "__default__" ? "" : value)} disabled={active || busy}>
              <SelectTrigger className="h-8 w-44 text-xs" aria-label={t("home.tone")}><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem value="__default__">{t("settings.toneDefault")}</SelectItem>
                {customTone && <SelectItem value={customTone}>{customTone}</SelectItem>}
                {TONE_PRESETS.map(({ key, value }) => <SelectItem key={key} value={value}>{t(key)}</SelectItem>)}
              </SelectContent>
            </Select>
          </div>
        )}
      </div>

      {mode === "translate" && (
        <div className="mt-4 space-y-2">
          <div className="flex flex-wrap items-end gap-3">
            <div className="w-full max-w-xs">
              <Label htmlFor="translate-target" className="mb-1.5 block text-xs">{t("home.translateTarget")}</Label>
              <LanguagePicker
                id="translate-target"
                value={targetLanguage}
                options={translationTargets(targetLanguage).map((language) => ({ value: language, label: language }))}
                onChange={onTargetChange}
                label={t("home.translateTarget")}
                placeholder={t("languagePicker.search")}
                emptyLabel={t("languagePicker.empty")}
                disabled={active || busy}
              />
            </div>
            <Button type="button" variant="outline" size="sm" onClick={onTranslateSelection} disabled={active || busy || paused || apiStatus.llm.state !== "ready"}>
              <Languages className="size-4" aria-hidden="true" />{t("home.translateSelection")}
            </Button>
          </div>
          <p className="text-xs leading-relaxed text-muted-foreground">{t("home.translateSelectionHint")}</p>
        </div>
      )}

      {mode === "edit_selection" && (
        <p className="mt-4 text-xs leading-relaxed text-muted-foreground">{t("home.editSelectionHint")}</p>
      )}

      {mode === "ask" && (
        <p className="mt-4 text-xs leading-relaxed text-muted-foreground">{t("home.askSelectionHint")}</p>
      )}

      <div className="mt-5 flex flex-wrap items-center gap-3 border-t border-border pt-5">
        <Button type="button" size="lg" onClick={active || busy ? onCancel : onStart} disabled={session === "cancelling" || (!active && !busy && (unavailable || paused))} variant={active || busy ? "destructive" : "default"}>
          {active || busy ? <Square className="size-4" aria-hidden="true" /> : <Mic className="size-4" aria-hidden="true" />}
          {active || busy ? t("home.cancel") : t(current.start)}
        </Button>
        <AudioLevel level={level} active={session === "recording"} />
      </div>

      <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-md bg-muted/50 px-3 py-2.5">
        <p className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
          <Keyboard className="size-4 shrink-0" aria-hidden="true" />
          {modeHotkey
            ? <HotkeyHint text={t("home.hotkeyHint")} hotkey={localizeHotkey(locale, modeHotkey)} />
            : t("common.notConfigured")}
        </p>
        <Button type="button" variant="ghost" size="sm" onClick={onOpenHotkeys}>{t("home.changeHotkey")}<ArrowRight className="size-4" aria-hidden="true" /></Button>
      </div>
      {needsLlm && apiStatus.llm.state !== "ready" && <p className="mt-3 text-sm text-warning">{t(mode === "translate" ? "home.translateNeedsLlm" : mode === "ask" ? "home.askNeedsLlm" : mode === "notes" ? "home.notesNeedsLlm" : "home.editNeedsLlm")}</p>}
    </section>
  );
}

/** Renders a translated sentence with the hotkey as a key cap in place of {hotkey}. */
function HotkeyHint({ text, hotkey }: { text: string; hotkey: string }) {
  const [before, after = ""] = text.split("{hotkey}");
  return <span>{before}<kbd className="mx-0.5 rounded border border-border bg-card px-1.5 py-0.5 font-mono text-xs text-foreground">{hotkey}</kbd>{after}</span>;
}

function formatTime(totalSeconds: number) {
  const minutes = Math.floor(totalSeconds / 60).toString().padStart(2, "0");
  const seconds = (totalSeconds % 60).toString().padStart(2, "0");
  return `${minutes}:${seconds}`;
}
