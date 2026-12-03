import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AudioLines, BookOpen, Check, Copy, Download, ExternalLink, FileText, Info, Languages, LoaderCircle, Mic,
  Palette, Plus, Search, ShieldCheck, Sparkles, Trash2, Upload, X,
} from "lucide-react";
import packageJson from "../../package.json";
import {
  api, events, type ApiStatus, type DictionaryEntry, type Mode, type PunctuationStyle, type Replacement, type Settings, type Snippet, type StorageStatus,
} from "../lib/api";
import { Textarea } from "./ui/textarea";
import { notify } from "../lib/notify";
import { localeOptions, localizeHotkey, translationTargets, dictationLanguages, type Locale, type TFunc } from "../i18n";
import { normalizeThemePreference, themeOptions, useTheme } from "../lib/theme";
import { duplicateHotkey, hotkeyOptions } from "../lib/hotkeys";
import { formatBytes, formatWhen } from "../lib/format";
import { TONE_PRESETS } from "../lib/tone-presets";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Switch } from "./ui/switch";
import { Checkbox } from "./ui/checkbox";
import { Badge } from "./ui/badge";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "./ui/dialog";
import { AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle } from "./ui/alert-dialog";
import { PageHeader } from "./app/PageHeader";
import LanguagePicker from "./LanguagePicker";
import ProviderProfiles from "./ProviderProfiles";
import { UpdatePanel } from "./UpdatePanel";
import { searchSettings, type SettingsSearchItem } from "../lib/settings-search";

type SearchIndexEntry = SettingsSearchItem & { element: HTMLElement };

interface Props {
  settings: Settings;
  apiStatus: ApiStatus;
  t: TFunc;
  locale: Locale;
  onSave: (settings: Settings) => Promise<void>;
  onError: (message: string) => void;
  onChanged: () => Promise<void>;
  onApiStatusChanged: () => Promise<void>;
  /** Section to open, e.g. "about" when the tray asks to show an update. */
  section?: { id: string; nonce: number } | null;
}

const NONE = "__none__";
const KEEP_ALIVE = "mt-0 data-[state=inactive]:hidden";

// Ready-made outlines for Notes mode, filled in the interface language so the
// sections match the notes the model writes.
const NOTES_PRESETS = [
  { label: "settings.notesPreset.meeting", value: "settings.notesPreset.meetingValue" },
  { label: "settings.notesPreset.standup", value: "settings.notesPreset.standupValue" },
  { label: "settings.notesPreset.interview", value: "settings.notesPreset.interviewValue" },
  { label: "settings.notesPreset.lecture", value: "settings.notesPreset.lectureValue" },
] as const;

