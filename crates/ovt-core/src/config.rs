//! User-facing settings model. Serialized to disk by the host (JSON), API
//! keys deliberately *not* part of this file — they live in the OS vault and
//! are injected at request time.

use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const SETTINGS_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    pub asr_profiles: Vec<AsrProfile>,
    pub llm_profiles: Vec<LlmProfile>,
    pub active_asr_profile_id: Option<String>,
    pub active_llm_profile_id: Option<String>,
    pub cleanup: CleanupSettings,
    pub hotkey: HotkeySettings,
    pub dictation: DictationSettings,
    pub context: ContextSettings,
    pub history: HistorySettings,
    pub audio: AudioSettings,
    pub ui: UiSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            asr_profiles: Vec::new(),
            llm_profiles: Vec::new(),
            active_asr_profile_id: None,
            active_llm_profile_id: None,
            cleanup: CleanupSettings::default(),
            hotkey: HotkeySettings::default(),
            dictation: DictationSettings::default(),
            context: ContextSettings::default(),
            history: HistorySettings::default(),
            audio: AudioSettings::default(),
            ui: UiSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeySettings {
    /// Platform default: Right Option on macOS, Right Alt on Windows.
    pub dictate: String,
    /// Smart = hold for push-to-talk, quick tap latches until next press.
    pub smart_gestures: bool,
    /// Rebindable secondary activation, e.g. "right-opt".
    pub dictate_alt: Option<String>,
    /// Translation activation; empty means unbound.
    pub translate: String,
    /// Selection-edit activation; empty means unbound.
    pub edit_selection: String,
    /// Ask (spoken question answered by the LLM); empty means unbound.
    pub ask: String,
    /// Translate the current selection without recording; empty means unbound.
    pub translate_selection: String,
    /// Structured notes; empty means unbound.
    pub notes: String,
    /// Undo the last insertion without opening the tray; empty means unbound.
    pub undo: String,
    /// Type the most recent result into the focused app; empty means unbound.
    pub insert_last: String,
    /// Add the selected text to the personal dictionary; empty means unbound.
    pub learn_selection: String,
    /// Open the recent-results palette (insert an earlier take without the
    /// main window); empty means unbound.
    pub recents: String,
    /// Pause or resume voice input without opening the tray; empty means
    /// unbound.
    pub pause: String,
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self {
            dictate: default_primary_hotkey().to_string(),
            smart_gestures: true,
            dictate_alt: None,
            translate: String::new(),
            edit_selection: String::new(),
            ask: String::new(),
            translate_selection: String::new(),
            notes: String::new(),
            undo: String::new(),
            insert_last: String::new(),
            learn_selection: String::new(),
            recents: String::new(),
            pause: String::new(),
        }
    }
}

#[cfg(target_os = "macos")]
fn default_primary_hotkey() -> &'static str {
    "right-opt"
}
#[cfg(not(target_os = "macos"))]
fn default_primary_hotkey() -> &'static str {
    "right-alt"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    #[default]
    Dictate,
    Translate,
    EditSelection,
    /// Spoken question or request answered by the LLM instead of transcribed.
    Ask,
    /// Dictation turned into structured notes.
    Notes,
}

impl SessionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dictate => "dictate",
            Self::Translate => "translate",
            Self::EditSelection => "edit_selection",
            Self::Ask => "ask",
            Self::Notes => "notes",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "dictate" => Self::Dictate,
            "translate" => Self::Translate,
            "edit_selection" => Self::EditSelection,
            "ask" => Self::Ask,
            "notes" => Self::Notes,
            _ => return None,
        })
    }
}

impl From<crate::prompt::Mode> for SessionMode {
    fn from(mode: crate::prompt::Mode) -> Self {
        match mode {
            crate::prompt::Mode::Dictate => Self::Dictate,
            crate::prompt::Mode::Translate => Self::Translate,
            crate::prompt::Mode::EditSelection => Self::EditSelection,
            crate::prompt::Mode::Ask => Self::Ask,
            crate::prompt::Mode::Notes => Self::Notes,
        }
    }
}

impl From<SessionMode> for crate::prompt::Mode {
    fn from(mode: SessionMode) -> Self {
        match mode {
            SessionMode::Dictate => crate::prompt::Mode::Dictate,
            SessionMode::Translate => crate::prompt::Mode::Translate,
            SessionMode::EditSelection => crate::prompt::Mode::EditSelection,
            SessionMode::Ask => crate::prompt::Mode::Ask,
            SessionMode::Notes => crate::prompt::Mode::Notes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DictationSettings {
    /// Spoken language hint passed to ASR; `None` = auto detect.
    pub language: Option<String>,
    /// Run the LLM cleanup/rewrite stage. Off = insert the raw ASR transcript.
    /// User-controllable; on by default.
    pub cleanup_enabled: bool,
    /// Keep the exact wording as much as possible (minimal cleanup).
    pub preserve_wording: bool,
    /// Cleanup only fills/formatting, never restructures into lists.
    pub no_list_formatting: bool,
    /// Per-app tone hints, keyed by foreground app name (case-insensitive).
    pub app_tones: Vec<AppTone>,
    pub translate_target: String,
    pub default_mode: SessionMode,
    pub default_tone: String,
    /// Standing preferences added to every AI request ("British spelling",
    /// "no em dashes", "keep technical terms in English").
    pub custom_instruction: String,
    /// Optional outline for Notes mode: section names and order the notes
    /// should follow ("Summary / Decisions / Action items").
    pub notes_template: String,
    /// Voice snippets: saying the cue inserts the saved text.
    pub snippets: Vec<Snippet>,
    /// Deterministic find-and-replace rules applied to every dictated result,
    /// e.g. an engine that always hears "cube cronets" → "Kubernetes".
    pub replacements: Vec<Replacement>,
    /// Put a space between Chinese/Japanese characters and Latin letters or digits.
    pub cjk_spacing: bool,
    /// Remove the final full stop, as people do in chat messages.
    pub drop_trailing_period: bool,
    /// Turn spoken "new line" / "new paragraph" / "换行" / "另起一段" into line breaks.
    pub voice_commands: bool,
    /// Replace spoken Chinese punctuation names ("逗号", "句号") with the mark
    /// itself. Off by default: it changes words people may be dictating about.
    pub spoken_punctuation: bool,
    /// When Ask is used with nothing selected, send the clipboard text as what
    /// the question refers to. Off by default: the clipboard can hold anything.
    pub clipboard_context: bool,
    /// Put the result on the clipboard instead of typing it, for apps that
    /// block synthetic keystrokes (remote desktops, some secure fields).
    pub copy_only: bool,
    /// When AI cleanup fixes a name, add the corrected spelling to the
    /// personal dictionary without asking.
    pub auto_learn_terms: bool,
    /// Normalise punctuation width (see [`PunctuationStyle`]).
    pub punctuation_style: PunctuationStyle,
}

/// How punctuation width is normalised in dictated text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PunctuationStyle {
    /// Leave punctuation as recognised.
    #[default]
    Keep,
    /// Full-width marks (，。！？) after Chinese or Japanese characters.
    CjkFullWidth,
    /// Half-width marks (, . ! ?) everywhere, followed by a space.
    HalfWidth,
}

/// Maximum number of voice snippets, and the longest cue and saved text.
pub const MAX_SNIPPETS: usize = 200;
pub const MAX_SNIPPET_TRIGGER_CHARS: usize = 80;
pub const MAX_SNIPPET_TEXT_CHARS: usize = 4000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snippet {
    /// Spoken cue, e.g. "my email" or "公司地址".
    pub trigger: String,
    /// Text inserted in place of the cue.
    pub text: String,
}

/// Maximum number of find-and-replace rules and their lengths.
pub const MAX_REPLACEMENTS: usize = 200;
pub const MAX_REPLACEMENT_FROM_CHARS: usize = 200;
pub const MAX_REPLACEMENT_TO_CHARS: usize = 4000;

/// Longest free-form instruction added to every AI request.
pub const MAX_CUSTOM_INSTRUCTION_CHARS: usize = 400;

/// The Notes outline is a short list of section names, not a prompt.
pub const MAX_NOTES_TEMPLATE_CHARS: usize = 1000;

/// A deterministic correction applied to the final text, e.g. a name the
/// recogniser always misspells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    /// Replacement text; empty deletes the matched phrase.
    pub to: String,
}

/// Merge backup snippets into `existing` without touching a cue that is
/// already there. Invalid or over-limit entries are dropped.
pub fn merge_snippets(existing: &mut Vec<Snippet>, incoming: &[Snippet]) -> u64 {
    let mut added = 0;
    for snippet in incoming {
        if existing.len() >= MAX_SNIPPETS {
            break;
        }
        let trigger = snippet.trigger.trim();
        if trigger.is_empty()
            || snippet.text.trim().is_empty()
            || trigger.chars().count() > MAX_SNIPPET_TRIGGER_CHARS
            || snippet.text.chars().count() > MAX_SNIPPET_TEXT_CHARS
        {
            continue;
        }
        if existing
            .iter()
            .any(|current| current.trigger.trim().eq_ignore_ascii_case(trigger))
        {
            continue;
        }
        existing.push(Snippet {
            trigger: trigger.to_string(),
            text: snippet.text.clone(),
        });
        added += 1;
    }
    added
}

/// Merge backup replacement rules the same way: an existing `from` wins, and
/// a rule that cannot be used is skipped instead of failing the restore.
pub fn merge_replacements(existing: &mut Vec<Replacement>, incoming: &[Replacement]) -> u64 {
    let mut added = 0;
    for rule in incoming {
        if existing.len() >= MAX_REPLACEMENTS {
            break;
        }
        let from = rule.from.trim();
        if from.is_empty()
            || from.chars().count() > MAX_REPLACEMENT_FROM_CHARS
            || rule.to.chars().count() > MAX_REPLACEMENT_TO_CHARS
        {
            continue;
        }
        if existing
            .iter()
            .any(|current| current.from.trim().eq_ignore_ascii_case(from))
        {
            continue;
        }
        existing.push(Replacement {
            from: from.to_string(),
            to: rule.to.clone(),
        });
        added += 1;
    }
    added
}

/// Shape of the file written by *Export personalization* and read by
/// *Import personalization*: voice snippets, replacement rules and app rules,
/// so a setup can move to another machine without the history or provider keys
/// a full settings export carries.
pub const PERSONALIZATION_FILE_APP: &str = "oh-my-voice-type";
pub const PERSONALIZATION_FILE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersonalizationFile {
    /// Always [`PERSONALIZATION_FILE_APP`]; a wrong file is rejected instead of
    /// importing nothing silently.
    pub app: String,
    pub version: u32,
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    #[serde(default)]
    pub replacements: Vec<Replacement>,
    #[serde(default)]
    pub app_rules: Vec<AppTone>,
}

impl PersonalizationFile {
    pub fn new(
        snippets: Vec<Snippet>,
        replacements: Vec<Replacement>,
        app_rules: Vec<AppTone>,
    ) -> Self {
        Self {
            app: PERSONALIZATION_FILE_APP.to_string(),
            version: PERSONALIZATION_FILE_VERSION,
            snippets,
            replacements,
            app_rules,
        }
    }

