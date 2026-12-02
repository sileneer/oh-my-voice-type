# Handover (2026-12-02, session 5)

The ongoing goal is to add features learned from other voice-typing apps (Typeless, WeChat/Doubao input methods, NetEase 叭哥说, Tencent ChatterFly) and ship patch releases. The user reviews and publishes each draft release themselves.

## State

- **v0.1.4 was published on 2026-12-02** (`isDraft=false`, `latest.json` + `SHA256SUMS.txt` uploaded).
- **v0.1.5 was cut from `main` at `6ec879e`** with
  `node scripts/release.mjs patch --push --check`; workflow
  `46783582043` is building the installers and will leave a draft release
  for the user to review. Do not approve/publish without their go-ahead.
- Draft notes: `CHANGELOG.md` `## [0.1.5] - 2026-12-02` (30+ features).
- After the tag, `main` continues with unreleased `[Unreleased]`:
  - `16db9fb` retry all interrupted sessions (History recovery header button;
    mock now removes a pending task on `pending_retry`).
  - `811b365` undo hotkey (`HotkeySettings.undo`, one-shot action worker with
    `HotkeyAction::{TranslateSelection, UndoLastInsertion}`, field in Modes and
    hotkeys, duplicate detection).
  - `3ce4c5a` pin defaults for settings written before `undo`,
    `copy_only` and `auto_learn_terms`.
  - `41314f6` translation target per app (`AppTone.translate_target`,
    `DictationSettings::translate_target_for_app`; the target computed in
    `start()` after capturing the app, and a different Home picker still wins).
- Open advisory: Dependabot reports 1 moderate alert on the default branch
  (`security/dependabot/2`); the API token cannot read it and npm audit is
  clean, so it is likely a Rust crate. Worth inspecting when convenient.