export default function SettingsPanel({ settings, apiStatus, t, locale, onSave, onError, onChanged, onApiStatusChanged, section }: Props) {
  const [tab, setTab] = useState(section?.id ?? "general");
  useEffect(() => { if (section) setTab(section.id); }, [section]);
  const configurationChanged = async () => { await onChanged(); await onApiStatusChanged(); };
  const save = async (next: Settings) => {
    await onSave(next);
    notify.success(t("settings.savedToast"));
  };
  const sections = [
    { id: "general", label: t("settings.general"), icon: Palette },
    { id: "modes", label: t("settings.modes"), icon: Languages },
    { id: "providers", label: t("settings.providers"), icon: AudioLines },
    { id: "personalization", label: t("settings.personalization"), icon: BookOpen },
    { id: "privacy", label: t("settings.privacy"), icon: ShieldCheck },
    { id: "about", label: t("settings.about"), icon: Info },
  ];
  // Search reads the mounted panels instead of a hand-kept list, so a new
  // setting is discoverable as soon as it renders. Panels stay mounted, which
  // keeps the indexed elements alive while results are on screen.
  const [query, setQuery] = useState("");
  const panelRef = useRef<HTMLDivElement>(null);
  const [index, setIndex] = useState<SearchIndexEntry[]>([]);
  const buildIndex = useCallback(() => {
    const root = panelRef.current;
    if (!root) return;
    const seen = new Set<string>();
    const next: SearchIndexEntry[] = [];
    root.querySelectorAll<HTMLElement>("[data-setting]").forEach((element) => {
      const sectionId = element.closest<HTMLElement>("[data-section]")?.dataset.section ?? "general";
      const label = element.querySelector<HTMLElement>("[data-setting-label]")?.textContent?.trim() ?? "";
      const detail = element.textContent?.replace(/\s+/g, " ").trim() ?? "";
      if (!label || seen.has(`${sectionId}:${label}`)) return;
      seen.add(`${sectionId}:${label}`);
      next.push({ id: `${sectionId}:${label}`, label, detail, section: sectionId, element });
    });
    setIndex(next);
  }, []);
  useEffect(() => { buildIndex(); }, [buildIndex, settings]);
  useEffect(() => { if (query.trim()) buildIndex(); }, [buildIndex, query]);
  const results = useMemo(() => searchSettings(index, query), [index, query]);
  const jumpTo = (entry: SearchIndexEntry) => {
    setQuery("");
    setTab(entry.section);
    window.setTimeout(() => {
      entry.element.scrollIntoView({ block: "center", behavior: "smooth" });
      entry.element.classList.add("rounded-md", "ring-2", "ring-primary/40");
      window.setTimeout(() => entry.element.classList.remove("rounded-md", "ring-2", "ring-primary/40"), 1600);
    }, 80);
  };

  return (
    <>
      <PageHeader title={t("tab.settings")} />
      <div className="relative mb-4">
        <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
        <Input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            const first = results[0];
            if (event.key === "Enter" && first) { event.preventDefault(); jumpTo(first.item); }
            if (event.key === "Escape") setQuery("");
          }}
          placeholder={t("settings.searchPlaceholder")}
          aria-label={t("settings.search")}
          className="pl-9"
        />
      </div>
      {query.trim() !== "" && (
        <div className="mb-4 rounded-md border border-border bg-card p-2 shadow-sm" role="region" aria-label={t("settings.search")}>
          {results.length === 0 ? (
            <p className="px-2 py-1.5 text-sm text-muted-foreground">{t("settings.searchEmpty", { query: query.trim() })}</p>
          ) : (
            <ul className="max-h-80 overflow-y-auto">
              {results.map(({ item }) => (
                <li key={item.id}>
                  <button
                    type="button"
                    className="flex w-full items-center justify-between gap-3 rounded-sm px-2 py-1.5 text-left text-sm hover:bg-accent focus-visible:bg-accent focus-visible:outline-none"
                    onClick={() => jumpTo(item)}
                  >
                    <span className="truncate">{item.label}</span>
                    <span className="shrink-0 text-xs text-muted-foreground">{sections.find((entry) => entry.id === item.section)?.label ?? ""}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      <div ref={panelRef}>
      <Tabs value={tab} onValueChange={setTab} orientation="vertical" className="flex flex-col gap-6 md:flex-row">
        <TabsList className="flex h-auto w-full flex-row flex-wrap justify-start gap-1 bg-transparent p-0 md:w-44 md:flex-col md:items-stretch" aria-label={t("tab.settings")}>
          {sections.map(({ id, label, icon: Icon }) => (
            <TabsTrigger key={id} value={id} className="justify-start gap-2 text-muted-foreground hover:text-foreground data-[state=active]:bg-card data-[state=active]:text-foreground data-[state=active]:shadow-sm data-[state=active]:ring-1 data-[state=active]:ring-border">
              <Icon className="size-4" aria-hidden="true" />{label}
            </TabsTrigger>
          ))}
        </TabsList>
        <div className="min-w-0 flex-1">
          {/* Panels stay mounted so unsaved edits survive switching tabs. */}
          <TabsContent forceMount className={KEEP_ALIVE} value="general"><div data-section="general"><GeneralSettings settings={settings} t={t} onSave={save} onError={onError} /></div></TabsContent>
          <TabsContent forceMount className={KEEP_ALIVE} value="modes"><div data-section="modes"><ModeSettings settings={settings} locale={locale} t={t} onSave={save} onError={onError} /></div></TabsContent>
          <TabsContent forceMount className={`${KEEP_ALIVE} space-y-5`} value="providers">
            <div data-section="providers"><ProviderProfiles settings={settings} apiStatus={apiStatus} t={t} onChanged={configurationChanged} onError={onError} /></div>
          </TabsContent>
          <TabsContent forceMount className={KEEP_ALIVE} value="personalization"><div data-section="personalization"><PersonalizationSettings settings={settings} t={t} onSave={save} onError={onError} onChanged={configurationChanged} /></div></TabsContent>
          <TabsContent forceMount className={KEEP_ALIVE} value="privacy"><div data-section="privacy"><PrivacySettings settings={settings} locale={locale} t={t} onSave={save} onError={onError} /></div></TabsContent>
          <TabsContent forceMount className={KEEP_ALIVE} value="about"><div data-section="about"><AboutSettings settings={settings} locale={locale} t={t} onSave={onSave} onError={onError} /></div></TabsContent>
        </div>
      </Tabs>
      </div>
    </>
  );
}

function Section({ title, description, children, footer }: { title: string; description?: string; children: React.ReactNode; footer?: React.ReactNode }) {
  return (
    <section className="rounded-lg border border-border bg-card">
      <div className="border-b border-border p-5"><h2 className="text-base font-semibold">{title}</h2>{description && <p className="mt-1 text-sm leading-relaxed text-muted-foreground">{description}</p>}</div>
      <div className="space-y-5 p-5">{children}</div>
      {footer && <div className="flex justify-end border-t border-border p-4">{footer}</div>}
    </section>
  );
}

function GeneralSettings({ settings, t, onSave, onError }: Pick<Props, "settings" | "t" | "onSave" | "onError">) {
  const [ui, setUi] = useState(settings.ui);
  const [audio, setAudio] = useState(settings.audio);
  const [mics, setMics] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [testingMic, setTestingMic] = useState(false);
  const [micPeak, setMicPeak] = useState<number | null>(null);
  const [micFallback, setMicFallback] = useState<string | null>(null);
  useTheme(ui.theme);
  useEffect(() => { setUi(settings.ui); setAudio(settings.audio); }, [settings.ui, settings.audio]);
  const dirty = changed({ ui, audio }, { ui: settings.ui, audio: settings.audio });
  useEffect(() => { void api.listMics().then(setMics).catch(() => setMics([])); }, []);
  const save = async () => {
    setSaving(true);
    try { await onSave({ ...settings, ui, audio }); } catch (cause) { onError(String(cause)); } finally { setSaving(false); }
  };
  // Uses the draft device, not the saved one, so the user can try a microphone
  // before saving the change.
  const testMic = async () => {
    setTestingMic(true);
    setMicPeak(null);
    setMicFallback(null);
    try {
      const result = await api.micTest(audio.mic_device ?? null);
      setMicPeak(result.peak);
      setMicFallback(result.fell_back ? result.used_device ?? "" : null);
    } catch (cause) { onError(String(cause)); } finally { setTestingMic(false); }
  };
  return (
    <Section title={t("settings.general")} footer={<SaveBar saving={saving} dirty={dirty} t={t} onClick={() => void save()} />}>
      <Group title={t("settings.group.appearance")}>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("settings.language.interface")}>
            <Select value={ui.locale} onValueChange={(locale) => setUi({ ...ui, locale })}>
              <SelectTrigger><SelectValue /></SelectTrigger><SelectContent>{localeOptions.map((option) => <SelectItem key={option.value} value={option.value}>{t(option.label)}</SelectItem>)}</SelectContent>
            </Select>
          </Field>
          <Field label={t("settings.appearance.theme")} hint={normalizeThemePreference(ui.theme) === "system" ? t("settings.appearance.themeHint") : undefined}>
            <Select value={normalizeThemePreference(ui.theme)} onValueChange={(theme) => setUi({ ...ui, theme })}>
              <SelectTrigger><SelectValue /></SelectTrigger><SelectContent>{themeOptions.map((option) => <SelectItem key={option.value} value={option.value}>{t(option.label)}</SelectItem>)}</SelectContent>
            </Select>
          </Field>
        </div>
      </Group>
      <Group title={t("settings.group.audio")}>
        <Field label={t("settings.audio.mic")}>
          <Select value={audio.mic_device ?? "__default__"} onValueChange={(value) => setAudio({ ...audio, mic_device: value === "__default__" ? null : value })}>
            <SelectTrigger><SelectValue /></SelectTrigger><SelectContent><SelectItem value="__default__">{t("settings.audio.systemDefault")}</SelectItem>{mics.map((mic) => <SelectItem key={mic} value={mic}>{mic}</SelectItem>)}</SelectContent>
          </Select>
        </Field>
        <div className="space-y-1.5" data-setting>
          <div className="flex flex-wrap items-center gap-3">
            <Button type="button" variant="outline" size="sm" data-setting-label onClick={() => void testMic()} disabled={testingMic}>
              {testingMic ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Mic className="size-4" aria-hidden="true" />}
              {testingMic ? t("settings.micTestRunning") : t("settings.micTest")}
            </Button>
            {micPeak !== null && !testingMic && (
              <p role="status" className={`text-xs leading-relaxed ${micPeak > 0.05 ? "text-success" : micPeak > 0.005 ? "text-warning" : "text-destructive"}`}>
                {micPeak > 0.05 ? t("settings.micTestGood") : micPeak > 0.005 ? t("settings.micTestQuiet") : t("settings.micTestSilent")}
              </p>
            )}
          </div>
          {!testingMic && micFallback !== null && (
            <p role="status" className="text-xs leading-relaxed text-warning">
              {t("settings.micTestFallback", { device: micFallback || t("settings.audio.systemDefault") })}
            </p>
          )}
          <p className="text-xs leading-relaxed text-muted-foreground">{t("settings.micTestHint")}</p>
        </div>
        <ToggleRow label={t("settings.prewarm")} description={t("settings.prewarmHint")} checked={audio.prewarm ?? false} onChange={(checked) => setAudio({ ...audio, prewarm: checked })} />
        <Field label={t("settings.micBoost")} hint={t("settings.micBoostHint")}>
          <Select value={String(audio.input_gain_db ?? 0)} onValueChange={(value) => setAudio({ ...audio, input_gain_db: Number(value) })}>
            <SelectTrigger className="max-w-48"><SelectValue /></SelectTrigger>
            <SelectContent>
              <SelectItem value="0">{t("settings.micBoostOff")}</SelectItem>
              {[6, 12, 18].map((db) => <SelectItem key={db} value={String(db)}>{t("settings.micBoostDb", { n: db })}</SelectItem>)}
            </SelectContent>
          </Select>
        </Field>
        <ToggleRow label={t("settings.muteOutput")} description={t("settings.muteOutputHint")} checked={audio.mute_output_while_dictating} onChange={(checked) => setAudio({ ...audio, mute_output_while_dictating: checked })} />
        <ToggleRow label={t("settings.feedbackSounds")} description={t("settings.feedbackSoundsHint")} checked={audio.feedback_sounds ?? false} onChange={(checked) => setAudio({ ...audio, feedback_sounds: checked })} />
      </Group>
      <Group title={t("settings.group.window")}>
        <ToggleRow label={t("settings.closeToTray")} description={t("settings.closeToTrayHint")} checked={ui.close_to_tray ?? true} onChange={(checked) => setUi({ ...ui, close_to_tray: checked })} />
        <ToggleRow label={t("settings.launchAtLogin")} description={t("settings.launchAtLoginHint")} checked={ui.launch_at_login ?? false} onChange={(checked) => setUi({ ...ui, launch_at_login: checked })} />
      </Group>
    </Section>
  );
}

function ModeSettings({ settings, locale, t, onSave, onError }: Pick<Props, "settings" | "locale" | "t" | "onSave" | "onError">) {
  const [hotkey, setHotkey] = useState(settings.hotkey);
  const [resetOpen, setResetOpen] = useState(false);
  const [dictation, setDictation] = useState(settings.dictation);
  const [audio, setAudio] = useState(settings.audio);
  const [saving, setSaving] = useState(false);
  useEffect(() => { setHotkey(settings.hotkey); setDictation(settings.dictation); setAudio(settings.audio); }, [settings.hotkey, settings.dictation, settings.audio]);
  const dirty = changed({ hotkey, dictation, audio }, { hotkey: settings.hotkey, dictation: settings.dictation, audio: settings.audio });
  const duplicate = duplicateHotkey(hotkey);
  const duplicateError = duplicate ? t("settings.hotkeyDuplicate", { key: localizeHotkey(locale, duplicate) }) : undefined;
  // A hand-edited or legacy value (e.g. "en") must stay visible and selected
  // instead of silently rendering an empty picker.
  const savedLanguage = dictation.language && !dictationLanguages.some((language) => language.code === dictation.language) ? dictation.language : null;
  const save = async () => {
    if (duplicate) return;
    setSaving(true);
    try { await onSave({ ...settings, hotkey, dictation, audio: { ...audio, max_recording_seconds: clampNumber(audio.max_recording_seconds ?? 540, 60, 3600) } }); } catch (cause) { onError(String(cause)); } finally { setSaving(false); }
  };
  // Reset only fills the form; the Save button still applies it, so unsaved
  // edits elsewhere on the page are not silently thrown away.
  const resetHotkeys = async () => {
    try {
      setHotkey(await api.defaultHotkeys());
      setResetOpen(false);
    } catch (cause) { onError(String(cause)); }
  };
  return (
    <Section title={t("settings.modes")} footer={<SaveBar saving={saving} dirty={dirty && !duplicate} t={t} onClick={() => void save()} />}>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label={t("settings.defaultMode")}>
          <Select value={dictation.default_mode ?? "dictate"} onValueChange={(value) => setDictation({ ...dictation, default_mode: value as Mode })}>
            <SelectTrigger><SelectValue /></SelectTrigger><SelectContent><SelectItem value="dictate">{t("home.mode.dictate")}</SelectItem><SelectItem value="translate">{t("home.mode.translate")}</SelectItem><SelectItem value="edit_selection">{t("home.mode.edit_selection")}</SelectItem><SelectItem value="ask">{t("home.mode.ask")}</SelectItem><SelectItem value="notes">{t("home.mode.notes")}</SelectItem></SelectContent>
          </Select>
        </Field>
        <Field label={t("settings.translationTarget")}>
          <LanguagePicker
            value={dictation.translate_target}
            options={translationTargets(dictation.translate_target).map((language) => ({ value: language, label: language }))}
            onChange={(value) => setDictation({ ...dictation, translate_target: value })}
            label={t("settings.translationTarget")}
            placeholder={t("languagePicker.search")}
            emptyLabel={t("languagePicker.empty")}
          />
        </Field>
      </div>
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label={t("settings.language.dictation")} hint={t("settings.language.dictationHint")}>
          <LanguagePicker
            value={dictation.language ?? "auto"}
            options={[
              { value: "auto", label: t("settings.language.auto") },
              ...(savedLanguage ? [{ value: savedLanguage, label: savedLanguage }] : []),
              ...dictationLanguages.map((language) => ({ value: language.code, label: language.native })),
            ]}
            onChange={(value) => setDictation({ ...dictation, language: value === "auto" ? null : value })}
            label={t("settings.language.dictation")}
            placeholder={t("languagePicker.search")}
            emptyLabel={t("languagePicker.empty")}
          />
        </Field>
      </div>
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <HotkeyField label={t("hotkey.title")} value={hotkey.dictate} locale={locale} t={t} error={duplicate === hotkey.dictate ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, dictate: value })} />
        <HotkeyField label={t("settings.dictateAltHotkey")} value={hotkey.dictate_alt ?? NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.dictate_alt ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, dictate_alt: value === NONE ? null : value })} optional />
        <HotkeyField label={t("settings.translateHotkey")} value={hotkey.translate || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.translate ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, translate: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.editHotkey")} value={hotkey.edit_selection || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.edit_selection ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, edit_selection: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.askHotkey")} value={hotkey.ask || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.ask ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, ask: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.notesHotkey")} value={hotkey.notes || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.notes ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, notes: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.translateSelectionHotkey")} value={hotkey.translate_selection || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.translate_selection ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, translate_selection: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.undoHotkey")} value={hotkey.undo || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.undo ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, undo: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.insertLastHotkey")} value={hotkey.insert_last || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.insert_last ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, insert_last: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.learnSelectionHotkey")} value={hotkey.learn_selection || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.learn_selection ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, learn_selection: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.recentsHotkey")} value={hotkey.recents || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.recents ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, recents: value === NONE ? "" : value })} optional />
        <HotkeyField label={t("settings.pauseHotkey")} value={hotkey.pause || NONE} locale={locale} t={t} error={duplicate && duplicate === hotkey.pause ? duplicateError : undefined} onChange={(value) => setHotkey({ ...hotkey, pause: value === NONE ? "" : value })} optional />
      </div>
      <div className="flex justify-end">
        <Button type="button" variant="ghost" size="sm" onClick={() => setResetOpen(true)}>{t("settings.hotkeyReset")}</Button>
      </div>
      <AlertDialog open={resetOpen} onOpenChange={setResetOpen}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{t("settings.hotkeyReset")}</AlertDialogTitle>
            <AlertDialogDescription>{t("settings.hotkeyResetHint")}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel>
            <AlertDialogAction onClick={() => void resetHotkeys()}>{t("settings.hotkeyResetConfirm")}</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <ToggleRow label={t("hotkey.smart")} description={t("hotkey.hint.smart")} checked={hotkey.smart_gestures} onChange={(checked) => setHotkey({ ...hotkey, smart_gestures: checked })} />
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label={t("settings.maxRecording")} hint={t("settings.maxRecordingHint")}>
          <div className="relative max-w-48">
            <Input type="number" min={60} max={3600} step={30} className="pr-12" value={audio.max_recording_seconds ?? 540} onChange={(event) => setAudio({ ...audio, max_recording_seconds: Number(event.target.value) })} />
            <span className="pointer-events-none absolute right-3 top-1/2 -translate-y-1/2 text-xs text-muted-foreground">{t("settings.secondsSuffix")}</span>
          </div>
        </Field>
        <Field label={t("settings.autoStop")} hint={t("settings.autoStopHint")}>
          <Select value={String(audio.auto_stop_silence_seconds ?? "off")} onValueChange={(value) => setAudio({ ...audio, auto_stop_silence_seconds: value === "off" ? null : Number(value) })}>
            <SelectTrigger className="max-w-48"><SelectValue /></SelectTrigger>
            <SelectContent>
              <SelectItem value="off">{t("settings.autoStopOff")}</SelectItem>
              {[2, 3, 5, 8].map((seconds) => <SelectItem key={seconds} value={String(seconds)}>{t("settings.autoStopSeconds", { seconds })}</SelectItem>)}
            </SelectContent>
          </Select>
        </Field>
      </div>
      <ToggleRow label={t("settings.behavior.cleanup")} description={t("settings.behavior.cleanupOn")} checked={dictation.cleanup_enabled} onChange={(checked) => setDictation({ ...dictation, cleanup_enabled: checked })} />
      <ToggleRow label={t("settings.behavior.preserve")} checked={dictation.preserve_wording} disabled={!dictation.cleanup_enabled} onChange={(checked) => setDictation({ ...dictation, preserve_wording: checked })} />
      <ToggleRow label={t("settings.behavior.noLists")} checked={dictation.no_list_formatting} disabled={!dictation.cleanup_enabled} onChange={(checked) => setDictation({ ...dictation, no_list_formatting: checked })} />
      <Field label={t("settings.customInstruction")} hint={t("settings.customInstructionHint")}>
        <Textarea
          rows={2}
          maxLength={400}
          value={dictation.custom_instruction ?? ""}
          placeholder={t("settings.customInstructionPlaceholder")}
          onChange={(event) => setDictation({ ...dictation, custom_instruction: event.target.value })}
        />
      </Field>
      <Field label={t("settings.notesTemplate")} hint={t("settings.notesTemplateHint")}>
        <Textarea
          rows={3}
          maxLength={1000}
          value={dictation.notes_template ?? ""}
          placeholder={t("settings.notesTemplatePlaceholder")}
          aria-label={t("settings.notesTemplate")}
          onChange={(event) => setDictation({ ...dictation, notes_template: event.target.value })}
        />
      </Field>
      {/* One-click outlines for the notes people actually dictate; the textarea
          above stays the source of truth and can still be edited freely. */}
      <div className="flex flex-wrap items-center gap-2">
        {NOTES_PRESETS.map((preset) => (
          <Button
            key={preset.label}
            type="button"
            size="sm"
            variant={dictation.notes_template === t(preset.value) ? "secondary" : "outline"}
            onClick={() => setDictation({ ...dictation, notes_template: t(preset.value) })}
          >
            {t(preset.label)}
          </Button>
        ))}
        {(dictation.notes_template ?? "") !== "" && (
          <Button type="button" size="sm" variant="ghost" onClick={() => setDictation({ ...dictation, notes_template: "" })}>
            {t("settings.notesPreset.clear")}
          </Button>
        )}
      </div>
      <ToggleRow label={t("settings.clipboardAsk")} description={t("settings.clipboardAskHint")} checked={dictation.clipboard_context ?? false} onChange={(checked) => setDictation({ ...dictation, clipboard_context: checked })} />
      <ToggleRow label={t("settings.copyOnly")} description={t("settings.copyOnlyHint")} checked={dictation.copy_only ?? false} onChange={(checked) => setDictation({ ...dictation, copy_only: checked })} />
      <Group title={t("settings.group.output")}>
        <ToggleRow label={t("settings.cjkSpacing")} description={t("settings.cjkSpacingHint")} checked={dictation.cjk_spacing ?? false} onChange={(checked) => setDictation({ ...dictation, cjk_spacing: checked })} />
        <ToggleRow label={t("settings.dropPeriod")} description={t("settings.dropPeriodHint")} checked={dictation.drop_trailing_period ?? false} onChange={(checked) => setDictation({ ...dictation, drop_trailing_period: checked })} />
        <ToggleRow label={t("settings.voiceCommands")} description={t("settings.voiceCommandsHint")} checked={dictation.voice_commands ?? true} onChange={(checked) => setDictation({ ...dictation, voice_commands: checked })} />
        <ToggleRow label={t("settings.spokenPunctuation")} description={t("settings.spokenPunctuationHint")} checked={dictation.spoken_punctuation ?? false} onChange={(checked) => setDictation({ ...dictation, spoken_punctuation: checked })} />
        <Field label={t("settings.punctuation")} hint={t("settings.punctuationHint")}>
          <Select value={dictation.punctuation_style ?? "keep"} onValueChange={(value) => setDictation({ ...dictation, punctuation_style: value as PunctuationStyle })}>
            <SelectTrigger className="max-w-72"><SelectValue /></SelectTrigger><SelectContent><SelectItem value="keep">{t("settings.punctuation.keep")}</SelectItem><SelectItem value="cjk_full_width">{t("settings.punctuation.cjkFull")}</SelectItem><SelectItem value="half_width">{t("settings.punctuation.half")}</SelectItem></SelectContent>
          </Select>
        </Field>
      </Group>
    </Section>
  );
}