    pub fn parse(json: &str) -> crate::Result<Self> {
        let file: PersonalizationFile = serde_json::from_str(json).map_err(|error| {
            crate::Error::Config(format!(
                "not an oh-my-voice-type personalization file: {error}"
            ))
        })?;
        if file.app != PERSONALIZATION_FILE_APP || file.version != PERSONALIZATION_FILE_VERSION {
            return Err(crate::Error::Config(format!(
                "unsupported personalization file: app \"{}\" version {}",
                file.app, file.version
            )));
        }
        Ok(file)
    }
}

/// Merge app rules from a personalization file: an app that already has a rule
/// keeps the local one, a blank or unusable rule is skipped, and the
/// case-insensitive uniqueness that settings validation enforces is respected.
pub fn merge_app_rules(existing: &mut Vec<AppTone>, incoming: &[AppTone]) -> u64 {
    let mut added = 0;
    for rule in incoming {
        let app = rule.app.trim();
        if app.is_empty() || validate_style("application tone style", &rule.style).is_err() {
            continue;
        }
        if existing
            .iter()
            .any(|current| current.app.trim().eq_ignore_ascii_case(app))
        {
            continue;
        }
        let mut rule = rule.clone();
        rule.app = app.to_string();
        existing.push(rule);
        added += 1;
    }
    added
}

impl Default for DictationSettings {
    fn default() -> Self {
        Self {
            language: None,
            cleanup_enabled: true,
            preserve_wording: false,
            no_list_formatting: false,
            app_tones: Vec::new(),
            translate_target: "English".to_string(),
            default_mode: SessionMode::Dictate,
            default_tone: String::new(),
            custom_instruction: String::new(),
            notes_template: String::new(),
            snippets: Vec::new(),
            replacements: Vec::new(),
            cjk_spacing: false,
            drop_trailing_period: false,
            voice_commands: true,
            copy_only: false,
            auto_learn_terms: false,
            spoken_punctuation: false,
            clipboard_context: false,
            punctuation_style: PunctuationStyle::Keep,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppTone {
    /// Substring matched against the foreground app name, e.g. "slack".
    pub app: String,
    /// Free-form style instruction injected into the cleanup prompt.
    pub style: String,
    /// `Some(true)` inserts the raw transcript for this app, e.g. in an IDE or
    /// terminal where rewriting is unwanted. `None` follows the global setting.
    #[serde(default)]
    pub skip_cleanup: Option<bool>,
    /// `Some(true)` puts the result on the clipboard instead of typing it for
    /// this app (a remote desktop, a field that blocks synthetic keystrokes).
    /// `None` follows the global clipboard-only setting.
    #[serde(default)]
    pub copy_only: Option<bool>,
    /// Output formatting for this app; `None` follows the global setting. A
    /// chat app usually wants no final full stop, while a document wants one.
    #[serde(default)]
    pub cjk_spacing: Option<bool>,
    #[serde(default)]
    pub drop_trailing_period: Option<bool>,
    /// ASR language for this app; `None` follows the global setting and
    /// `"auto"` forces auto-detection (e.g. a Chinese chat window while the
    /// default is English).
    #[serde(default)]
    pub language: Option<String>,
    /// Punctuation width for this app; `None` follows the global setting.
    #[serde(default)]
    pub punctuation_style: Option<PunctuationStyle>,
    /// Translation target for this app; `None` follows the global target.
    #[serde(default)]
    pub translate_target: Option<String>,
    /// Mode the primary Dictate action starts in for this app (e.g. always
    /// notes in a notes app); `None` follows the Home picker.
    #[serde(default)]
    pub mode: Option<SessionMode>,
    /// `Some(true)` refuses to start any voice session while this app is in
    /// front, so a password manager, banking app or game never sees (or
    /// records) dictation.
    #[serde(default)]
    pub disabled: Option<bool>,
    /// `Some(true)` keeps dictating into this app but stores nothing in
    /// history — a journal, a health portal, anything the user does not want a
    /// local transcript of. The text is still inserted.
    #[serde(default)]
    pub skip_history: Option<bool>,
    /// `Some(true)` presses Enter after this app receives the text, so a chat
    /// window sends the message without a second keypress. Off by default:
    /// Enter is destructive in some apps.
    #[serde(default)]
    pub press_enter: Option<bool>,
}

impl DictationSettings {
    /// The first app rule whose `app` occurs in the foreground app name.
    pub fn rule_for_app(&self, app_name: Option<&str>) -> Option<&AppTone> {
        let app_lc = app_name.unwrap_or("").to_lowercase();
        self.app_tones.iter().find(|tone| {
            let app = tone.app.trim().to_lowercase();
            !app.is_empty() && app_lc.contains(&app)
        })
    }

    pub fn tone_for_app(&self, app_name: Option<&str>) -> Option<String> {
        if let Some(tone) = self.rule_for_app(app_name) {
            let style = tone.style.trim();
            if !style.is_empty() {
                return Some(style.to_string());
            }
        }
        let default = self.default_tone.trim();
        (!default.is_empty()).then(|| default.to_string())
    }

    /// Whether AI cleanup must be skipped for this app.
    pub fn skips_cleanup_for_app(&self, app_name: Option<&str>) -> bool {
        self.rule_for_app(app_name)
            .is_some_and(|tone| tone.skip_cleanup == Some(true))
    }

    /// Whether clipboard-only delivery applies for this app.
    pub fn copy_only_for_app(&self, app_name: Option<&str>) -> bool {
        self.rule_for_app(app_name)
            .and_then(|tone| tone.copy_only)
            .unwrap_or(self.copy_only)
    }

    /// Whether voice input is switched off for this app. There is no global
    /// equivalent: dictation everywhere else is the point of the app, so only
    /// an explicit rule can turn it off, and only for the app it names.
    pub fn is_disabled_for_app(&self, app_name: Option<&str>) -> bool {
        self.rule_for_app(app_name)
            .is_some_and(|tone| tone.disabled == Some(true))
    }

    /// Whether a take in this app is inserted but never stored in history.
    pub fn skips_history_for_app(&self, app_name: Option<&str>) -> bool {
        self.rule_for_app(app_name)
            .is_some_and(|tone| tone.skip_history == Some(true))
    }

    /// Whether Enter is pressed after the text reaches this app, which sends a
    /// chat message without another keypress. Only an explicit rule enables it.
    pub fn presses_enter_for_app(&self, app_name: Option<&str>) -> bool {
        self.rule_for_app(app_name)
            .is_some_and(|tone| tone.press_enter == Some(true))
    }

    /// Settings used by [`crate::postprocess::format_output`] for one target
    /// app: the global output formatting with the matching app rule applied.
    pub fn formatting_for_app(&self, app_name: Option<&str>) -> DictationSettings {
        let mut effective = self.clone();
        if let Some(rule) = self.rule_for_app(app_name) {
            if let Some(value) = rule.cjk_spacing {
                effective.cjk_spacing = value;
            }
            if let Some(value) = rule.drop_trailing_period {
                effective.drop_trailing_period = value;
            }
            if let Some(value) = rule.punctuation_style {
                effective.punctuation_style = value;
            }
        }
        effective
    }

    /// The recognition language for an app rule: `None` follows the global
    /// setting, `"auto"` forces auto-detection, anything else is a language
    /// code for that app only.
    pub fn language_for_app(&self, app_name: Option<&str>) -> Option<String> {
        match self
            .rule_for_app(app_name)
            .and_then(|rule| rule.language.as_deref())
        {
            Some("auto") => None,
            Some(code) => Some(code.to_string()),
            None => self.language.clone(),
        }
    }

    /// Translation target for one app: the rule wins, a blank rule value
    /// follows the global target.
    pub fn translate_target_for_app(&self, app_name: Option<&str>) -> String {
        self.rule_for_app(app_name)
            .and_then(|rule| rule.translate_target.as_deref())
            .map(str::trim)
            .filter(|target| !target.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.translate_target.clone())
    }

    /// Mode pinned for one app. Only the primary Dictate action is redirected,
    /// so a mode the user started on purpose keeps its meaning.
    pub fn mode_for_app(&self, app_name: Option<&str>) -> Option<SessionMode> {
        self.rule_for_app(app_name).and_then(|rule| rule.mode)
    }

    /// The mode a live session actually starts in. A rule may redirect the
    /// primary Dictate action; an explicitly started mode always wins, and
    /// selection editing can never be triggered by a rule.
    pub fn mode_for_session(&self, requested: SessionMode, app_name: Option<&str>) -> SessionMode {
        if requested != SessionMode::Dictate {
            return requested;
        }
        self.mode_for_app(app_name)
            .filter(|mode| *mode != SessionMode::EditSelection)
            .unwrap_or(requested)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsrEngine {
    /// Unisound U2-ASR (async upload → task → poll), our default engine.
    #[default]
    UnisoundU2,
    /// Any OpenAI-compatible `/audio/transcriptions` endpoint (Whisper servers).
    OpenaiCompatible,
}

impl AsrEngine {
    pub fn label(self) -> &'static str {
        match self {
            AsrEngine::UnisoundU2 => "Unisound U2-ASR",
            AsrEngine::OpenaiCompatible => "OpenAI-compatible",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AsrProfile {
    pub id: String,
    pub label: String,
    pub engine: AsrEngine,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub extra_options: Vec<(String, String)>,
    pub preset: Option<String>,
    pub credential_id: Option<String>,
    pub credential_hint: Option<String>,
    pub allow_insecure_http: bool,
}

impl Default for AsrProfile {
    fn default() -> Self {
        Self {
            id: "default-asr".into(),
            label: AsrEngine::default().label().into(),
            engine: AsrEngine::default(),
            base_url: None,
            model: None,
            extra_options: Vec::new(),
            preset: None,
            credential_id: None,
            credential_hint: None,
            allow_insecure_http: false,
        }
    }
}

impl AsrProfile {
    pub fn resolved_base_url(&self) -> Option<String> {
        normalized_base_url(&self.base_url).or_else(|| match self.engine {
            AsrEngine::UnisoundU2 => Some(crate::providers::u2_wire::DEFAULT_BASE_URL.into()),
            AsrEngine::OpenaiCompatible => None,
        })
    }

    pub fn resolved_model(&self) -> Option<String> {
        normalized_model(&self.model).or_else(|| match self.engine {
            AsrEngine::UnisoundU2 => Some(crate::providers::u2_wire::MODEL.into()),
            AsrEngine::OpenaiCompatible => None,
        })
    }

    pub fn is_configured(&self) -> bool {
        self.resolved_base_url().is_some() && self.resolved_model().is_some()
    }

    /// A server on this machine (whisper.cpp, LM Studio, …) needs no API key.
    pub fn is_local(&self) -> bool {
        endpoint_is_loopback(self.resolved_base_url().as_deref())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmEngine {
    /// Unisound MaaS text generation (default/recommended).
    #[default]
    Unisound,
    /// Any user-supplied endpoint using one of the supported API formats.
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmApiFormat {
    /// OpenAI-compatible Chat Completions (`/chat/completions`).
    #[default]
    OpenAiChat,
    /// OpenAI-compatible Responses API (`/responses`).
    OpenAiResponses,
    /// Anthropic-compatible Messages API (`/v1/messages`).
    AnthropicMessages,
}

impl LlmApiFormat {
    /// Path appended to the resolved base URL.
    pub fn endpoint_suffix(self) -> &'static str {
        match self {
            LlmApiFormat::OpenAiChat => "/chat/completions",
            LlmApiFormat::OpenAiResponses => "/responses",
            LlmApiFormat::AnthropicMessages => "/v1/messages",
        }
    }

    /// Documented Unisound base URL for this protocol.
    pub fn unisound_base_url(self) -> &'static str {
        match self {
            LlmApiFormat::AnthropicMessages => "https://maas-api.unisound.com/anthropic",
            _ => "https://maas-api.unisound.com/v1",
        }
    }
}

/// Unisound's default cleanup model (fast general-purpose).
pub const UNISOUND_DEFAULT_MODEL: &str = "u2-flash";
/// Models offered for the Unisound engine (from the API overview).
pub const UNISOUND_MODELS: &[&str] = &["u2-flash", "u2", "u2-med", "u2-radimed"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CleanupSettings {
    pub max_tokens: u32,
    pub temperature: f32,
}

impl Default for CleanupSettings {
    fn default() -> Self {
        Self {
            max_tokens: 1024,
            temperature: 0.2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LlmProfile {
    pub id: String,
    pub label: String,
    pub engine: LlmEngine,
    pub format: LlmApiFormat,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub preset: Option<String>,
    pub credential_id: Option<String>,
    pub credential_hint: Option<String>,
    pub allow_insecure_http: bool,
}

impl Default for LlmProfile {
    fn default() -> Self {
        Self {
            id: "default-llm".into(),
            label: "Unisound".into(),
            engine: LlmEngine::default(),
            format: LlmApiFormat::default(),
            base_url: None,
            model: None,
            preset: None,
            credential_id: None,
            credential_hint: None,
            allow_insecure_http: false,
        }
    }
}

impl LlmProfile {
    pub fn resolved_base_url(&self) -> Option<String> {
        normalized_base_url(&self.base_url).or_else(|| match self.engine {
            LlmEngine::Unisound => Some(self.format.unisound_base_url().into()),
            LlmEngine::Custom => None,
        })
    }

    pub fn resolved_model(&self) -> Option<String> {
        normalized_model(&self.model).or_else(|| match self.engine {
            LlmEngine::Unisound => Some(UNISOUND_DEFAULT_MODEL.into()),
            LlmEngine::Custom => None,
        })
    }

    pub fn is_configured(&self) -> bool {
        self.resolved_base_url().is_some() && self.resolved_model().is_some()
    }

    /// A server on this machine (Ollama, LM Studio, …) needs no API key.
    pub fn is_local(&self) -> bool {
        endpoint_is_loopback(self.resolved_base_url().as_deref())
    }
}

fn normalized_base_url(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.trim_end_matches('/').to_string())
}

/// Whether a URL points back at this machine. Local model servers usually
/// accept requests without an API key, so the key requirement is skipped.
fn endpoint_is_loopback(url: Option<&str>) -> bool {
    let Some(url) = url else {
        return false;
    };
    let Ok(parsed) = Url::parse(url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .map(|address| address.is_loopback())
            .unwrap_or(false)
}

fn normalized_model(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextSettings {
    /// Foreground app name / window title attached to cleanup prompts.
    pub include_app_context: bool,
    /// Caret-adjacent text read via AX / UI Automation. Off by default.
    pub include_caret_context: bool,
    /// Max characters of caret context.
    pub max_caret_chars: usize,
}

impl Default for ContextSettings {
    fn default() -> Self {
        Self {
            include_app_context: true,
            include_caret_context: false,
            max_caret_chars: 300,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistorySettings {
    /// Retention window in days; `None` keeps forever, `Some(0)` never keeps.
    pub retention_days: Option<u32>,
    /// Keep the WAV recording alongside the transcript (off by default).
    pub keep_audio: bool,
    /// Delete the oldest recordings once they take more than this many
    /// megabytes; `None` keeps every recording that retention does not remove.
    pub audio_budget_mb: Option<u32>,
    /// Retention for failed/interrupted pending tasks, in days.
    pub pending_retention_days: u32,
    /// Retry interrupted takes in the background until they succeed or the
    /// automatic attempt cap is reached.
    pub auto_recover_pending: bool,
    /// Write a local backup of history and personalization this often, in
    /// days; `None` turns automatic backups off.
    pub auto_backup_days: Option<u32>,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            retention_days: Some(30),
            keep_audio: false,
            audio_budget_mb: None,
            pending_retention_days: 7,
            auto_recover_pending: true,
            auto_backup_days: Some(7),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    /// Capture device name; `None` = system default.
    pub mic_device: Option<String>,
    /// Mute other audio output while dictating.
    pub mute_output_while_dictating: bool,
    /// Warm up the microphone before the session begins.
    pub prewarm: bool,
    /// Hard recording limit in seconds (60–900).
    pub max_recording_seconds: u32,
    /// Stop a take automatically once the microphone has been quiet for this
    /// many seconds after speech; `None` needs an explicit stop.
    pub auto_stop_silence_seconds: Option<u32>,
    /// Play a short system sound when recording starts and stops, for the
    /// times the floating pill is out of sight.
    pub feedback_sounds: bool,
    /// Software boost applied to the microphone signal before transcription,
    /// in decibels (0–24). Quiet microphones become usable; loud rooms get
    /// noisier, so the default is flat.
    pub input_gain_db: f32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            mic_device: None,
            mute_output_while_dictating: false,
            prewarm: false,
            max_recording_seconds: 540,
            auto_stop_silence_seconds: None,
            feedback_sounds: false,
            input_gain_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub locale: String,
    pub theme: String,
    /// `None` means a legacy v2 install that should not be forced through onboarding.
    pub onboarding_completed: Option<bool>,
    pub close_to_tray: bool,
    /// Check GitHub Releases for a new version in the background.
    pub check_for_updates: bool,
    /// Register the app to start with the system session (tray only).
    pub launch_at_login: bool,
    /// Release the user chose to skip; a check that finds exactly this version
    /// reports "up to date" until a newer one is published.
    pub skipped_version: Option<String>,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            locale: "auto".to_string(),
            theme: "system".to_string(),
            onboarding_completed: None,
            close_to_tray: true,
            check_for_updates: true,
            launch_at_login: false,
            skipped_version: None,
        }
    }
}

impl Settings {
    pub fn migrate_legacy(legacy: LegacySettings) -> Self {
        let asr_allow_insecure_http = legacy_http_override(&legacy.asr.base_url);
        let llm_allow_insecure_http = legacy_http_override(&legacy.llm.base_url);
        Self {
            asr_profiles: vec![AsrProfile {
                id: "legacy-asr-profile".into(),
                label: "Legacy ASR".into(),
                engine: legacy.asr.engine,
                base_url: legacy_optional(legacy.asr.base_url),
                model: legacy_optional(legacy.asr.model),
                extra_options: legacy.asr.extra_options,
                preset: (legacy.asr.engine == AsrEngine::UnisoundU2)
                    .then_some("unisound-u2".into()),
                credential_id: Some("legacy-asr-credential".into()),
                credential_hint: None,
                allow_insecure_http: asr_allow_insecure_http,
            }],
            llm_profiles: vec![LlmProfile {
                id: "legacy-llm-profile".into(),
                label: "Legacy LLM".into(),
                engine: legacy.llm.engine,
                format: legacy.llm.format,
                base_url: legacy_optional(legacy.llm.base_url),
                model: legacy_optional(legacy.llm.model),
                preset: (legacy.llm.engine == LlmEngine::Unisound).then_some("unisound".into()),
                credential_id: Some("legacy-llm-credential".into()),
                credential_hint: None,
                allow_insecure_http: llm_allow_insecure_http,
            }],
            active_asr_profile_id: Some("legacy-asr-profile".into()),
            active_llm_profile_id: Some("legacy-llm-profile".into()),
            cleanup: CleanupSettings {
                max_tokens: legacy.llm.max_tokens,
                temperature: legacy.llm.temperature,
            },
            hotkey: legacy.hotkey,
            dictation: legacy.dictation,
            context: legacy.context,
            history: legacy.history,
            audio: legacy.audio,
            ui: legacy.ui,
            ..Self::default()
        }
    }

    /// Structurally validate settings before they are applied. Missing API
    /// config is allowed (provider calls fail with a clear error later), but
    /// malformed URLs and empty models are rejected.
    pub fn validate(&self) -> crate::Result<()> {
        if self.schema_version != SETTINGS_SCHEMA_VERSION {
            return Err(config_error(format!(
                "schema_version must be {SETTINGS_SCHEMA_VERSION}"
            )));
        }

        let mut ids = HashSet::new();
        for profile in &self.asr_profiles {
            validate_id_and_label(&mut ids, &profile.id, &profile.label, "asr profile")?;
        }
        for profile in &self.llm_profiles {
            validate_id_and_label(&mut ids, &profile.id, &profile.label, "llm profile")?;
        }

        if let Some(id) = &self.active_asr_profile_id {
            if !self.asr_profiles.iter().any(|profile| &profile.id == id) {
                return Err(config_error(
                    "active_asr_profile_id must reference an ASR profile",
                ));
            }
        }
        if let Some(id) = &self.active_llm_profile_id {
            if !self.llm_profiles.iter().any(|profile| &profile.id == id) {
                return Err(config_error(
                    "active_llm_profile_id must reference an LLM profile",
                ));
            }
        }

        for profile in &self.asr_profiles {
            if let Some(base_url) = &profile.base_url {
                require_http_url("asr base_url", base_url, profile.allow_insecure_http)?;
            }
            match profile.engine {
                AsrEngine::OpenaiCompatible => {
                    require_explicit(&profile.base_url, "ASR base_url")?;
                    require_explicit(&profile.model, "ASR model")?;
                }
                AsrEngine::UnisoundU2 => {
                    if let Some(model) = &profile.model {
                        let trimmed = model.trim();
                        if !trimmed.is_empty()
                            && !trimmed.starts_with(crate::providers::u2_wire::MODEL)
                        {
                            return Err(config_error("Unisound U2 model must be u2-asr"));
                        }
                    }
                }
            }
        }
        for profile in &self.llm_profiles {
            if let Some(base_url) = &profile.base_url {
                require_http_url("llm base_url", base_url, profile.allow_insecure_http)?;
            }
            if profile.engine == LlmEngine::Custom {
                require_explicit(&profile.base_url, "custom LLM base_url")?;
                require_explicit(&profile.model, "custom LLM model")?;
            }
        }

        if self.cleanup.max_tokens == 0 || self.cleanup.max_tokens > 8192 {
            return Err(config_error(
                "cleanup.max_tokens must be between 1 and 8192",
            ));
        }
        if !(0.0..=2.0).contains(&self.cleanup.temperature) {
            return Err(config_error("cleanup.temperature must be within 0.0..=2.0"));
        }
        if self.dictation.translate_target.trim().is_empty() {
            return Err(config_error("dictation.translate_target must not be empty"));
        }
        if self.dictation.custom_instruction.chars().count() > MAX_CUSTOM_INSTRUCTION_CHARS {
            return Err(config_error(format!(
                "dictation.custom_instruction must be at most {MAX_CUSTOM_INSTRUCTION_CHARS} characters"
            )));
        }
        if self.dictation.notes_template.chars().count() > MAX_NOTES_TEMPLATE_CHARS {
            return Err(config_error(format!(
                "dictation.notes_template must be at most {MAX_NOTES_TEMPLATE_CHARS} characters"
            )));
        }
        validate_style("dictation.default_tone", &self.dictation.default_tone)?;
        let mut app_matches = HashSet::new();
        for tone in &self.dictation.app_tones {
            if tone.app.trim().is_empty() {
                return Err(config_error("application tone app must not be empty"));
            }
            validate_style("application tone style", &tone.style)?;
            let normalized = tone.app.trim().to_lowercase();
            if !app_matches.insert(normalized) {
                return Err(config_error("application tone matches must be unique"));
            }
        }
        if self.dictation.snippets.len() > MAX_SNIPPETS {
            return Err(config_error(format!(
                "at most {MAX_SNIPPETS} snippets are allowed"
            )));
        }
        let mut cues = HashSet::new();
        for snippet in &self.dictation.snippets {
            let cue = snippet.trigger.trim();
            if cue.is_empty() {
                return Err(config_error("snippet cue must not be empty"));
            }
            if cue.chars().count() > MAX_SNIPPET_TRIGGER_CHARS {
                return Err(config_error(format!(
                    "snippet cue must be at most {MAX_SNIPPET_TRIGGER_CHARS} characters"
                )));
            }
            if snippet.text.trim().is_empty() {
                return Err(config_error("snippet text must not be empty"));
            }
            if snippet.text.chars().count() > MAX_SNIPPET_TEXT_CHARS {
                return Err(config_error(format!(
                    "snippet text must be at most {MAX_SNIPPET_TEXT_CHARS} characters"
                )));
            }
            if !cues.insert(cue.to_lowercase()) {
                return Err(config_error("snippet cues must be unique"));
            }
        }
        if self.dictation.replacements.len() > MAX_REPLACEMENTS {
            return Err(config_error(format!(
                "at most {MAX_REPLACEMENTS} text replacements are allowed"
            )));
        }
        let mut replacements = HashSet::new();
        for replacement in &self.dictation.replacements {
            let from = replacement.from.trim();
            if from.is_empty() {
                return Err(config_error("replacement text must not be empty"));
            }
            if from.chars().count() > MAX_REPLACEMENT_FROM_CHARS {
                return Err(config_error(format!(
                    "replacement text must be at most {MAX_REPLACEMENT_FROM_CHARS} characters"
                )));
            }
            if replacement.to.chars().count() > MAX_REPLACEMENT_TO_CHARS {
                return Err(config_error(format!(
                    "replacement result must be at most {MAX_REPLACEMENT_TO_CHARS} characters"
                )));
            }
            if !replacements.insert(from.to_lowercase()) {
                return Err(config_error("replacement texts must be unique"));
            }
        }
        if self.context.max_caret_chars > 4000 {
            return Err(config_error(
                "context.max_caret_chars must be between 0 and 4000",
            ));
        }
        if !(60..=3600).contains(&self.audio.max_recording_seconds) {
            return Err(config_error(
                "audio.max_recording_seconds must be between 60 and 3600",
            ));
        }
        if let Some(seconds) = self.audio.auto_stop_silence_seconds {
            if !(2..=10).contains(&seconds) {
                return Err(config_error(
                    "audio.auto_stop_silence_seconds must be off or between 2 and 10",
                ));
            }
        }
        if !(0.0..=24.0).contains(&self.audio.input_gain_db) {
            return Err(config_error("audio.input_gain_db must be between 0 and 24"));
        }
        if !(1..=30).contains(&self.history.pending_retention_days) {
            return Err(config_error(
                "history.pending_retention_days must be between 1 and 30",
            ));
        }
        if let Some(days) = self.history.auto_backup_days {
            if !(1..=30).contains(&days) {
                return Err(config_error(
                    "history.auto_backup_days must be off or between 1 and 30",
                ));
            }
        }
        if let Some(mb) = self.history.audio_budget_mb {
            if !(100..=102_400).contains(&mb) {
                return Err(config_error(
                    "history.audio_budget_mb must be off or between 100 and 102400",
                ));
            }
        }
        if self.hotkey.dictate.trim().is_empty() {
            return Err(config_error("hotkey.dictate must not be empty"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacySettings {
    pub hotkey: HotkeySettings,
    pub dictation: DictationSettings,
    pub asr: LegacyAsrSettings,
    pub llm: LegacyLlmSettings,
    pub context: ContextSettings,
    pub history: HistorySettings,
    pub audio: AudioSettings,
    pub ui: UiSettings,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyAsrSettings {
    pub engine: AsrEngine,
    pub base_url: String,
    pub model: String,
    pub extra_options: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyLlmSettings {
    pub engine: LlmEngine,
    pub format: LlmApiFormat,
    pub base_url: String,
    pub model: String,
    pub max_tokens: u32,
    pub temperature: f32,
}

impl Default for LegacyLlmSettings {
    fn default() -> Self {
        Self {
            engine: LlmEngine::default(),
            format: LlmApiFormat::default(),
            base_url: String::new(),
            model: String::new(),
            max_tokens: 1024,
            temperature: 0.2,
        }
    }
}

fn legacy_optional(value: String) -> Option<String> {
    if value.trim().is_empty() {
        None
    } else {
        Some(value)
    }
}

fn legacy_http_override(value: &str) -> bool {
    Url::parse(value.trim())
        .map(|url| url.scheme() == "http" && !is_loopback_host(&url))
        .unwrap_or(false)
}

fn validate_id_and_label(
    ids: &mut HashSet<String>,
    id: &str,
    label: &str,
    kind: &str,
) -> crate::Result<()> {
    if id.trim().is_empty() {
        return Err(config_error(format!("{kind} id must not be empty")));
    }
    if !ids.insert(id.to_string()) {
        return Err(config_error(format!("duplicate id {id:?}")));
    }
    if label.trim().is_empty() {
        return Err(config_error(format!("{kind} label must not be empty")));
    }
    Ok(())
}

fn require_explicit(value: &Option<String>, field: &str) -> crate::Result<()> {
    if value
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        Ok(())
    } else {
        Err(config_error(format!("{field} is required")))
    }
}

pub(crate) fn require_http_url(
    field: &str,
    value: &str,
    allow_insecure_http: bool,
) -> crate::Result<()> {
    let value = value.trim();
    let invalid = || {
        config_error(format!(
            "{field} must be an absolute http/https URL with a host"
        ))
    };
    let Some((scheme, remainder)) = value.split_once("://") else {
        return Err(invalid());
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(invalid());
    }
    let authority = remainder.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid());
    }
    let url = Url::parse(value).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(invalid());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(config_error(format!(
            "{field} must not contain username/password"
        )));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(config_error(format!(
            "{field} must not contain query/fragment"
        )));
    }
    if url.scheme() == "http" && !allow_insecure_http && !is_loopback_host(&url) {
        return Err(config_error(format!(
            "{field} requires HTTPS, loopback HTTP, or allow_insecure_http"
        )));
    }
    Ok(())
}

fn is_loopback_host(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| match ip {
            std::net::IpAddr::V4(ip) => ip.is_loopback(),
            std::net::IpAddr::V6(ip) => {
                ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
            }
        })
}

fn validate_style(field: &str, value: &str) -> crate::Result<()> {
    if value.chars().count() > 500 {
        return Err(config_error(format!(
            "{field} must be at most 500 characters"
        )));
    }
    Ok(())
}

fn config_error(message: impl Into<String>) -> crate::Error {
    crate::Error::Config(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured_settings() -> Settings {
        let mut settings = Settings::default();
        settings.asr_profiles.push(AsrProfile {
            id: "asr".into(),
            label: "ASR".into(),
            ..AsrProfile::default()
        });
        settings.llm_profiles.push(LlmProfile {
            id: "llm".into(),
            label: "LLM".into(),
            ..LlmProfile::default()
        });
        settings.active_asr_profile_id = Some("asr".into());
        settings.active_llm_profile_id = Some("llm".into());
        settings
    }

    #[test]
    fn defaults_are_valid() {
        let settings = Settings::default();
        assert_eq!(settings.schema_version, 3);
        assert!(settings.asr_profiles.is_empty());
        assert!(settings.llm_profiles.is_empty());
        assert_eq!(settings.active_asr_profile_id, None);
        assert_eq!(settings.active_llm_profile_id, None);
        assert_eq!(settings.cleanup.max_tokens, 1024);
        assert_eq!(settings.cleanup.temperature, 0.2);
        settings.validate().unwrap();
    }

    #[test]
    fn rounds_trip_json() {
        let settings = configured_settings();
        let json = serde_json::to_string_pretty(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(
            serde_json::to_value(&back).unwrap(),
            serde_json::to_value(&settings).unwrap()
        );
        assert!(back.dictation.cleanup_enabled);

        let back: Settings =
            serde_json::from_str(r#"{"mutated_by_future_version": true}"#).unwrap();
        assert!(back.hotkey.smart_gestures);
        assert!(back.hotkey.undo.is_empty());
        assert!(back.dictation.cleanup_enabled);
        assert!(!back.dictation.copy_only);
        assert!(!back.dictation.auto_learn_terms);
        assert_eq!(back.schema_version, 3);
    }

    #[test]
    fn canary_secret_is_not_serialized() {
        let mut value = serde_json::to_value(configured_settings()).unwrap();
        value["asr_profiles"][0]["api_key"] = "ovt-canary-secret".into();
        value["llm_profiles"][0]["secret"] = "ovt-canary-secret".into();
        let settings: Settings = serde_json::from_value(value).unwrap();
        let json = serde_json::to_string(&settings).unwrap();
        assert!(!json.contains("ovt-canary-secret"));
        assert!(!json.contains("api_key"));
        assert!(!json.contains("secret"));
    }

    #[test]
    fn resolved_defaults() {
        let asr = AsrProfile::default();
        assert_eq!(asr.engine, AsrEngine::UnisoundU2);
        assert_eq!(
            asr.resolved_base_url().as_deref(),
            Some("https://maas-api.unisound.com")
        );
        assert_eq!(asr.resolved_model().as_deref(), Some("u2-asr"));
        assert!(asr.is_configured());

        let llm = LlmProfile::default();
        assert_eq!(llm.engine, LlmEngine::Unisound);
        assert_eq!(llm.format, LlmApiFormat::OpenAiChat);
        assert_eq!(
            llm.resolved_base_url().as_deref(),
            Some("https://maas-api.unisound.com/v1")
        );
        assert_eq!(llm.resolved_model().as_deref(), Some("u2-flash"));
        assert!(llm.is_configured());

        let llm = LlmProfile {
            format: LlmApiFormat::AnthropicMessages,
            ..LlmProfile::default()
        };
        assert_eq!(
            llm.resolved_base_url().as_deref(),
            Some("https://maas-api.unisound.com/anthropic")
        );
        assert_eq!(llm.format.endpoint_suffix(), "/v1/messages");
    }

    #[test]
    fn explicit_builtin_url_and_model_win_and_only_resolution_trims() {
        let asr = AsrProfile {
            base_url: Some(" https://asr.example.com/root/// ".into()),
            model: Some(" u2-asr ".into()),
            ..AsrProfile::default()
        };
        assert_eq!(
            asr.resolved_base_url().as_deref(),
            Some("https://asr.example.com/root")
        );
        assert_eq!(asr.resolved_model().as_deref(), Some("u2-asr"));
        assert_eq!(
            asr.base_url.as_deref(),
            Some(" https://asr.example.com/root/// ")
        );

        let llm = LlmProfile {
            base_url: Some("https://llm.example.com/v1/".into()),
            model: Some("custom-model".into()),
            ..LlmProfile::default()
        };
        assert_eq!(
            llm.resolved_base_url().as_deref(),
            Some("https://llm.example.com/v1")
        );
        assert_eq!(llm.resolved_model().as_deref(), Some("custom-model"));
        assert_eq!(llm.base_url.as_deref(), Some("https://llm.example.com/v1/"));
    }

    #[test]
    fn local_endpoints_need_no_api_key() {
        let local_asr = AsrProfile {
            engine: AsrEngine::OpenaiCompatible,
            base_url: Some("http://127.0.0.1:8080/v1".into()),
            model: Some("whisper".into()),
            ..AsrProfile::default()
        };
        assert!(local_asr.is_local());
        let local_llm = LlmProfile {
            base_url: Some("http://localhost:11434/v1".into()),
            ..LlmProfile::default()
        };
        assert!(local_llm.is_local());
        let ipv6 = LlmProfile {
            base_url: Some("http://[::1]:11434/v1".into()),
            ..LlmProfile::default()
        };
        assert!(ipv6.is_local());
        let remote = LlmProfile {
            base_url: Some("https://api.example.com/v1".into()),
            ..LlmProfile::default()
        };
        assert!(!remote.is_local());
        // A preset without an explicit URL points at a remote service.
        assert!(!AsrProfile::default().is_local());
    }

    #[test]
    fn custom_profiles_require_explicit_base_and_model() {
        let mut settings = Settings::default();
        let mut asr = AsrProfile {
            id: "asr".into(),
            label: "ASR".into(),
            engine: AsrEngine::OpenaiCompatible,
            ..AsrProfile::default()
        };
        assert!(!asr.is_configured());
        settings.asr_profiles.push(asr.clone());
        assert!(settings.validate().is_err());
        asr.base_url = Some("https://api.example.com/v1".into());
        assert!(settings.validate().is_err());
        asr.model = Some("whisper".into());
        assert!(asr.is_configured());

        let mut llm = LlmProfile {
            id: "llm".into(),
            label: "LLM".into(),
            engine: LlmEngine::Custom,
            ..LlmProfile::default()
        };
        assert!(!llm.is_configured());
        settings.llm_profiles.push(llm.clone());
        assert!(settings.validate().is_err());
        llm.base_url = Some("https://api.example.com/v1".into());
        assert!(settings.validate().is_err());
        llm.model = Some("cleanup-model".into());
        llm.format = LlmApiFormat::OpenAiResponses;
        assert!(llm.is_configured());
        assert_eq!(llm.resolved_model().as_deref(), Some("cleanup-model"));
        settings.asr_profiles[0] = asr;
        settings.llm_profiles[0] = llm;
        settings.validate().unwrap();

        settings.llm_profiles[0].base_url = Some("   ".into());
        assert!(settings.validate().is_err());
    }

    #[test]
    fn validates_schema_ids_labels_and_active_profiles() {
        let mut settings = configured_settings();
        for schema_version in [0, 1, 2, 4] {
            settings.schema_version = schema_version;
            assert!(settings.validate().is_err());
        }
        settings.schema_version = 3;

        settings.asr_profiles[0].id = " ".into();
        assert!(settings.validate().is_err());
        settings.asr_profiles[0].id = "asr".into();
        settings.llm_profiles[0].label = " ".into();
        assert!(settings.validate().is_err());
        settings.llm_profiles[0].label = "LLM".into();

        settings.active_asr_profile_id = Some("missing".into());
        assert!(settings.validate().is_err());
        settings.active_asr_profile_id = Some("asr".into());
        settings.active_llm_profile_id = Some("missing".into());
        assert!(settings.validate().is_err());
        settings.active_llm_profile_id = Some("llm".into());
        settings.validate().unwrap();
    }

    #[test]
    fn rejects_duplicate_ids_globally() {
        let mut settings = configured_settings();
        settings.llm_profiles[0].id = "asr".into();
        settings.active_llm_profile_id = Some("asr".into());
        assert!(settings.validate().is_err());
    }

    #[test]
    fn rejects_bad_profile_urls() {
        for url in [
            "api.example.com",
            "/relative",
            "ftp://api.example.com",
            "https:///missing-host",
            "https://user:password@api.example.com",
            "https://api.example.com?token=value",
            "https://api.example.com#fragment",
            "http://api.example.com",
            "http://192.168.1.10",
        ] {
            let mut settings = Settings::default();
            settings.asr_profiles.push(AsrProfile {
                id: "asr".into(),
                label: "ASR".into(),
                base_url: Some(url.into()),
                ..AsrProfile::default()
            });
            assert!(settings.validate().is_err(), "ASR accepted {url}");
            settings.asr_profiles.clear();
            settings.llm_profiles.push(LlmProfile {
                id: "llm".into(),
                label: "LLM".into(),
                base_url: Some(url.into()),
                ..LlmProfile::default()
            });
            assert!(settings.validate().is_err(), "LLM accepted {url}");
        }
    }

    #[test]
    fn allows_loopback_http_and_explicit_insecure_http() {
        for host in ["localhost", "127.0.0.1", "[::1]", "[::ffff:127.0.0.1]"] {
            let mut settings = Settings::default();
            let url = format!("http://{host}/v1");
            settings.asr_profiles.push(AsrProfile {
                id: "asr".into(),
                label: "ASR".into(),
                base_url: Some(url.clone()),
                ..AsrProfile::default()
            });
            settings.llm_profiles.push(LlmProfile {
                id: "llm".into(),
                label: "LLM".into(),
                base_url: Some(url),
                ..LlmProfile::default()
            });
            settings.validate().unwrap();
        }

        let mut settings = Settings::default();
        settings.asr_profiles.push(AsrProfile {
            id: "asr".into(),
            label: "ASR".into(),
            base_url: Some("http://asr.example.com".into()),
            allow_insecure_http: true,
            ..AsrProfile::default()
        });
        settings.llm_profiles.push(LlmProfile {
            id: "llm".into(),
            label: "LLM".into(),
            base_url: Some("http://llm.example.com".into()),
            allow_insecure_http: true,
            ..LlmProfile::default()
        });
        settings.validate().unwrap();
    }

    #[test]
    fn u2_model_is_restricted() {
        let mut settings = Settings::default();
        let mut asr = AsrProfile {
            id: "asr".into(),
            label: "ASR".into(),
            ..AsrProfile::default()
        };
        settings.asr_profiles.push(asr.clone());
        asr.model = Some("whisper".into());
        settings.asr_profiles[0] = asr.clone();
        assert!(settings.validate().is_err());
        asr.model = Some(" u2-asr ".into());
        settings.asr_profiles[0] = asr;
        settings.validate().unwrap();
    }

    #[test]
    fn validates_cleanup_and_general_settings() {
        let mut settings = Settings::default();
        for max_tokens in [0, 8193] {
            settings.cleanup.max_tokens = max_tokens;
            assert!(settings.validate().is_err());
        }
        for max_tokens in [1, 8192] {
            settings.cleanup.max_tokens = max_tokens;
            settings.validate().unwrap();
        }
        for temperature in [-0.1, 2.1, f32::NAN] {
            settings.cleanup.temperature = temperature;
            assert!(settings.validate().is_err());
        }
        for temperature in [0.0, 2.0] {
            settings.cleanup.temperature = temperature;
            settings.validate().unwrap();
        }
        settings.dictation.translate_target = " ".into();
        assert!(settings.validate().is_err());
        settings.dictation.translate_target = "English".into();
        settings.hotkey.dictate = "".into();
        assert!(settings.validate().is_err());
    }

    #[test]
    fn custom_instruction_is_optional_but_bounded() {
        let mut settings = Settings::default();
        settings.validate().unwrap();
        settings.dictation.custom_instruction = "Use British spelling.".into();
        settings.validate().unwrap();
        settings.dictation.custom_instruction = "长".repeat(MAX_CUSTOM_INSTRUCTION_CHARS + 1);
        assert!(settings.validate().is_err());
        settings.dictation.custom_instruction = String::new();
        settings.dictation.notes_template = "Summary\nDecisions\nAction items".into();
        settings.validate().unwrap();
        settings.dictation.notes_template = "x".repeat(MAX_NOTES_TEMPLATE_CHARS + 1);
        assert!(settings.validate().is_err());
    }

    #[test]
    fn extended_defaults_and_validation() {
        let mut settings = Settings::default();
        assert_eq!(settings.audio.max_recording_seconds, 540);
        assert_eq!(settings.history.pending_retention_days, 7);
        assert_eq!(settings.history.auto_backup_days, Some(7));
        assert_eq!(settings.history.audio_budget_mb, None);
        let legacy_history: HistorySettings =
            serde_json::from_str(r#"{"retention_days":7,"keep_audio":false}"#).unwrap();
        assert_eq!(
            legacy_history.auto_backup_days,
            Some(7),
            "older settings files start backing up weekly"
        );
        assert!(!settings.audio.prewarm);
        assert!(settings.ui.close_to_tray);
        assert!(settings.ui.check_for_updates);
        let legacy_ui: UiSettings =
            serde_json::from_str(r#"{"locale":"en","theme":"dark","close_to_tray":false}"#)
                .unwrap();
        assert!(
            legacy_ui.check_for_updates,
            "older settings files opt in to update checks"
        );
        assert_eq!(settings.ui.onboarding_completed, None);
        assert_eq!(settings.dictation.default_mode, SessionMode::Dictate);

        settings.context.max_caret_chars = 4001;
        assert!(settings.validate().is_err());
        settings.context.max_caret_chars = 4000;
        settings.audio.max_recording_seconds = 59;
        assert!(settings.validate().is_err());
        settings.audio.max_recording_seconds = 3601;
        assert!(settings.validate().is_err());
        settings.audio.max_recording_seconds = 3600;
        settings.audio.auto_stop_silence_seconds = Some(1);
        assert!(settings.validate().is_err());
        settings.audio.auto_stop_silence_seconds = Some(11);
        assert!(settings.validate().is_err());
        settings.audio.auto_stop_silence_seconds = Some(3);
        settings.validate().unwrap();
        settings.audio.input_gain_db = 25.0;
        assert!(settings.validate().is_err());
        settings.audio.input_gain_db = 12.0;
        settings.validate().unwrap();
        settings.audio.input_gain_db = 0.0;
        settings.audio.auto_stop_silence_seconds = None;
        settings.validate().unwrap();
        settings.history.pending_retention_days = 0;
        assert!(settings.validate().is_err());
        settings.history.pending_retention_days = 31;
        assert!(settings.validate().is_err());
        settings.history.pending_retention_days = 30;
        settings.history.auto_backup_days = Some(0);
        assert!(settings.validate().is_err());
        settings.history.auto_backup_days = Some(31);
        assert!(settings.validate().is_err());
        settings.history.auto_backup_days = None;
        settings.validate().unwrap();
        settings.history.auto_backup_days = Some(30);
        settings.history.audio_budget_mb = Some(99);
        assert!(settings.validate().is_err());
        settings.history.audio_budget_mb = Some(102_401);
        assert!(settings.validate().is_err());
        settings.history.audio_budget_mb = None;
        settings.validate().unwrap();
        settings.history.audio_budget_mb = Some(1024);
        settings.validate().unwrap();
        settings.dictation.default_tone = "x".repeat(501);
        assert!(settings.validate().is_err());
        settings.dictation.default_tone.clear();
        settings.dictation.app_tones.push(AppTone {
            app: "Slack".into(),
            style: "brief".into(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        });
        settings.dictation.app_tones.push(AppTone {
            app: "slack".into(),
            style: "other".into(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        });
        assert!(settings.validate().is_err());
        settings.dictation.app_tones.pop();
        settings.validate().unwrap();

        // Text replacements: non-empty unique sources, bounded lengths.
        settings.dictation.replacements.push(Replacement {
            from: String::new(),
            to: "x".into(),
        });
        assert!(settings.validate().is_err());
        settings.dictation.replacements[0].from = "cube cronets".into();
        settings.dictation.replacements[0].to = "Kubernetes".into();
        settings.validate().unwrap();
        settings.dictation.replacements.push(Replacement {
            from: "Cube Cronets".into(),
            to: "K8s".into(),
        });
        assert!(settings.validate().is_err());
        settings.dictation.replacements[1].from = "x".repeat(MAX_REPLACEMENT_FROM_CHARS + 1);
        assert!(settings.validate().is_err());
        settings.dictation.replacements[1].from = "short".into();
        settings.dictation.replacements[1].to = "y".repeat(MAX_REPLACEMENT_TO_CHARS + 1);
        assert!(settings.validate().is_err());
        settings.dictation.replacements.clear();
        settings.validate().unwrap();
    }

    #[test]
    fn app_tone_overrides_default_tone() {
        let mut settings = Settings::default();
        settings.dictation.default_tone = "concise".into();
        assert_eq!(
            settings.dictation.tone_for_app(Some("TextEdit")),
            Some("concise".into())
        );
        settings.dictation.app_tones.push(AppTone {
            app: "slack".into(),
            style: "friendly".into(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        });
        assert_eq!(
            settings.dictation.tone_for_app(Some("Slack")),
            Some("friendly".into())
        );
        // Padded app names still match; empty styles fall through to default.
        settings.dictation.app_tones = vec![
            AppTone {
                app: " Code ".into(),
                style: "technical".into(),
                skip_cleanup: None,
                copy_only: None,
                cjk_spacing: None,
                drop_trailing_period: None,
                language: None,
                punctuation_style: None,
                translate_target: None,
                mode: None,
                skip_history: None,
                disabled: None,
                press_enter: None,
            },
            AppTone {
                app: "notepad".into(),
                style: "  ".into(),
                skip_cleanup: Some(true),
                copy_only: None,
                cjk_spacing: None,
                drop_trailing_period: None,
                language: None,
                punctuation_style: None,
                translate_target: None,
                mode: None,
                skip_history: None,
                disabled: None,
                press_enter: None,
            },
        ];
        assert_eq!(
            settings.dictation.tone_for_app(Some("Code")),
            Some("technical".into())
        );
        assert_eq!(
            settings.dictation.tone_for_app(Some("Notepad")),
            Some("concise".into())
        );
        assert!(settings.dictation.skips_cleanup_for_app(Some("Notepad")));
        assert!(!settings.dictation.skips_cleanup_for_app(Some("Code")));
        assert!(!settings.dictation.skips_cleanup_for_app(None));
    }

    #[test]
    fn app_rule_overrides_output_formatting() {
        let mut settings = Settings::default();
        settings.dictation.cjk_spacing = true;
        settings.dictation.drop_trailing_period = false;
        settings.dictation.punctuation_style = PunctuationStyle::HalfWidth;
        // No rule: the global formatting is used unchanged.
        let plain = settings.dictation.formatting_for_app(Some("Notepad"));
        assert!(plain.cjk_spacing);
        assert!(!plain.drop_trailing_period);
        assert_eq!(plain.punctuation_style, PunctuationStyle::HalfWidth);
        settings.dictation.app_tones = vec![AppTone {
            app: "slack".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: Some(false),
            drop_trailing_period: Some(true),
            language: None,
            punctuation_style: Some(PunctuationStyle::CjkFullWidth),
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        }];
        let slack = settings.dictation.formatting_for_app(Some("Slack"));
        assert!(!slack.cjk_spacing);
        assert!(slack.drop_trailing_period);
        assert_eq!(slack.punctuation_style, PunctuationStyle::CjkFullWidth);
        // Fields the rule does not set keep following the global settings.
        settings.dictation.app_tones[0].cjk_spacing = None;
        settings.dictation.app_tones[0].punctuation_style = None;
        let partial = settings.dictation.formatting_for_app(Some("Slack"));
        assert!(partial.cjk_spacing);
        assert!(partial.drop_trailing_period);
        assert_eq!(partial.punctuation_style, PunctuationStyle::HalfWidth);
    }

    #[test]
    fn app_rule_overrides_recognition_language() {
        let mut settings = Settings::default();
        settings.dictation.language = Some("en-US".into());
        assert_eq!(
            settings
                .dictation
                .language_for_app(Some("Slack"))
                .as_deref(),
            Some("en-US")
        );
        settings.dictation.app_tones = vec![AppTone {
            app: "wechat".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: Some("zh-CN".into()),
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        }];
        assert_eq!(
            settings
                .dictation
                .language_for_app(Some("WeChat"))
                .as_deref(),
            Some("zh-CN")
        );
        // "auto" forces detection for that app even though the global picker
        // names a language.
        settings.dictation.app_tones[0].language = Some("auto".into());
        assert_eq!(settings.dictation.language_for_app(Some("WeChat")), None);
        // No rule language follows the global setting again.
        settings.dictation.app_tones[0].language = None;
        assert_eq!(
            settings
                .dictation
                .language_for_app(Some("WeChat"))
                .as_deref(),
            Some("en-US")
        );
    }

    #[test]
    fn app_rule_overrides_translation_target() {
        let mut settings = Settings::default();
        settings.dictation.translate_target = "English".into();
        assert_eq!(
            settings.dictation.translate_target_for_app(Some("Slack")),
            "English"
        );
        settings.dictation.app_tones = vec![AppTone {
            app: "wechat".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: Some("Chinese (Simplified)".into()),
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        }];
        assert_eq!(
            settings.dictation.translate_target_for_app(Some("WeChat")),
            "Chinese (Simplified)"
        );
        // A blank rule value follows the global target again.
        settings.dictation.app_tones[0].translate_target = Some("   ".into());
        assert_eq!(
            settings.dictation.translate_target_for_app(Some("WeChat")),
            "English"
        );
    }

    #[test]
    fn app_rule_overrides_session_mode() {
        let mut settings = Settings::default();
        assert_eq!(settings.dictation.mode_for_app(Some("Obsidian")), None);
        settings.dictation.app_tones = vec![AppTone {
            app: "obsidian".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: Some(SessionMode::Notes),
            skip_history: None,
            disabled: None,
            press_enter: None,
        }];
        assert_eq!(
            settings.dictation.mode_for_app(Some("Obsidian")),
            Some(SessionMode::Notes)
        );
        assert_eq!(settings.dictation.mode_for_app(Some("Slack")), None);
        // Only the primary action is redirected; a mode started on purpose wins.
        assert_eq!(
            settings
                .dictation
                .mode_for_session(SessionMode::Dictate, Some("Obsidian")),
            SessionMode::Notes
        );
        assert_eq!(
            settings
                .dictation
                .mode_for_session(SessionMode::Translate, Some("Obsidian")),
            SessionMode::Translate
        );
        // A rule can never turn dictation into selection editing.
        settings.dictation.app_tones[0].mode = Some(SessionMode::EditSelection);
        assert_eq!(
            settings
                .dictation
                .mode_for_session(SessionMode::Dictate, Some("Obsidian")),
            SessionMode::Dictate
        );
        // A rule without a mode keeps following the Home picker.
        settings.dictation.app_tones[0].mode = None;
        assert_eq!(settings.dictation.mode_for_app(Some("Obsidian")), None);
    }

    #[test]
    fn app_rule_overrides_clipboard_only_delivery() {
        let mut settings = Settings::default();
        assert!(!settings.dictation.copy_only_for_app(Some("Slack")));
        settings.dictation.copy_only = true;
        assert!(settings.dictation.copy_only_for_app(None));
        settings.dictation.app_tones = vec![AppTone {
            app: "slack".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: Some(false),
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        }];
        // The rule turns typing back on for one app while everything else
        // stays on the clipboard.
        assert!(!settings.dictation.copy_only_for_app(Some("Slack")));
        assert!(settings.dictation.copy_only_for_app(Some("Notepad")));
        settings.dictation.app_tones[0].copy_only = Some(true);
        assert!(settings.dictation.copy_only_for_app(Some("Slack")));
    }

    #[test]
    fn app_rule_can_pause_dictation_for_one_app() {
        let mut settings = Settings::default();
        assert!(!settings.dictation.is_disabled_for_app(Some("Bitwarden")));
        assert!(!settings.dictation.is_disabled_for_app(None));
        settings.dictation.app_tones = vec![AppTone {
            app: "bitwarden".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: Some(true),
            press_enter: None,
        }];
        assert!(settings.dictation.is_disabled_for_app(Some("Bitwarden")));
        // Only the named app is paused; every other window still dictates.
        assert!(!settings.dictation.is_disabled_for_app(Some("Slack")));
        assert!(!settings.dictation.is_disabled_for_app(None));
        // A rule that only styles an app never pauses it.
        settings.dictation.app_tones[0].disabled = None;
        assert!(!settings.dictation.is_disabled_for_app(Some("Bitwarden")));
    }

    #[test]
    fn app_rule_can_skip_history_for_one_app() {
        let mut settings = Settings::default();
        assert!(!settings.dictation.skips_history_for_app(Some("Journal")));
        settings.dictation.app_tones = vec![AppTone {
            app: "journal".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: Some(true),
            disabled: None,
            press_enter: None,
        }];
        assert!(settings.dictation.skips_history_for_app(Some("Journal")));
        assert!(!settings.dictation.skips_history_for_app(Some("Slack")));
        // Turning the rule off stores history again.
        settings.dictation.app_tones[0].skip_history = None;
        assert!(!settings.dictation.skips_history_for_app(Some("Journal")));
    }

    #[test]
    fn app_rule_can_send_after_inserting() {
        let mut settings = Settings::default();
        // Never by default: Enter is destructive in plenty of apps.
        assert!(!settings.dictation.presses_enter_for_app(Some("Slack")));
        assert!(!settings.dictation.presses_enter_for_app(None));
        settings.dictation.app_tones = vec![AppTone {
            app: "slack".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: Some(true),
        }];
        assert!(settings.dictation.presses_enter_for_app(Some("Slack")));
        assert!(!settings.dictation.presses_enter_for_app(Some("Notepad")));
        settings.dictation.app_tones[0].press_enter = Some(false);
        assert!(!settings.dictation.presses_enter_for_app(Some("Slack")));
    }

    #[test]
    fn backup_merge_keeps_existing_snippets_and_rules() {
        let mut snippets = vec![Snippet {
            trigger: "my email".into(),
            text: "me@example.com".into(),
        }];
        let added = merge_snippets(
            &mut snippets,
            &[
                Snippet {
                    trigger: "My Email".into(),
                    text: "other@example.com".into(),
                },
                Snippet {
                    trigger: "   ".into(),
                    text: "ignored".into(),
                },
                Snippet {
                    trigger: "office".into(),
                    text: "1 Main St".into(),
                },
            ],
        );
        assert_eq!(added, 1);
        assert_eq!(snippets.len(), 2);
        // The local cue keeps its own text.
        assert_eq!(snippets[0].text, "me@example.com");
        assert_eq!(snippets[1].trigger, "office");

        let mut replacements = vec![Replacement {
            from: "cube cronets".into(),
            to: "Kubernetes".into(),
        }];
        let added = merge_replacements(
            &mut replacements,
            &[
                Replacement {
                    from: "Cube Cronets".into(),
                    to: "Other".into(),
                },
                Replacement {
                    from: "".into(),
                    to: "ignored".into(),
                },
                Replacement {
                    from: "my company".into(),
                    to: "Acme".into(),
                },
            ],
        );
        assert_eq!(added, 1);
        assert_eq!(replacements[0].to, "Kubernetes");
        assert_eq!(replacements[1].from, "my company");
    }

    #[test]
    fn personalization_file_merges_without_overwriting_local_choices() {
        let mut settings = Settings::default();
        settings.dictation.app_tones = vec![AppTone {
            app: "slack".into(),
            style: String::new(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: Some(true),
        }];
        let file = PersonalizationFile::parse(
            r#"{
                "app": "oh-my-voice-type",
                "version": 1,
                "snippets": [
                    {"trigger": "my email", "text": "me@example.com"},
                    {"trigger": "  ", "text": "ignored"}
                ],
                "replacements": [{"from": "teh", "to": "the"}],
                "app_rules": [
                    {"app": "", "style": "ignored"},
                    {"app": "Slack", "style": "terse"},
                    {"app": " Notion ", "style": "brief"}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            merge_snippets(&mut settings.dictation.snippets, &file.snippets),
            1
        );
        assert_eq!(
            merge_replacements(&mut settings.dictation.replacements, &file.replacements),
            1
        );
        assert_eq!(
            merge_app_rules(&mut settings.dictation.app_tones, &file.app_rules),
            1
        );
        // The local Slack rule keeps sending Enter; only Notion was added.
        assert_eq!(settings.dictation.app_tones.len(), 2);
        assert_eq!(settings.dictation.app_tones[0].press_enter, Some(true));
        assert_eq!(settings.dictation.app_tones[1].app, "Notion");
        settings.validate().unwrap();

        // A file from another app or a newer version is refused, not merged.
        assert!(PersonalizationFile::parse(r#"{"app":"other","version":1}"#).is_err());
        assert!(PersonalizationFile::parse(r#"{"app":"oh-my-voice-type","version":9}"#).is_err());
    }

    #[test]
    fn legacy_dto_parses_flat_json() {
        let legacy: LegacySettings = serde_json::from_str(r#"{
            "hotkey": {"dictate": "ctrl", "smart_gestures": false},
            "dictation": {"language": "en-US", "cleanup_enabled": false},
            "asr": {"engine": "openai_compatible", "base_url": "https://asr.example.com/v1", "model": "whisper", "extra_options": [["hotwords", "yes"]]},
            "llm": {"engine": "unisound", "format": "anthropic_messages", "base_url": "https://llm.example.com/anthropic", "model": "u2-flash", "max_tokens": 2048, "temperature": 0.7},
            "context": {"include_caret_context": true},
            "history": {"retention_days": 7},
            "audio": {"mic_device": "USB mic"},
            "ui": {"locale": "zh-CN", "theme": "dark"}
        }"#).unwrap();
        let settings = Settings::migrate_legacy(legacy);
        settings.validate().unwrap();
        assert_eq!(settings.hotkey.dictate, "ctrl");
        assert!(!settings.hotkey.smart_gestures);
        assert_eq!(settings.dictation.language.as_deref(), Some("en-US"));
        assert!(!settings.dictation.cleanup_enabled);
        assert_eq!(settings.asr_profiles[0].engine, AsrEngine::OpenaiCompatible);
        assert_eq!(
            settings.asr_profiles[0].extra_options,
            vec![("hotwords".into(), "yes".into())]
        );
        assert_eq!(
            settings.llm_profiles[0].format,
            LlmApiFormat::AnthropicMessages
        );
        assert_eq!(settings.cleanup.max_tokens, 2048);
        assert_eq!(settings.cleanup.temperature, 0.7);
        assert!(settings.context.include_caret_context);
        assert_eq!(settings.history.retention_days, Some(7));
        assert_eq!(settings.audio.mic_device.as_deref(), Some("USB mic"));
        assert_eq!(settings.ui.locale, "zh-CN");
        assert_eq!(settings.ui.theme, "dark");
    }

    #[test]
    fn legacy_migration_preserves_input_and_is_idempotent() {
        let mut legacy = LegacySettings::default();
        legacy.hotkey.dictate = "right-opt".into();
        legacy.hotkey.smart_gestures = false;
        legacy.hotkey.dictate_alt = Some("right-alt".into());
        legacy.dictation.language = Some("auto".into());
        legacy.dictation.app_tones.push(AppTone {
            app: "slack".into(),
            style: "concise".into(),
            skip_cleanup: None,
            copy_only: None,
            cjk_spacing: None,
            drop_trailing_period: None,
            language: None,
            punctuation_style: None,
            translate_target: None,
            mode: None,
            skip_history: None,
            disabled: None,
            press_enter: None,
        });
        legacy.dictation.translate_target = "Chinese".into();
        legacy.asr = LegacyAsrSettings {
            engine: AsrEngine::OpenaiCompatible,
            base_url: "https://asr.example.com/v1/".into(),
            model: "whisper".into(),
            extra_options: vec![("temperature".into(), "0".into())],
        };
        legacy.llm = LegacyLlmSettings {
            engine: LlmEngine::Unisound,
            format: LlmApiFormat::AnthropicMessages,
            base_url: "https://llm.example.com/anthropic/".into(),
            model: "u2-flash".into(),
            max_tokens: 2048,
            temperature: 0.7,
        };
        legacy.context.include_app_context = false;
        legacy.context.include_caret_context = true;
        legacy.context.max_caret_chars = 123;
        legacy.history.retention_days = None;
        legacy.history.keep_audio = true;
        legacy.audio.mic_device = Some("USB mic".into());
        legacy.audio.mute_output_while_dictating = true;
        legacy.ui.locale = "zh-CN".into();
        legacy.ui.theme = "dark".into();

        let original = serde_json::to_value(&legacy).unwrap();
        let first = Settings::migrate_legacy(legacy.clone());
        let second = Settings::migrate_legacy(legacy.clone());
        assert_eq!(
            serde_json::to_value(&first).unwrap(),
            serde_json::to_value(&second).unwrap()
        );
        assert_eq!(serde_json::to_value(&legacy).unwrap(), original);
        first.validate().unwrap();

        assert_eq!(
            first.active_asr_profile_id.as_deref(),
            Some("legacy-asr-profile")
        );
        assert_eq!(
            first.active_llm_profile_id.as_deref(),
            Some("legacy-llm-profile")
        );
        assert_eq!(first.asr_profiles[0].id, "legacy-asr-profile");
        assert_eq!(
            first.asr_profiles[0].credential_id.as_deref(),
            Some("legacy-asr-credential")
        );
        assert_eq!(
            first.asr_profiles[0].base_url.as_deref(),
            Some(legacy.asr.base_url.as_str())
        );
        assert_eq!(first.asr_profiles[0].model.as_deref(), Some("whisper"));
        assert_eq!(
            first.asr_profiles[0].extra_options,
            legacy.asr.extra_options
        );
        assert_eq!(first.llm_profiles[0].id, "legacy-llm-profile");
        assert_eq!(
            first.llm_profiles[0].credential_id.as_deref(),
            Some("legacy-llm-credential")
        );
        assert_eq!(first.llm_profiles[0].engine, legacy.llm.engine);
        assert_eq!(first.llm_profiles[0].format, legacy.llm.format);
        assert_eq!(
            first.llm_profiles[0].base_url.as_deref(),
            Some(legacy.llm.base_url.as_str())
        );
        assert_eq!(first.llm_profiles[0].model.as_deref(), Some("u2-flash"));
        assert_eq!(first.cleanup.max_tokens, legacy.llm.max_tokens);
        assert_eq!(first.cleanup.temperature, legacy.llm.temperature);
        assert_eq!(first.hotkey, legacy.hotkey);
        assert_eq!(first.dictation, legacy.dictation);
        assert_eq!(first.context, legacy.context);
        assert_eq!(first.history, legacy.history);
        assert_eq!(first.audio, legacy.audio);
        assert_eq!(first.ui, legacy.ui);
    }

    #[test]
    fn legacy_builtin_explicit_url_is_preserved() {
        let legacy = LegacySettings {
            asr: LegacyAsrSettings {
                engine: AsrEngine::UnisoundU2,
                base_url: "https://asr.example.com/custom/".into(),
                model: "u2-asr".into(),
                extra_options: Vec::new(),
            },
            llm: LegacyLlmSettings {
                engine: LlmEngine::Unisound,
                format: LlmApiFormat::OpenAiChat,
                base_url: "https://llm.example.com/v1/".into(),
                model: String::new(),
                ..LegacyLlmSettings::default()
            },
            ..LegacySettings::default()
        };
        let settings = Settings::migrate_legacy(legacy);
        settings.validate().unwrap();
        assert_eq!(
            settings.asr_profiles[0].resolved_base_url().as_deref(),
            Some("https://asr.example.com/custom")
        );
        assert_eq!(
            settings.asr_profiles[0].resolved_model().as_deref(),
            Some("u2-asr")
        );
        assert_eq!(
            settings.llm_profiles[0].resolved_base_url().as_deref(),
            Some("https://llm.example.com/v1")
        );
        assert_eq!(
            settings.llm_profiles[0].resolved_model().as_deref(),
            Some("u2-flash")
        );
    }

    #[test]
    fn legacy_migration_ignores_secret_fields() {
        let legacy: LegacySettings = serde_json::from_str(
            r#"{
            "api_key": "ovt-canary-secret",
            "asr": {"api_key": "ovt-canary-secret"},
            "llm": {"secret": "ovt-canary-secret"}
        }"#,
        )
        .unwrap();
        let settings = Settings::migrate_legacy(legacy);
        let json = serde_json::to_string(&settings).unwrap();
        assert!(!json.contains("ovt-canary-secret"));
        assert!(!json.contains("api_key"));
        assert!(!json.contains("secret"));
    }
}