- **Main has a large unreleased 0.1.5 on top of the 0.1.4 tag**, all CI green
  at `01dc479`:
  - `ce0ed8c` Ask mode, dictation-language picker, undo last insertion,
    copy-original in history.
  - `43f1f49` translate a selection in place (tray + Home button), tone presets,
    33 more translation languages.
  - `a96c26b` per-app cleanup bypass, translate-selection hotkey.
  - `179eb8a` launch at login (`tauri-plugin-autostart`, `--autostart` starts in
    the tray), with login-item rollback on save failure (`c191dc8`).
  - `a6330dd` Markdown history export, quick dictation-language switch on Home,
    bulk dictionary entry.
  - `69ff4ac` Notes mode (structured notes, 5th mode, hotkey, tray, filter).
  - `69c16ea` history filter by app (`history_apps` command).
  - `0908886` Chinese localization for undo/selection/login errors; README and
    dev-guide mention Notes.
  - `01dc479` suggested dictionary terms from AI corrections
    (`dictionary::suggest_terms`, `history_suggest_terms` command, details UI).
  - `f887e0a` per-app output formatting overrides (`AppTone.cjk_spacing` /
    `drop_trailing_period`, `DictationSettings::formatting_for_app`, also used
    by translate-selection).
  - `5865a2f` hands-free auto-stop: `audio.auto_stop_silence_seconds` (off,
    2–10 s), `SilenceAutoStop` / `SILENCE_LEVEL` in `ovt-core/src/dictation.rs`
    ticked from the session loop.
  - `91358dc` JSON history backup/restore (`HistoryRepo::backup`,
    `insert_if_absent`, `import_backup`; `export_history_backup` /
    `import_history_backup` commands; History export dropdown + Restore).
  - `e484579` per-app recognition language (`AppTone.language`,
    `DictationSettings::language_for_app`, "auto" forces detection).
  - `f11b698` deterministic text replacements (`Replacement` in config,
    `postprocess::apply_replacements`/`replace_inline_rules`, replacement
    editor in Settings → Personalization; Dictate/Notes only).
  - `0acf499` seven-day activity chart on Home (`HistoryRepo::daily_usage`,
    `history_daily` command, `UsageStats` bars).
  - `9494f8d` snippet placeholders `{date}`/`{time}`/`{datetime}`
    (`PlaceholderValues`/`expand_placeholders` in postprocess, chrono dep,
    also filled by the whole-snippet fast path).
  - `38bd53f` per-app punctuation style (`AppTone.punctuation_style`, fourth
    select in the app rule card).
  - `d4ef836` one-click replacement from history
    (`dictionary::suggest_replacement`, `history_suggest_replacement`, button
    in the details sheet; mock now emits `settings:changed` on save).
  - `8f421bf` history backups carry the personal dictionary
    (`HistoryBackup.dictionary`, `parse_backup`, `ImportSummary.terms`,
    `DictionaryStore::merge`, restore toast reports merged terms).
  - `cfbdd8e` insert a stored history entry again
    (`dictation::insert_stored_text`, `history_reinsert` command, button in
    the details sheet; window steps aside, undo/tray still work).
  - `db27a87` spoken undo (`postprocess::is_scratch_command`,
    `DictationInput::allow_scratch_command` / `DictationOutcome::scratch`,
    host runs `undo_last_insertion`; gated by `dictation.voice_commands` and a
    recent undoable insertion).
  - `2946bf5` clipboard-only mode (`DictationSettings::copy_only`; the live
    insert closure returns `DeliverySkipped` so the standard copy fallback
    handles it; toggle in Modes and hotkeys; `044d3f4` keeps it quiet).
  - `1574e66` Copy / Insert again buttons on the Home recent list.
  - `aba4c17` edit the last dictation: the edit hotkey with nothing selected
    falls back to the most recent insertion in the same app
    (`last_insertion_for_edit`, `EDIT_LAST_WINDOW` 300 s, tail verified with
    `text_before_caret`, then `platform::delete_backwards` + insert; new hint
    on Home). Only exercised by compile/tests, not yet on a real device.
  - `e23e209` edit stored history text (`HistoryRepo::update_final_text`,
    `history_update_text`, inline editor in the details sheet; raw text kept).
  - `a7c639e` opt-in auto-learn of corrected names
    (`dictation.auto_learn_terms`; after a dictate/notes take the host runs
    `suggest_terms` + `DictionaryStore::merge`; toggle in Personal dictionary).
    Also fixed the Personalization save dropping the new dictation field.
  - `0650c6a` save a history entry as a voice snippet
    (`history_add_snippet` in commands, cue dialog in the details sheet; the
    command validates length/duplicates and emits `settings:changed`).
  - `[Unreleased]` in `CHANGELOG.md` lists all of it.
- Next release should be `0.1.5` once 0.1.4 is published: move the
  `[Unreleased]` block under `## [0.1.5] - <date>` and run
  `node scripts/release.mjs minor --push`.

## Gotchas met this session

- `i18n.ts` `MessageKey` is `keyof typeof en`: every key needs an EN and a ZH
  entry; duplicates only fail at `npm run build` (tsc), not vitest.
- The mock history entry index 3 deliberately has raw "cube cronets" and final
  "Kubernetes" so the suggestion block is previewable with `?mock=1`.
- `suggest_terms` only reports one local replacement span: it requires common
  prefix+suffix context, rejects insertions/deletions, filters stopwords,
  existing terms, single CJK chars, and short lowercase Latin words.
- `DictationInput::apply_app_rules` is false for history reprocessing; per-app
  cleanup bypass applies to live sessions and pending retries.
- `DictationPanel` has two comboboxes (language + translate target); tests use
  accessible names.
- The Vite background process sometimes survives `StopCommand`; kill the
  listener on port 5173 before starting another preview.

## Candidate next features

- Streaming/partial transcript preview (needs a streaming ASR provider).
- Unbounded long-form recording with chunked ASR (WeChat AI recorder parity).
- Snippet placeholders such as `{date}` / `{time}` (needs a local-time format).
- Voiceprint or noise filtering (provider-level; not feasible locally yet).
- History "insert again" into the previous app (focus handoff needs care).