function PersonalizationSettings({ settings, t, onSave, onError, onChanged }: Pick<Props, "settings" | "t" | "onSave" | "onError" | "onChanged">) {
  const [dictation, setDictation] = useState(settings.dictation);
  const [entries, setEntries] = useState<DictionaryEntry[]>([]);
  const [term, setTerm] = useState("");
  const [termFilter, setTermFilter] = useState("");
  const [termSort, setTermSort] = useState<"usage" | "az">("usage");
  // Apps the user has actually dictated in, so a new app rule can be picked
  // instead of guessing the foreground app's exact name.
  const [knownApps, setKnownApps] = useState<string[]>([]);
  const [renameEntry, setRenameEntry] = useState<DictionaryEntry | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => setDictation(settings.dictation), [settings.dictation]);
  const dirty = changed(dictation, settings.dictation);
  const loadDictionary = useCallback(async () => { try { setEntries(await api.dictionaryList()); } catch (cause) { onError(String(cause)); } }, [onError]);
  useEffect(() => { void loadDictionary(); }, [loadDictionary]);
  useEffect(() => {
    let cancelled = false;
    api.historyApps()
      .then((apps) => { if (!cancelled) setKnownApps(apps); })
      .catch(() => {});
    return () => { cancelled = true; };
  }, []);
  // "Add" inserts an empty rule, and the backend rejects a rule without an app,
  // so a blank row made every save of this page fail. Drop fully blank rows;
  // a style without an app is flagged instead of silently discarded.
  const hasAppRuleConfig = (tone: (typeof dictation.app_tones)[number]) => (
    tone.style.trim() !== ""
    || tone.skip_cleanup === true
    || tone.disabled === true
    || tone.skip_history === true
    || tone.press_enter === true
    || tone.copy_only != null
    || tone.cjk_spacing != null
    || tone.drop_trailing_period != null
    || tone.language != null
    || tone.punctuation_style != null
    || tone.mode != null
    || tone.translate_target != null
  );
  const toneMissingApp = dictation.app_tones.some((tone) => tone.app.trim() === "" && hasAppRuleConfig(tone));
  const save = async () => {
    if (toneMissingApp) return;
    setSaving(true);
    try {
      await onSave({ ...settings, dictation: { ...settings.dictation, default_tone: dictation.default_tone, auto_learn_terms: dictation.auto_learn_terms, app_tones: dictation.app_tones.filter((tone) => tone.app.trim() !== "") } });
    } catch (cause) { onError(String(cause)); } finally { setSaving(false); }
  };
  const add = async () => {
    if (!term.trim()) return;
    try {
      let latest = entries;
      // One field, several terms: "OpenAI, Claude, VS Code" is a single action.
      for (const value of term.split(/[\n,，、;；]+/).map((item) => item.trim()).filter(Boolean)) {
        latest = await api.dictionaryAdd(value);
      }
      setEntries(latest);
      setTerm("");
    } catch (cause) { onError(String(cause)); }
  };
  const rename = async () => { if (!renameEntry || !renameValue.trim()) return; try { setEntries(await api.dictionaryRename(renameEntry.term, renameValue.trim())); setRenameEntry(null); } catch (cause) { onError(String(cause)); } };
  const remove = async (entry: DictionaryEntry) => { try { setEntries(await api.dictionaryRemove(entry.term)); } catch (cause) { onError(String(cause)); } };
  // One term per line (optional ", 3" hit count); duplicates keep the local
  // spelling, so importing the same file twice is harmless.
  const importTerms = async () => {
    try {
      const result = await api.dictionaryImport();
      setEntries(result.entries);
      if (result.added > 0) notify.success(t("settings.dictionaryImported", { n: result.added }));
    } catch (cause) { onError(String(cause)); }
  };
  const exportTerms = async () => {
    try {
      if (await api.dictionaryExport()) notify.success(t("settings.dictionaryExported"));
    } catch (cause) { onError(String(cause)); }
  };
  const addTone = () => setDictation({ ...dictation, app_tones: [...dictation.app_tones, { app: "", style: "" }] });
  const updateTone = (index: number, patch: Partial<(typeof dictation.app_tones)[number]>) => setDictation({ ...dictation, app_tones: dictation.app_tones.map((tone, i) => i === index ? { ...tone, ...patch } : tone) });
  const termNeedle = termFilter.trim().toLowerCase();
  const shownTerms = entries.filter((entry) => entry.term.toLowerCase().includes(termNeedle));
  // The backend ranks by use; A–Z is for finding a spelling you already know.
  const visibleTerms = termSort === "az"
    ? [...shownTerms].sort((a, b) => a.term.localeCompare(b.term, undefined, { sensitivity: "base" }))
    : shownTerms;
  // Recent apps first, then names already typed into other rules, so switching
  // an existing rule also suggests the apps it lives next to.
  const appSuggestions = [...new Set([...knownApps, ...dictation.app_tones.map((tone) => tone.app.trim())].filter(Boolean))];
  return (
    <div className="space-y-5">
      <Section title={t("settings.tone")} footer={<SaveBar saving={saving} dirty={dirty && !toneMissingApp} t={t} onClick={() => void save()} />}>
        <Field label={t("settings.defaultTone")}><Input value={dictation.default_tone ?? ""} onChange={(event) => setDictation({ ...dictation, default_tone: event.target.value })} placeholder={t("settings.stylePlaceholder")} /></Field>
        <div className="flex flex-wrap gap-2">
          {TONE_PRESETS.map((preset) => (
            <Button key={preset.key} type="button" size="sm" variant={dictation.default_tone === preset.value ? "secondary" : "outline"} onClick={() => setDictation({ ...dictation, default_tone: preset.value })}>{t(preset.key)}</Button>
          ))}
          {(dictation.default_tone ?? "").trim() !== "" && <Button type="button" size="sm" variant="ghost" onClick={() => setDictation({ ...dictation, default_tone: "" })}>{t("settings.tonePreset.clear")}</Button>}
        </div>
        <div className="space-y-3">
          <div className="flex items-center justify-between gap-3"><h3 className="text-sm font-medium">{t("settings.appTone")}</h3><Button type="button" variant="outline" size="sm" onClick={addTone}><Plus className="size-4" aria-hidden="true" />{t("common.add")}</Button></div>
          {appSuggestions.length > 0 && <>
            <datalist id="app-tone-suggestions">{appSuggestions.map((name) => <option key={name} value={name} />)}</datalist>
            <p className="text-xs text-muted-foreground">{t("settings.appToneSuggestHint")}</p>
          </>}
          {toneMissingApp && <p className="text-xs text-destructive" role="alert">{t("settings.appToneMissingApp")}</p>}
          {dictation.app_tones.map((tone, index) => (
            <div key={index} className="space-y-2 rounded-md border border-border p-3">
              <div className="flex flex-wrap items-end gap-2">
                <Field label={t("settings.appTonePlaceholder")}><Input value={tone.app} list="app-tone-suggestions" aria-invalid={tone.app.trim() === "" && hasAppRuleConfig(tone) ? true : undefined} onChange={(event) => updateTone(index, { app: event.target.value })} /></Field>
                <Field label={t("settings.stylePlaceholder")}><Input value={tone.style} onChange={(event) => updateTone(index, { style: event.target.value })} /></Field>
                <label className="flex h-9 items-center gap-2 whitespace-nowrap text-sm">
                  <Checkbox checked={tone.skip_cleanup === true} onCheckedChange={(checked) => updateTone(index, { skip_cleanup: checked === true })} aria-label={t("settings.appToneSkipCleanup")} />
                  {t("settings.appToneSkipCleanup")}
                </label>
                <label className="flex h-9 items-center gap-2 whitespace-nowrap text-sm" title={t("settings.appToneDisabledHint")}>
                  <Checkbox checked={tone.disabled === true} onCheckedChange={(checked) => updateTone(index, { disabled: checked === true })} aria-label={t("settings.appToneDisabled")} />
                  {t("settings.appToneDisabled")}
                </label>
                <label className="flex h-9 items-center gap-2 whitespace-nowrap text-sm" title={t("settings.appToneSkipHistoryHint")}>
                  <Checkbox checked={tone.skip_history === true} onCheckedChange={(checked) => updateTone(index, { skip_history: checked === true })} aria-label={t("settings.appToneSkipHistory")} />
                  {t("settings.appToneSkipHistory")}
                </label>
                <label className="flex h-9 items-center gap-2 whitespace-nowrap text-sm" title={t("settings.appTonePressEnterHint")}>
                  <Checkbox checked={tone.press_enter === true} onCheckedChange={(checked) => updateTone(index, { press_enter: checked === true })} aria-label={t("settings.appTonePressEnter")} />
                  {t("settings.appTonePressEnter")}
                </label>
                <Button type="button" variant="ghost" size="icon" aria-label={t("common.delete")} onClick={() => setDictation({ ...dictation, app_tones: dictation.app_tones.filter((_, i) => i !== index) })}><X className="size-4" /></Button>
              </div>
              <div className="flex flex-wrap items-end gap-2">
                <Field label={t("settings.appToneSpacing")}>
                  <Select value={triState(tone.cjk_spacing)} onValueChange={(value) => updateTone(index, { cjk_spacing: value === "follow" ? null : value === "on" })}>
                    <SelectTrigger className="w-44" aria-label={t("settings.appToneSpacing")}><SelectValue /></SelectTrigger>
                    <SelectContent><SelectItem value="follow">{t("settings.appToneFollowGlobal")}</SelectItem><SelectItem value="on">{t("settings.appToneSpacing.on")}</SelectItem><SelectItem value="off">{t("settings.appToneSpacing.off")}</SelectItem></SelectContent>
                  </Select>
                </Field>
                <Field label={t("settings.appTonePeriod")}>
                  <Select value={triState(tone.drop_trailing_period)} onValueChange={(value) => updateTone(index, { drop_trailing_period: value === "follow" ? null : value === "on" })}>
                    <SelectTrigger className="w-44" aria-label={t("settings.appTonePeriod")}><SelectValue /></SelectTrigger>
                    <SelectContent><SelectItem value="follow">{t("settings.appToneFollowGlobal")}</SelectItem><SelectItem value="on">{t("settings.appTonePeriod.drop")}</SelectItem><SelectItem value="off">{t("settings.appTonePeriod.keep")}</SelectItem></SelectContent>
                  </Select>
                </Field>
                <Field label={t("settings.appToneLanguage")}>
                  <LanguagePicker
                    className="w-48"
                    value={tone.language === "auto" ? "auto" : tone.language ?? "follow"}
                    options={[
                      { value: "follow", label: t("settings.appToneFollowGlobal") },
                      { value: "auto", label: t("settings.language.auto") },
                      ...(tone.language && tone.language !== "auto" && !dictationLanguages.some((language) => language.code === tone.language)
                        ? [{ value: tone.language, label: tone.language }]
                        : []),
                      ...dictationLanguages.map((language) => ({ value: language.code, label: language.native })),
                    ]}
                    onChange={(value) => updateTone(index, { language: value === "follow" ? null : value })}
                    label={t("settings.appToneLanguage")}
                    placeholder={t("languagePicker.search")}
                    emptyLabel={t("languagePicker.empty")}
                  />
                </Field>
                <Field label={t("settings.appTonePunctuation")}>
                  <Select value={tone.punctuation_style ?? "follow"} onValueChange={(value) => updateTone(index, { punctuation_style: value === "follow" ? null : value as PunctuationStyle })}>
                    <SelectTrigger className="w-48" aria-label={t("settings.appTonePunctuation")}><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="follow">{t("settings.appToneFollowGlobal")}</SelectItem>
                      <SelectItem value="keep">{t("settings.punctuation.keep")}</SelectItem>
                      <SelectItem value="cjk_full_width">{t("settings.punctuation.cjkFull")}</SelectItem>
                      <SelectItem value="half_width">{t("settings.punctuation.half")}</SelectItem>
                    </SelectContent>
                  </Select>
                </Field>
                <Field label={t("settings.appToneDelivery")}>
                  <Select value={triState(tone.copy_only)} onValueChange={(value) => updateTone(index, { copy_only: value === "follow" ? null : value === "on" })}>
                    <SelectTrigger className="w-44" aria-label={t("settings.appToneDelivery")}><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="follow">{t("settings.appToneFollowGlobal")}</SelectItem>
                      <SelectItem value="on">{t("settings.appToneDelivery.copy")}</SelectItem>
                      <SelectItem value="off">{t("settings.appToneDelivery.type")}</SelectItem>
                    </SelectContent>
                  </Select>
                </Field>
                <Field label={t("settings.appToneMode")}>
                  <Select value={tone.mode ?? "follow"} onValueChange={(value) => updateTone(index, { mode: value === "follow" ? null : value as Mode })}>
                    <SelectTrigger className="w-44" aria-label={t("settings.appToneMode")}><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="follow">{t("settings.appToneFollowGlobal")}</SelectItem>
                      <SelectItem value="dictate">{t("home.mode.dictate")}</SelectItem>
                      <SelectItem value="notes">{t("home.mode.notes")}</SelectItem>
                      <SelectItem value="translate">{t("home.mode.translate")}</SelectItem>
                      <SelectItem value="ask">{t("home.mode.ask")}</SelectItem>
                    </SelectContent>
                  </Select>
                </Field>
                <Field label={t("settings.appToneTranslate")}>
                  <LanguagePicker
                    className="w-48"
                    value={tone.translate_target ?? "follow"}
                    options={[
                      { value: "follow", label: t("settings.appToneFollowGlobal") },
                      ...translationTargets(tone.translate_target ?? dictation.translate_target).map((language) => ({ value: language, label: language })),
                    ]}
                    onChange={(value) => updateTone(index, { translate_target: value === "follow" ? null : value })}
                    label={t("settings.appToneTranslate")}
                    placeholder={t("languagePicker.search")}
                    emptyLabel={t("languagePicker.empty")}
                  />
                </Field>
              </div>
            </div>
          ))}
        </div>
      </Section>
      <PersonalizationPack settings={settings} t={t} onError={onError} onChanged={onChanged} />
      <SnippetSettings settings={settings} t={t} onSave={onSave} onError={onError} />
      <ReplacementSettings settings={settings} t={t} onSave={onSave} onError={onError} />
      <PreviewSettings t={t} onError={onError} />
      <Section title={t("settings.dictionary")} description={t("settings.dictionaryHint")} footer={<SaveBar saving={saving} dirty={dirty && !toneMissingApp} t={t} onClick={() => void save()} />}>
        <ToggleRow label={t("settings.autoLearn")} description={t("settings.autoLearnHint")} checked={dictation.auto_learn_terms ?? false} onChange={(checked) => setDictation({ ...dictation, auto_learn_terms: checked })} />
        <div className="flex flex-wrap items-start gap-2">
          <form className="flex min-w-48 flex-1 gap-2" onSubmit={(event) => { event.preventDefault(); void add(); }}><Input value={term} onChange={(event) => setTerm(event.target.value)} placeholder={t("settings.dictionaryPlaceholder")} /><Button type="submit" disabled={!term.trim()}><Plus className="size-4" aria-hidden="true" />{t("common.add")}</Button></form>
          <Button type="button" variant="outline" size="sm" className="mt-0.5" title={t("settings.dictionaryImportHint")} onClick={() => void importTerms()}><Upload className="size-4" aria-hidden="true" />{t("settings.dictionaryImport")}</Button>
          <Button type="button" variant="outline" size="sm" className="mt-0.5" onClick={() => void exportTerms()} disabled={entries.length === 0}><Download className="size-4" aria-hidden="true" />{t("settings.dictionaryExport")}</Button>
        </div>
        {entries.length === 0 ? <p className="text-sm text-muted-foreground">{t("profiles.empty")}</p> : <>
          <div className="flex flex-wrap items-center gap-2">
            <Input value={termFilter} onChange={(event) => setTermFilter(event.target.value)} placeholder={t("settings.dictionaryFilter")} aria-label={t("settings.dictionaryFilter")} className="max-w-72" />
            {termFilter !== "" && <Button type="button" variant="ghost" size="sm" onClick={() => setTermFilter("")}><X className="size-3.5" aria-hidden="true" />{t("common.clearFilters")}</Button>}
            {entries.length > 1 && (
              <Button type="button" variant="outline" size="sm" aria-label={t("settings.dictionarySort")} onClick={() => setTermSort(termSort === "usage" ? "az" : "usage")}>
                {termSort === "usage" ? t("settings.dictionarySortUsage") : t("settings.dictionarySortAz")}
              </Button>
            )}
          </div>
          {visibleTerms.length === 0
            ? <p className="text-sm text-muted-foreground">{t("settings.dictionaryNoMatch")}</p>
            : <ul className="divide-y divide-border rounded-md border border-border">{visibleTerms.map((entry) => <li key={entry.term} className="flex items-center justify-between gap-3 px-3 py-2.5 text-sm"><span className="flex min-w-0 items-center gap-2"><span className="truncate">{entry.term}</span>{(entry.hits ?? 0) > 1 && <span className="shrink-0 text-xs text-muted-foreground" title={t("settings.dictionaryHits", { n: entry.hits ?? 0 })}>{entry.hits}×</span>}</span><div className="flex gap-1"><Button type="button" variant="ghost" size="sm" onClick={() => { setRenameEntry(entry); setRenameValue(entry.term); }}>{t("common.rename")}</Button><Button type="button" variant="ghost" size="icon" aria-label={`${t("common.delete")} ${entry.term}`} onClick={() => void remove(entry)}><Trash2 className="size-4" /></Button></div></li>)}</ul>}
        </>}
      </Section>
      <Dialog open={renameEntry !== null} onOpenChange={(open) => !open && setRenameEntry(null)}><DialogContent><DialogHeader><DialogTitle>{t("common.rename")}</DialogTitle><DialogDescription>{renameEntry?.term}</DialogDescription></DialogHeader><Input value={renameValue} onChange={(event) => setRenameValue(event.target.value)} /><DialogFooter><Button type="button" variant="outline" onClick={() => setRenameEntry(null)}>{t("common.cancel")}</Button><Button type="button" onClick={() => void rename()} disabled={!renameValue.trim()}>{t("common.save")}</Button></DialogFooter></DialogContent></Dialog>
    </div>
  );
}

