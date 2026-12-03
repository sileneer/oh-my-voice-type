import { useEffect, useRef, useState } from "react";
import { Check, Languages, LoaderCircle, Mic, NotebookPen, PencilLine, Sparkles, Square, TriangleAlert, X } from "lucide-react";
import { isTauri } from "@tauri-apps/api/core";
import { api, events, type Mode } from "./lib/api";
import { useTheme } from "./lib/theme";
import { makeT, resolveLocale } from "./i18n";
import { cn } from "./lib/utils";
import { localizeMessage } from "./lib/messages";

type Phase =
  | { kind: "idle" }
  | { kind: "starting" | "recording" | "processing" | "cancelling"; mode: Mode; level: number; part?: number; parts?: number }
  | { kind: "recovered"; mode: Mode; inHistory: boolean }
  | { kind: "error" | "done"; mode: Mode; message: string };

const modeIcons = { dictate: Mic, translate: Languages, edit_selection: PencilLine, ask: Sparkles, notes: NotebookPen };

/** Narrow an event string to a known mode, falling back to plain dictation. */
function asMode(value: string): Mode {
  return value === "translate" || value === "edit_selection" || value === "ask" || value === "notes" ? value : "dictate";
}

export default function Pill() {
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  const [locale, setLocale] = useState(resolveLocale("auto"));
  const [theme, setTheme] = useState("system");
  const [elapsed, setElapsed] = useState(0);
  const [limit, setLimit] = useState(540);
  const [warning, setWarning] = useState<{ text: string; seq: number } | null>(null);
  const sessionId = useRef<string | null>(null);
  useTheme(theme);

  useEffect(() => {
    void api.getSettings().then((settings) => {
      setLocale(resolveLocale(settings.ui.locale));
      setTheme(settings.ui.theme);
      setLimit(settings.audio.max_recording_seconds ?? 540);
    }).catch(() => undefined);
  }, []);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];
    const track = (promise: Promise<() => void>) => {
      void promise.then((u) => {
        if (active) unlisteners.push(u);
        else u();
      });
    };
    track(events.onSettingsChanged((settings) => {
      setLocale(resolveLocale(settings.ui.locale));
      setTheme(settings.ui.theme);
      setLimit(settings.audio.max_recording_seconds ?? 540);
    }));
    track(events.onSessionState((event) => {
      if (event.session_id) {
        if (event.state === "starting") sessionId.current = event.session_id;
        else if (sessionId.current && event.session_id !== sessionId.current) return;
      }
      const mode = event.mode ?? "dictate";
      if (event.state === "starting") setWarning(null);
      if (event.state === "starting" || event.state === "recording" || event.state === "processing" || event.state === "cancelling") {
        setPhase({ kind: event.state, mode, level: 0, part: event.part, parts: event.parts });
      } else if (event.state === "error") {
        setPhase({ kind: "error", mode, message: event.message ?? "Unknown error" });
      } else if (event.state === "idle") {
        sessionId.current = null;
        setWarning(null);
        setPhase((current) => current.kind === "done" || current.kind === "error" || current.kind === "recovered" ? current : { kind: "idle" });
      }
    }));
    // The main window may be hidden during a hotkey take, so a recording
    // problem (no microphone activity, time limit) has to surface here too.
    track(events.onSessionWarning((message) => setWarning((prev) => ({ text: message, seq: (prev?.seq ?? 0) + 1 }))));
    track(events.onSessionLevel((level) => setPhase((current) => current.kind === "recording" ? { ...current, level } : current)));
    track(events.onSessionOutcome((outcome) => {
      const mode = asMode(outcome.mode);
      setPhase({ kind: "done", mode, message: outcome.final_text.slice(0, 80) });
      sessionId.current = null;
    }));
    // A take that failed earlier was retried in the background. Show it here
    // too: the main window is usually behind the app being dictated into.
    track(events.onPendingRecovered((payload) => {
      setWarning(null);
      setPhase({ kind: "recovered", mode: asMode(payload.mode), inHistory: payload.in_history });
    }));
    return () => { active = false; unlisteners.forEach((u) => u()); };
  }, []);

  useEffect(() => {
    if (phase.kind !== "recording" && phase.kind !== "starting" && phase.kind !== "processing" && phase.kind !== "cancelling") {
      setElapsed(0);
      return;
    }
    const started = Date.now();
    const timer = window.setInterval(() => setElapsed(Math.floor((Date.now() - started) / 1000)), 250);
    return () => window.clearInterval(timer);
  }, [phase.kind]);

  useEffect(() => {
    if (!warning) return;
    // A lasting condition repeats its warning; keep it visible for a while
    // after the last one instead of flickering away immediately.
    const timer = window.setTimeout(() => setWarning(null), 8000);
    return () => window.clearTimeout(timer);
  }, [warning]);

  useEffect(() => {
    if (phase.kind !== "done" && phase.kind !== "error" && phase.kind !== "recovered") return;
    // Hide through the backend: on Windows the pill is shown with a raw Win32
    // call, so `getCurrentWindow().hide()` silently does nothing. A result is
    // a glance, but an error needs time to read.
    const duration = phase.kind === "error" ? 6000 : phase.kind === "recovered" ? 4000 : 1500;
    const timer = window.setTimeout(() => { if (isTauri()) void api.pillHide().catch(() => undefined); }, duration);
    return () => window.clearTimeout(timer);
  }, [phase.kind]);

  const t = makeT(locale);
  const mode = phase.kind === "idle" ? "dictate" : phase.mode;
  const ModeIcon = modeIcons[mode];
  const active = phase.kind === "starting" || phase.kind === "recording" || phase.kind === "processing" || phase.kind === "cancelling";
  // A recording warning (no microphone activity, time limit) outranks the
  // normal label while the take is running.
  const warningText = active && warning ? localizeMessage(warning.text, locale, t) : null;
  const label = warningText ?? (() => {
    switch (phase.kind) {
      case "idle": return t("pill.idle");
      case "starting": return t("pill.starting");
      case "recording": return t("pill.listening");
      case "processing": return phase.parts && phase.parts > 1
        ? t("pill.processingParts", { part: phase.part ?? 1, parts: phase.parts })
        : t("pill.processing");
      case "cancelling": return t("common.cancel");
      case "recovered": return phase.inHistory ? t("pill.recovered") : t("pill.recoveredKept");
      case "done": return t("pill.done");
      case "error": return localizeMessage(phase.message, locale, t);
    }
  })();
  const StatusIcon = phase.kind === "done" || phase.kind === "recovered" ? Check : phase.kind === "error" ? TriangleAlert : active && phase.kind !== "recording" ? LoaderCircle : ModeIcon;
  // The take stops by itself at the configured limit; warn before it happens.
  const remaining = phase.kind === "starting" || phase.kind === "recording" ? Math.max(0, limit - elapsed) : null;
  const nearlyDone = remaining !== null && remaining <= 30;

  return (
    <div className="flex h-full w-full items-center justify-center" role="status" aria-live="polite">
      {/* Fill the transparent window exactly: an outer shadow (or margin) gets
          clipped at the window edge and shows up as a faint rectangle. */}
      <div className={cn("flex h-full w-full items-center gap-3 rounded-full border bg-card px-4", phase.kind === "error" ? "border-destructive/40" : "border-border")}>
        <div className={cn("flex size-8 shrink-0 items-center justify-center rounded-full", phase.kind === "recording" ? "bg-destructive/10 text-destructive" : phase.kind === "error" ? "bg-destructive/10 text-destructive" : "bg-primary/10 text-primary")}>
          <StatusIcon className={cn("size-4", active && phase.kind !== "recording" && "animate-spin motion-reduce:animate-none")} aria-hidden="true" />
        </div>
        <div className="min-w-0 flex-1">
          <p className={cn("truncate text-xs font-medium", phase.kind === "error" ? "text-destructive" : warningText ? "text-warning" : "text-foreground")}>{label}</p>
          {active && <p className={cn("mt-0.5 font-mono text-[11px] tabular-nums", nearlyDone ? "text-warning" : "text-muted-foreground")}>{formatTime(elapsed)} · {t(`home.mode.${mode}`)}{nearlyDone ? ` · ${t("pill.timeLeft", { time: formatTime(remaining ?? 0) })}` : ""}</p>}
        </div>
        {phase.kind === "recording" && <Waveform level={phase.level} />}
        {phase.kind === "recording" && <button type="button" onClick={() => void api.stop()} aria-label={t("pill.stop")} title={t("pill.stop")} className="flex size-8 shrink-0 items-center justify-center rounded-full bg-primary text-primary-foreground hover:bg-primary/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"><Square className="size-3.5" fill="currentColor" aria-hidden="true" /></button>}
        {(phase.kind === "starting" || phase.kind === "processing" || phase.kind === "cancelling" || phase.kind === "recording") && <button type="button" onClick={() => void api.cancel()} aria-label={t("pill.cancel")} title={t("pill.cancel")} className="flex size-8 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"><X className="size-4" aria-hidden="true" /></button>}
        {phase.kind === "error" && <button type="button" onClick={() => void api.pillHide().catch(() => undefined)} aria-label={t("common.close")} className="flex size-8 shrink-0 items-center justify-center rounded-full text-muted-foreground hover:bg-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"><X className="size-4" aria-hidden="true" /></button>}
      </div>
    </div>
  );
}

function Waveform({ level }: { level: number }) {
  return <div className="flex h-6 shrink-0 items-center gap-0.5" aria-hidden="true">{Array.from({ length: 5 }).map((_, index) => <span key={index} className={cn("w-0.5 rounded-full transition-[height] duration-100 motion-reduce:transition-none", level > (index + 1) / 6 ? "bg-destructive" : "bg-border")} style={{ height: `${5 + index * 2}px` }} />)}</div>;
}

function formatTime(totalSeconds: number) {
  return `${Math.floor(totalSeconds / 60).toString().padStart(2, "0")}:${(totalSeconds % 60).toString().padStart(2, "0")}`;
}