function SnippetSettings({ settings, t, onSave, onError }: Pick<Props, "settings" | "t" | "onSave" | "onError">) {
  const saved = settings.dictation.snippets ?? [];
  const [snippets, setSnippets] = useState<Snippet[]>(saved);
  const [saving, setSaving] = useState(false);
  useEffect(() => setSnippets(settings.dictation.snippets ?? []), [settings.dictation.snippets]);
  // Fully blank rows (from "Add") are dropped on save; half-filled ones block it.
  const kept = snippets.filter((snippet) => snippet.trigger.trim() !== "" || snippet.text.trim() !== "");
  const incomplete = kept.some((snippet) => snippet.trigger.trim() === "" || snippet.text.trim() === "");
  const cues = kept.map((snippet) => snippet.trigger.trim().toLowerCase());
  const duplicate = cues.some((cue, index) => cue !== "" && cues.indexOf(cue) !== index);
  const dirty = changed(snippets, saved);
  const save = async () => {
    if (incomplete || duplicate) return;
    setSaving(true);
    try {
      await onSave({ ...settings, dictation: { ...settings.dictation, snippets: kept.map((snippet) => ({ trigger: snippet.trigger.trim(), text: snippet.text })) } });
    } catch (cause) { onError(String(cause)); } finally { setSaving(false); }
  };
  const update = (index: number, patch: Partial<Snippet>) => setSnippets(snippets.map((snippet, i) => i === index ? { ...snippet, ...patch } : snippet));
  return (
    <Section title={t("settings.snippets")} description={t("settings.snippetsHint")} footer={<SaveBar saving={saving} dirty={dirty && !incomplete && !duplicate} t={t} onClick={() => void save()} />}>
      <div className="flex justify-end"><Button type="button" variant="outline" size="sm" onClick={() => setSnippets([...snippets, { trigger: "", text: "" }])}><Plus className="size-4" aria-hidden="true" />{t("common.add")}</Button></div>
      {incomplete && <p className="text-xs text-destructive" role="alert">{t("settings.snippetIncomplete")}</p>}
      {duplicate && <p className="text-xs text-destructive" role="alert">{t("settings.snippetDuplicate")}</p>}
      {snippets.length === 0 ? <p className="text-sm text-muted-foreground">{t("profiles.empty")}</p> : snippets.map((snippet, index) => (
        <div key={index} className="flex flex-wrap items-start gap-2">
          <div className="w-full sm:w-48"><Field label={t("settings.snippetCue")}><Input value={snippet.trigger} maxLength={80} onChange={(event) => update(index, { trigger: event.target.value })} /></Field></div>
          <Field label={t("settings.snippetText")}><Textarea value={snippet.text} rows={2} maxLength={4000} onChange={(event) => update(index, { text: event.target.value })} /></Field>
          <Button type="button" variant="ghost" size="icon" className="mt-6" aria-label={t("common.delete")} onClick={() => setSnippets(snippets.filter((_, i) => i !== index))}><X className="size-4" /></Button>
        </div>
      ))}
    </Section>
  );
}

/** Deterministic find-and-replace rules applied to every dictated result. */
function ReplacementSettings({ settings, t, onSave, onError }: Pick<Props, "settings" | "t" | "onSave" | "onError">) {
  const saved = settings.dictation.replacements ?? [];
  const [rules, setRules] = useState<Replacement[]>(saved);
  const [saving, setSaving] = useState(false);
  useEffect(() => setRules(settings.dictation.replacements ?? []), [settings.dictation.replacements]);
  // A row with a replacement but no search text cannot do anything; blank
  // rows from "Add" are dropped instead of blocking the save.
  const kept = rules.filter((rule) => rule.from.trim() !== "" || rule.to !== "");
  const incomplete = kept.some((rule) => rule.from.trim() === "");
  const sources = kept.map((rule) => rule.from.trim().toLowerCase());
  const duplicate = sources.some((source, index) => source !== "" && sources.indexOf(source) !== index);
  const dirty = changed(rules, saved);
  const save = async () => {
    if (incomplete || duplicate) return;
    setSaving(true);
    try {
      await onSave({ ...settings, dictation: { ...settings.dictation, replacements: kept.map((rule) => ({ from: rule.from.trim(), to: rule.to })) } });
    } catch (cause) { onError(String(cause)); } finally { setSaving(false); }
  };
  const update = (index: number, patch: Partial<Replacement>) => setRules(rules.map((rule, i) => i === index ? { ...rule, ...patch } : rule));
  return (
    <Section title={t("settings.replacements")} description={t("settings.replacementsHint")} footer={<SaveBar saving={saving} dirty={dirty && !incomplete && !duplicate} t={t} onClick={() => void save()} />}>
      <div className="flex justify-end"><Button type="button" variant="outline" size="sm" onClick={() => setRules([...rules, { from: "", to: "" }])}><Plus className="size-4" aria-hidden="true" />{t("common.add")}</Button></div>
      {incomplete && <p className="text-xs text-destructive" role="alert">{t("settings.replacementIncomplete")}</p>}
      {duplicate && <p className="text-xs text-destructive" role="alert">{t("settings.replacementDuplicate")}</p>}
      {rules.length === 0 ? <p className="text-sm text-muted-foreground">{t("profiles.empty")}</p> : rules.map((rule, index) => (
        <div key={index} className="flex flex-wrap items-start gap-2">
          <div className="w-full sm:w-56"><Field label={t("settings.replacementFrom")}><Input value={rule.from} maxLength={200} onChange={(event) => update(index, { from: event.target.value })} /></Field></div>
          <Field label={t("settings.replacementTo")} hint={t("settings.replacementEmptyHint")}><Input value={rule.to} maxLength={4000} onChange={(event) => update(index, { to: event.target.value })} /></Field>
          <Button type="button" variant="ghost" size="icon" className="mt-6" aria-label={t("common.delete")} onClick={() => setRules(rules.filter((_, i) => i !== index))}><X className="size-4" /></Button>
        </div>
      ))}
    </Section>
  );
}

/**
 * A pack of the three personalization lists, so a careful setup (phrases,
 * replacement rules, app rules) can move to another machine or be shared. The
 * full settings export also exists, but it carries providers and preferences;
 * this file is only the personalization.
 */
function PersonalizationPack({ settings, t, onError, onChanged }: Pick<Props, "settings" | "t" | "onError" | "onChanged">) {
  const [busy, setBusy] = useState<"export" | "import" | null>(null);
  const empty = (settings.dictation.snippets ?? []).length === 0
    && (settings.dictation.replacements ?? []).length === 0
    && settings.dictation.app_tones.length === 0;
  const exportPack = async () => {
    setBusy("export");
    try {
      if (await api.exportPersonalization()) notify.success(t("settings.personalizationExported"));
    } catch (cause) { onError(String(cause)); } finally { setBusy(null); }
  };
  const importPack = async () => {
    setBusy("import");
    try {
      const summary = await api.importPersonalization();
      if (summary) {
        notify.success(t("settings.personalizationImported", {
          snippets: summary.snippets, replacements: summary.replacements, rules: summary.app_rules,
        }));
        await onChanged();
      }
    } catch (cause) { onError(String(cause)); } finally { setBusy(null); }
  };
  return (
    <Section title={t("settings.personalizationPack")} description={t("settings.personalizationPackHint")}>
      <div className="flex flex-wrap gap-2">
        <Button type="button" variant="outline" size="sm" onClick={() => void exportPack()} disabled={busy !== null || empty}>
          {busy === "export" ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Download className="size-4" aria-hidden="true" />}{t("settings.personalizationExport")}
        </Button>
        <Button type="button" variant="outline" size="sm" onClick={() => void importPack()} disabled={busy !== null}>
          {busy === "import" ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Upload className="size-4" aria-hidden="true" />}{t("settings.personalizationImport")}
        </Button>
      </div>
    </Section>
  );
}

function PreviewSettings({ t, onError }: Pick<Props, "t" | "onError">) {
  const [sample, setSample] = useState("");
  const [result, setResult] = useState("");
  const [running, setRunning] = useState(false);
  // Runs against the saved settings, exactly like a take would.
  const run = async () => {
    setRunning(true);
    try { setResult(await api.previewCleanup(sample)); } catch (cause) { onError(String(cause)); } finally { setRunning(false); }
  };
  return (
    <Section title={t("settings.previewTitle")} description={t("settings.previewHint")}>
      <Textarea rows={3} value={sample} onChange={(event) => setSample(event.target.value)} placeholder={t("settings.previewPlaceholder")} aria-label={t("settings.previewTitle")} />
      <div className="flex justify-end">
        <Button type="button" onClick={() => void run()} disabled={running || !sample.trim()}>
          {running ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Sparkles className="size-4" aria-hidden="true" />}{t("settings.previewRun")}
        </Button>
      </div>
      {result && (
        <div>
          <p className="mb-1.5 text-xs font-medium text-muted-foreground">{t("settings.previewResult")}</p>
          <p className="whitespace-pre-wrap rounded-md border border-border bg-muted/40 p-3 text-sm leading-relaxed text-secondary-foreground">{result}</p>
        </div>
      )}
    </Section>
  );
}

function PrivacySettings({ settings, locale, t, onSave, onError }: Pick<Props, "settings" | "locale" | "t" | "onSave" | "onError">) {
  const [history, setHistory] = useState(settings.history);
  const [context, setContext] = useState(settings.context);
  const [pendingCount, setPendingCount] = useState(0);
  const [backup, setBackup] = useState<{ last_ms: number | null; count: number } | null>(null);
  const [storage, setStorage] = useState<StorageStatus | null>(null);
  const [confirmCleanup, setConfirmCleanup] = useState(false);
  const [confirmRecordings, setConfirmRecordings] = useState(false);
  const [confirmBackups, setConfirmBackups] = useState(false);
  const [saving, setSaving] = useState(false);
  useEffect(() => { setHistory(settings.history); setContext(settings.context); }, [settings.history, settings.context]);
  const dirty = changed({ history, context }, { history: settings.history, context: settings.context });
  const loadPending = useCallback(async () => { try { setPendingCount((await api.pendingList()).length); } catch { setPendingCount(0); } }, []);
  const loadBackup = useCallback(async () => { try { setBackup(await api.backupStatus()); } catch { setBackup(null); } }, []);
  const loadStorage = useCallback(async () => { try { setStorage(await api.storageStatus()); } catch { setStorage(null); } }, []);
  useEffect(() => { void loadPending(); }, [loadPending]);
  useEffect(() => { void loadBackup(); }, [loadBackup]);
  useEffect(() => { void loadStorage(); }, [loadStorage]);
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    void events.onPendingChanged(() => { if (active) void loadPending(); }).then((fn) => {
      if (active) unlisten = fn; else fn();
    });
    return () => { active = false; unlisten?.(); };
  }, [loadPending]);
  const save = async () => { setSaving(true); try { await onSave({ ...settings, history, context }); } catch (cause) { onError(String(cause)); } finally { setSaving(false); } };
  const cleanup = async () => { try { await api.pendingCleanup(); setConfirmCleanup(false); await loadPending(); await loadStorage(); } catch (cause) { onError(String(cause)); } };
  const deleteRecordings = async () => {
    try {
      const removed = await api.historyDeleteAllAudio();
      setConfirmRecordings(false);
      await loadStorage();
      notify.success(t("settings.recordingsDeleted", { n: removed }));
    } catch (cause) { onError(String(cause)); }
  };
  const backUpNow = async () => {
    try {
      const path = await api.backupNow();
      await loadBackup();
      await loadStorage();
      if (path) notify.success(t("settings.backupSaved")); else notify.info(t("settings.backupNothing"));
    } catch (cause) { onError(String(cause)); }
  };
  const restoreLatest = async () => {
    try {
      const summary = await api.restoreLatestBackup();
      await loadBackup();
      await loadStorage();
      if (summary) notify.success(t("settings.backupRestored", { n: summary.imported })); else notify.info(t("settings.backupNoFile"));
    } catch (cause) { onError(String(cause)); }
  };
  const deleteBackups = async () => {
    try {
      const removed = await api.backupDeleteAll();
      setConfirmBackups(false);
      await loadBackup();
      await loadStorage();
      notify.success(t("settings.backupDeleted", { n: removed }));
    } catch (cause) { onError(String(cause)); }
  };
  const retention = history.retention_days === null ? "forever" : history.retention_days === 0 ? "never" : String(history.retention_days);
  return (
    <Section title={t("settings.privacy")} footer={<SaveBar saving={saving} dirty={dirty} t={t} onClick={() => void save()} />}>
      <p className="rounded-md border border-warning/25 bg-warning/10 p-3 text-sm leading-relaxed text-warning">{t("settings.pendingDisclosure")}</p>
      <Field label={t("settings.retention")}><Select value={retention} onValueChange={(value) => setHistory({ ...history, retention_days: value === "forever" ? null : value === "never" ? 0 : Number(value) })}><SelectTrigger><SelectValue /></SelectTrigger><SelectContent><SelectItem value="forever">{t("settings.forever")}</SelectItem><SelectItem value="30">{t("settings.days", { n: 30 })}</SelectItem><SelectItem value="7">{t("settings.days", { n: 7 })}</SelectItem><SelectItem value="never">{t("settings.never")}</SelectItem></SelectContent></Select></Field>
      <ToggleRow label={t("settings.keepAudio")} description={t("settings.keepAudioHint")} checked={history.keep_audio} onChange={(checked) => setHistory({ ...history, keep_audio: checked })} />
      <Field label={t("settings.audioBudget")} hint={t("settings.audioBudgetHint")}><Select value={history.audio_budget_mb == null ? "off" : String(history.audio_budget_mb)} onValueChange={(value) => setHistory({ ...history, audio_budget_mb: value === "off" ? null : Number(value) })}><SelectTrigger><SelectValue /></SelectTrigger><SelectContent><SelectItem value="off">{t("settings.audioBudgetOff")}</SelectItem>{[500, 1024, 5120].map((mb) => <SelectItem key={mb} value={String(mb)}>{t("settings.megabytes", { n: mb })}</SelectItem>)}</SelectContent></Select></Field>
      <ToggleRow label={t("settings.autoRecover")} description={t("settings.autoRecoverHint")} checked={history.auto_recover_pending ?? true} onChange={(checked) => setHistory({ ...history, auto_recover_pending: checked })} />
      <Field label={t("settings.autoBackup")} hint={t("settings.autoBackupHint")}><Select value={history.auto_backup_days == null ? "off" : String(history.auto_backup_days)} onValueChange={(value) => setHistory({ ...history, auto_backup_days: value === "off" ? null : Number(value) })}><SelectTrigger><SelectValue /></SelectTrigger><SelectContent><SelectItem value="off">{t("settings.autoBackupOff")}</SelectItem><SelectItem value="1">{t("settings.autoBackupDaily")}</SelectItem><SelectItem value="7">{t("settings.autoBackupWeekly")}</SelectItem><SelectItem value="30">{t("settings.autoBackupMonthly")}</SelectItem></SelectContent></Select></Field>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="text-sm text-muted-foreground">{backup?.last_ms ? t("settings.lastBackup", { when: formatWhen(backup.last_ms, locale) }) : t("settings.noBackupYet")}</span>
        <div className="flex flex-wrap gap-2">
          <Button type="button" variant="outline" size="sm" onClick={() => void backUpNow()}><Download className="size-4" aria-hidden="true" />{t("settings.backupNow")}</Button>
          <Button type="button" variant="outline" size="sm" disabled={!backup?.count} onClick={() => void restoreLatest()}><Upload className="size-4" aria-hidden="true" />{t("settings.backupRestore")}</Button>
          <Button type="button" variant="outline" size="sm" disabled={!backup?.count} onClick={() => setConfirmBackups(true)}><Trash2 className="size-4" aria-hidden="true" />{t("settings.backupDelete")}</Button>
        </div>
      </div>
      <div className="flex items-center justify-between gap-3">
        <span className="text-sm text-muted-foreground">{t("settings.deleteRecordingsHint")}</span>
        <Button type="button" variant="outline" size="sm" onClick={() => setConfirmRecordings(true)}><Trash2 className="size-4" aria-hidden="true" />{t("settings.deleteRecordings")}</Button>
      </div>
      <div className="space-y-1.5" data-setting>
        <span className="block text-xs font-medium text-secondary-foreground" data-setting-label>{t("settings.storage")}</span>
        <p className="text-sm text-muted-foreground">
          {storage
            ? t("settings.storageSummary", {
                history: formatBytes(storage.history_bytes, locale),
                recordings: formatBytes(storage.audio_bytes + storage.pending_bytes, locale),
                files: new Intl.NumberFormat(locale).format(storage.audio_files + storage.pending_files),
                backups: formatBytes(storage.backup_bytes, locale),
              })
            : t("settings.storageMeasuring")}
        </p>
        <p className="text-xs leading-relaxed text-muted-foreground">{t("settings.storageHint")}</p>
      </div>
      <AlertDialog open={confirmRecordings} onOpenChange={setConfirmRecordings}><AlertDialogContent><AlertDialogHeader><AlertDialogTitle>{t("settings.deleteRecordings")}</AlertDialogTitle><AlertDialogDescription>{t("settings.deleteRecordingsConfirm")}</AlertDialogDescription></AlertDialogHeader><AlertDialogFooter><AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel><AlertDialogAction onClick={() => void deleteRecordings()} className="bg-destructive text-destructive-foreground hover:bg-destructive/90">{t("settings.deleteRecordings")}</AlertDialogAction></AlertDialogFooter></AlertDialogContent></AlertDialog>
      <Field label={t("settings.pendingRetention")}><Select value={String(history.pending_retention_days ?? 7)} onValueChange={(value) => setHistory({ ...history, pending_retention_days: Number(value) })}><SelectTrigger><SelectValue /></SelectTrigger><SelectContent>{[1, 3, 7, 14, 30].map((days) => <SelectItem key={days} value={String(days)}>{t("settings.days", { n: days })}</SelectItem>)}</SelectContent></Select></Field>
      <ToggleRow label={t("settings.appContext")} description={t("settings.appContextHint")} checked={context.include_app_context} onChange={(checked) => setContext({ ...context, include_app_context: checked })} />
      <ToggleRow label={t("settings.caretContext")} description={t("settings.caretContextHint")} checked={context.include_caret_context} onChange={(checked) => setContext({ ...context, include_caret_context: checked })} />
      <div className="flex items-center justify-between gap-3 border-t border-border pt-4"><span className="text-sm text-muted-foreground">{t("history.pendingTitle")}: {pendingCount}</span><Button type="button" variant="outline" size="sm" disabled={pendingCount === 0} onClick={() => setConfirmCleanup(true)}><Trash2 className="size-4" aria-hidden="true" />{t("settings.pendingCleanup")}</Button></div>
      <AlertDialog open={confirmCleanup} onOpenChange={setConfirmCleanup}><AlertDialogContent><AlertDialogHeader><AlertDialogTitle>{t("settings.pendingCleanup")}</AlertDialogTitle><AlertDialogDescription>{t("settings.pendingDisclosure")}</AlertDialogDescription></AlertDialogHeader><AlertDialogFooter><AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel><AlertDialogAction onClick={() => void cleanup()}>{t("common.discard")}</AlertDialogAction></AlertDialogFooter></AlertDialogContent></AlertDialog>
      <AlertDialog open={confirmBackups} onOpenChange={setConfirmBackups}><AlertDialogContent><AlertDialogHeader><AlertDialogTitle>{t("settings.backupDelete")}</AlertDialogTitle><AlertDialogDescription>{t("settings.backupDeleteConfirm")}</AlertDialogDescription></AlertDialogHeader><AlertDialogFooter><AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel><AlertDialogAction onClick={() => void deleteBackups()} className="bg-destructive text-destructive-foreground hover:bg-destructive/90">{t("settings.backupDelete")}</AlertDialogAction></AlertDialogFooter></AlertDialogContent></AlertDialog>
    </Section>
  );
}

function AboutSettings({ settings, locale, t, onSave, onError }: Pick<Props, "settings" | "locale" | "t" | "onSave" | "onError">) {
  const copyDiagnostics = async () => {
    try {
      await api.copyText(await api.diagnostics());
      notify.success(t("settings.diagnosticsCopied"));
    } catch (cause) {
      onError(String(cause));
    }
  };
  return (
    <Section title={t("settings.about")}>
      <div className="flex items-center justify-between gap-3"><div><p className="text-sm font-medium">oh-my-voice-type</p><p className="text-xs text-muted-foreground">{t("settings.version")} {packageJson.version}</p></div><Badge variant="outline">Tauri 2</Badge></div>
      <UpdatePanel settings={settings} locale={locale} t={t} onSave={onSave} onError={onError} />
      <div className="flex flex-wrap gap-2" data-setting>
        <span className="sr-only" data-setting-label>{`${t("settings.dataFolder")} ${t("settings.logsFolder")} ${t("settings.diagnostics")}`}</span>
        <Button type="button" variant="outline" onClick={() => void api.openSettingsFolder().catch((cause) => onError(String(cause)))}><ExternalLink className="size-4" aria-hidden="true" />{t("settings.dataFolder")}</Button>
        <Button type="button" variant="outline" onClick={() => void api.openLogsFolder().catch((cause) => onError(String(cause)))}><FileText className="size-4" aria-hidden="true" />{t("settings.logsFolder")}</Button>
        <Button type="button" variant="outline" onClick={() => void copyDiagnostics()}><Copy className="size-4" aria-hidden="true" />{t("settings.diagnostics")}</Button>
      </div>
    </Section>
  );
}

function HotkeyField({ label, value, locale, t, onChange, optional = false, error }: { label: string; value: string; locale: Locale; t: TFunc; onChange: (value: string) => void; optional?: boolean; error?: string }) {
  return <Field label={label}><Select value={value} onValueChange={onChange}><SelectTrigger aria-invalid={error ? true : undefined} className={error ? "border-destructive" : undefined}><SelectValue /></SelectTrigger><SelectContent>{optional && <SelectItem value={NONE}>{t("common.none")}</SelectItem>}{hotkeyOptions(value).map((key) => <SelectItem key={key} value={key}>{localizeHotkey(locale, key)}</SelectItem>)}</SelectContent></Select>{error && <span className="mt-1.5 block text-xs leading-relaxed text-destructive" role="alert">{error}</span>}</Field>;
}

function Field({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return <label className="block min-w-0 flex-1" data-setting><span className="mb-1.5 block text-xs font-medium text-secondary-foreground" data-setting-label>{label}</span>{children}{hint && <span className="mt-1.5 block text-xs leading-relaxed text-muted-foreground">{hint}</span>}</label>;
}

function ToggleRow({ label, description, checked, onChange, disabled = false }: { label: string; description?: string; checked: boolean; onChange: (checked: boolean) => void; disabled?: boolean }) {
  return <div className="flex items-center justify-between gap-4" data-setting><div><p className="text-sm font-medium text-secondary-foreground" data-setting-label>{label}</p>{description && <p className="mt-1 text-xs leading-relaxed text-muted-foreground">{description}</p>}</div><Switch checked={checked} onCheckedChange={onChange} disabled={disabled} aria-label={label} /></div>;
}

function SaveBar({ saving, dirty, t, onClick }: { saving: boolean; dirty: boolean; t: TFunc; onClick: () => void }) {
  return (
    <div className="flex items-center gap-3">
      {dirty && !saving && <span className="flex items-center gap-1.5 text-xs text-warning" role="status"><span className="size-1.5 rounded-full bg-warning" aria-hidden="true" />{t("settings.unsaved")}</span>}
      <Button type="button" onClick={onClick} disabled={saving || !dirty}>{saving ? <LoaderCircle className="size-4 animate-spin" aria-hidden="true" /> : <Check className="size-4" aria-hidden="true" />}{saving ? t("settings.saving") : t("settings.save")}</Button>
    </div>
  );
}

function Group({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="space-y-4 border-t border-border pt-5 first:border-t-0 first:pt-0">
      <h3 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">{title}</h3>
      {children}
    </div>
  );
}

/** Whether a section's local draft differs from the saved settings. */
function changed(draft: unknown, saved: unknown) {
  return JSON.stringify(draft) !== JSON.stringify(saved);
}

/** A nullable per-app override as a three-state select value. */
function triState(value: boolean | null | undefined) {
  return value == null ? "follow" : value ? "on" : "off";
}

function clampNumber(value: number, min: number, max: number) { return Math.min(max, Math.max(min, Number.isFinite(value) ? value : min)); }
