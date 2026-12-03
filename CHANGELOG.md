# Changelog

All notable changes to `oh-my-voice-type` are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.6] - 2026-12-03

A small follow-up to 0.1.5.

### Fixed
- Messages such as "dictation is paused" or "this session is already being retried" no longer start with "invalid configuration:", which made routine notices look like errors.

### Installation notes
- **Windows**: Download the `*-setup.exe` installer (per-user NSIS install, no admin privileges required). If SmartScreen warns about an unrecognized app, click **More info → Run anyway**.
- **macOS**: Download the `*-universal.dmg` image and drag the app to **Applications**. Because this release is ad-hoc signed and not yet notarized by Apple, run `xattr -rd com.apple.quarantine "/Applications/oh-my-voice-type.app"` if macOS reports the app as damaged, then grant Microphone, Accessibility, and Input Monitoring permissions when prompted.

## [0.1.5] - 2026-12-03

A large release. The main additions are three new modes (Ask, Notes, translating a selection in place), per-app rules, meeting-length recordings, local backups and many more History tools.

### Added

#### Dictation and modes
- **Ask mode**: speak a question and the answer is typed at the cursor. It answers about the selected text when there is a selection. With *Use the clipboard as Ask context* on, it uses the clipboard instead when nothing is selected (capped at 4,000 characters, never read from a password field). Start it from Home, the tray or its own hotkey.
- **Notes mode**: speak freely and get structured notes. Set your own outline (Settings → Modes and hotkeys → *Notes outline*) or fill it from the Meeting, Standup, Interview or Lecture presets.
- **Translate a selection in place** from the tray, from Home or with a hotkey, without recording. Translation now has 106 target languages, chosen from a searchable list.
- **Dictation language**: pick from 35 recognition languages (default Auto detect) in Settings or on Home. Home also has a tone picker.
- **Edit the last dictation by voice**: the *Edit selection* hotkey with nothing selected rewrites the text you just dictated, after checking the cursor is still right after it.
- **Undo the last insertion** from the tray, with a hotkey, or by saying "scratch that" ("撤销", "删除刚才的") on its own. It works for two minutes and refuses if focus moved or the text before the cursor changed.
- **Spoken Chinese punctuation** (off by default): say "逗号", "句号", "问号" and similar on their own to insert the mark.
- **Custom instructions** added to every AI request, for standing preferences such as British spelling.
- **Auto-stop** (off by default): hands-free dictation ends after 2 to 8 seconds of silence.
- **Clipboard-only delivery** (off by default): put the result on the clipboard instead of typing it, for apps that block simulated keys.
- **Automatic retry**: a dropped connection, timeout, rate limit or 5xx from the speech or AI provider is retried once before the take fails.
- **Long recordings**: the limit can be set up to 3600 seconds. Takes stream to disk while recording. A recording above the provider's upload limit (24 MB for OpenAI-compatible endpoints) is split at quiet points and sent in parts, and the pill shows *Transcribing part 2 of 3*. The pill counts down the last 30 seconds, and a warning comes a minute before the limit.
- **Local model servers** on `localhost`, `127.x` or `::1` (whisper.cpp, Ollama, LM Studio) work without an API key.
- Provider HTTP connections are reused between takes, which shortens the wait for text.

#### Per-app rules (Settings → Personalization → Tone by app)
- A rule can now skip AI cleanup, choose the mode, pin the recognition language or translation target, override spacing, final full stop and punctuation width, deliver by clipboard only, press Enter after inserting (for chat windows), keep the app out of history (no transcript or recording stored), or turn voice input off for that app.
- The app field suggests apps you have already dictated in.

#### Personalization
- **Text replacements**: fixed find-and-replace rules applied after cleanup. Latin text matches whole words, and an empty replacement deletes the phrase. Replacements and snippets can use `{date}`, `{time}` and `{datetime}`.
- **Personal dictionary**: import and export a term list, filter the list, see how often each term was used and sort by use or A–Z, and add several terms at once with commas. A hotkey adds the word selected in any app.
- **Learning names**: History suggests terms the AI corrected and offers *Always replace "X" with "Y"*. Fixing a word by hand in History teaches the dictionary too. *Add corrected names automatically* (off by default) does this without asking.
- **Tone presets**: Professional, Friendly, Direct and Detailed.
- **Preview the result**: run sample text through your tone, dictionary, instructions, snippets and replacements without recording.
- **Personalization pack**: export snippets, replacements and app rules to one file and import them on another machine. Existing local items are kept.

#### History
- **New filters** by app and by date (including *Last 30 days* and a custom range). All filters now also decide what is exported, pinned (*Pin matched*), deleted (*Delete matched*) or summarized.
- **Export** as Markdown, CSV (opens correctly in Excel) or a JSON backup that also carries the dictionary, snippets and replacements, or copy the matching entries as text. *Restore* merges a backup back in.
- **Entry details**: edit the text, copy the original transcript, see what cleanup changed, see the word count, play the kept recording, delete only the recording, insert the text again, or save it as a snippet.
- **Reprocess an entry** as cleaned-up text, notes, a translation or another tone, or transcribe it again from the kept recording. The result is a new entry and the original stays.
- **Transcribe an audio file** (mp3, m4a, wav, flac, ogg, up to 10 minutes) into History.
- **Summarize** the filtered entries with the active AI provider.
- Search hits are highlighted, and the list can be used with the arrow keys.
- **Undo** a deletion from the toast (recordings are not restored).
- **Interrupted takes** are retried in the background (on by default, three attempts with a growing pause) and saved as *needs review*. The recovery list adds *Retry all* and *Insert now*, and Home shows how many entries need review.

#### Tray, hotkeys and the pill
- **Pause dictation** from the tray, from Home or with a hotkey, indefinitely or for 30 minutes, 1 hour or 2 hours. The pause is not kept across a restart.
- **Tray**: insert or copy the last result (for ten minutes), the five newest results, and *Quick phrases* that type one of your first eight snippets.
- **Recent results palette** on a hotkey: search all of History, press Enter to type a result, copy it, pin it, or delete it with undo.
- **New optional hotkeys**: a second dictation key, insert last result, undo last insertion, translate selection, learn selected term, pause, and the recent results palette. *Reset hotkeys* restores the defaults.
- **Search every setting** from a box at the top of Settings.
- **The pill** can now finish a take (round button) or discard it (×), and shows recording warnings and background recoveries.

#### Audio
- **Microphone test** in Settings and as a setup step, with a good, quiet or silent verdict.
- **Microphone boost** of +6, +12 or +18 dB, and optional start and stop chimes.
- If the chosen microphone is missing, the take records from the system default and says so.

#### Privacy and local data
- **Automatic local backups** (weekly by default, five kept) with *Back up now*, *Restore latest* and *Delete backups*.
- **Recording storage limit** (500 MB, 1 GB or 5 GB; off by default) removes the oldest recordings first and keeps the transcripts. *Delete all recordings* removes every kept WAV at once.
- **Local data** shows how much disk history, recordings, interrupted takes and backups use.
- **Logs and diagnostics**: the app writes a local log (Settings → About → *Open logs*), and *Copy diagnostics* copies version, platform and provider labels for a bug report, never keys or transcripts.

#### Setup and app
- Setup can restore a backup from another machine, check the microphone, and set up AI cleanup.
- **Launch at login**, starting in the tray.
- The settings window remembers its size and position.
- **Skip this version** in the update panel hides an update until a newer one is released.
- Home shows the apps and modes used most over 30 days, a seven-day activity chart, and *Copy* and *Insert again* on recent results.

### Fixed
- Choosing *Don't save history* in Privacy kept history forever instead of saving nothing.
- History search treated `%` and `_` as wildcards.
- A password field was not detected when a take started on Windows and macOS, so the password-field protections did not apply to it.

### Installation notes
- **Windows**: Download the `*-setup.exe` installer (per-user NSIS install, no admin privileges required). If SmartScreen warns about an unrecognized app, click **More info → Run anyway**.
- **macOS**: Download the `*-universal.dmg` image and drag the app to **Applications**. Because this release is ad-hoc signed and not yet notarized by Apple, run `xattr -rd com.apple.quarantine "/Applications/oh-my-voice-type.app"` if macOS reports the app as damaged, then grant Microphone, Accessibility, and Input Monitoring permissions when prompted.

## [0.1.4] - 2026-12-01

### Added
- **Spoken line breaks** (Settings → Modes and hotkeys, on by default): say "new line" or "new paragraph" ("换行", "另起一行", "另起一段") as its own phrase to start a new line or paragraph. The phrase only counts when it stands apart from the surrounding words, so "自动换行功能" or "a new line of products" are typed as said.
- **Punctuation style**: keep punctuation as recognised, use full-width marks (，。！？) after Chinese text, or use half-width marks (, . ! ?) everywhere. Applies to dictation and translation, never to selection edits.

### Installation notes
- **Windows**: Download the `*-setup.exe` installer (per-user NSIS install, no admin privileges required). If SmartScreen warns about an unrecognized app, click **More info → Run anyway**.
- **macOS**: Download the `*-universal.dmg` image and drag the app to **Applications**. Because this release is ad-hoc signed and not yet notarized by Apple, run `xattr -rd com.apple.quarantine "/Applications/oh-my-voice-type.app"` if macOS reports the app as damaged, then grant Microphone, Accessibility, and Input Monitoring permissions when prompted.

## [0.1.3] - 2026-12-01

### Added
- **Voice snippets** (Settings → Personalization): save a spoken cue such as "my email" or "公司地址" with the text it stands for. A dictation that is only the cue inserts the saved text exactly, with no AI cleanup round trip. A cue inside a longer sentence is replaced after cleanup. Latin cues match whole words only, and matching ignores case and the punctuation speech recognition adds.
- **Output formatting** (Settings → Modes and hotkeys): an option to put a space between Chinese or Japanese characters and Latin letters or digits ("用 Rust 写的 3 个工具"), and an option to leave off the final full stop, as in chat messages. Both apply to dictation and translation, never to selection edits.
- **Usage on Home**: words dictated (all and today), number of sessions, and an estimate of time saved compared with typing, counted from your saved history.

### Installation notes
- **Windows**: Download the `*-setup.exe` installer (per-user NSIS install, no admin privileges required). If SmartScreen warns about an unrecognized app, click **More info → Run anyway**.
- **macOS**: Download the `*-universal.dmg` image and drag the app to **Applications**. Because this release is ad-hoc signed and not yet notarized by Apple, run `xattr -rd com.apple.quarantine "/Applications/oh-my-voice-type.app"` if macOS reports the app as damaged, then grant Microphone, Accessibility, and Input Monitoring permissions when prompted.

## [0.1.2] - 2026-11-28

### Added
- **Typing without the clipboard**: dictated text is now written straight into the focused field when the app supports it, leaving your clipboard untouched. On Windows, classic edit boxes (Notepad, WordPad and similar) get an insert you can undo with `Ctrl+Z`; other fields get their UI Automation value written at the caret. On macOS the text is set through Accessibility and is only counted as typed once the field visibly changes. Every other case still uses clipboard + paste, so no transcript is lost.
- **Fn/Globe hotkey on macOS**: the `fn` hotkey now listens for the real Fn/Globe key through IOHIDManager (needs Input Monitoring), on both built-in MacBook keyboards and Magic Keyboards.

### Fixed
- **Broken settings no longer stop the app from starting**: a settings file that cannot be read as valid settings is backed up next to itself (`settings.invalid.backup*.json`, never overwriting an earlier backup) and reset to defaults, and you are told. Files that could not be read for other reasons, such as a sync client briefly locking them, are left untouched.
- **Stale notifications**: warnings no longer pile up into a stack of old toasts while the main window is hidden; a repeated message updates one toast in place.

### Notes
- The hotkey is observed, not swallowed, so it still reaches the focused app. Function-key bindings can clash with app shortcuts (F8 is "Go to Next Problem" in VS Code); prefer a modifier key or one your apps do not use.

### Installation notes
- **Windows**: Download the `*-setup.exe` installer (per-user NSIS install, no admin privileges required). If SmartScreen warns about an unrecognized app, click **More info → Run anyway**.
- **macOS**: Download the `*-universal.dmg` image and drag the app to **Applications**. Because this release is ad-hoc signed and not yet notarized by Apple, run `xattr -rd com.apple.quarantine "/Applications/oh-my-voice-type.app"` if macOS reports the app as damaged, then grant Microphone, Accessibility, and Input Monitoring permissions when prompted.

## [0.1.1] - 2026-11-27

A bug-fix release found by testing 0.1.0 on real Windows and macOS desktops.

### Added
- The "include text near the caret" setting now works: the text before the caret is read (never from password fields) and given to AI cleanup as context.
- Consecutive dictations into Latin-script text are separated by a space, as typing would be; CJK text, opening quotes and existing whitespace never get one.

### Fixed
- **Hotkey and tray sessions**: sessions started from the hotkey or tray now register properly, so the pill shows and the key can stop the take; starting again after a cancelled or failed take no longer takes two presses; the hotkey still stops a take after settings are saved; a chord cancels the take it interrupted.
- **Delivery**: stopping from the tray or the pill hands focus back to your app and types the text instead of only copying it; dictating into an app running as administrator is reported and copied instead of silently dropped; a lone `Alt` tap no longer opens the target app's menu bar.
- **Keyboard remappers**: keys sent by PowerToys Keyboard Manager, AutoHotkey or the On-Screen Keyboard drive the hotkey again.
- **Tray menu**: "Stop and transcribe" works while recording, and "Open" restores a minimized main window.
- **Recording pill**: it hides after each session on Windows and no longer shows a frame around it; on macOS it is placed correctly for hotkey starts.
- **Clipboard**: the previous clipboard content (including images) is restored reliably, and the temporary copy stays out of `Win+V` history and cloud clipboard sync.
- **Recovery**: retries resample audio correctly, show why a task failed, discard silent takes, recover sessions interrupted by a crash, and no longer add a spurious "Could not insert text" warning; pending counts refresh after a delete.
- **AI output**: reasoning models' `<think>` blocks are never typed into documents; translation translates questions instead of answering them; Anthropic requests no longer fail with a temperature above 1; "Preserve wording" and "no list formatting" work together.
- **Settings and UI**: dictionary rename and history date filters work; config export/import and audio export no longer freeze the app; hotkey pickers reject keys the platform cannot bind and duplicate bindings; a blank tone row no longer blocks saving; the main window no longer stays stuck on "processing" after a failed session.
- **Chinese interface**: session warnings and errors from the backend are translated instead of shown in English.
- **Logging**: the app writes logs again (the default log filter matched nothing).

### Installation notes
- **Windows**: Download the `*-setup.exe` installer (per-user NSIS install, no admin privileges required). If SmartScreen warns about an unrecognized app, click **More info → Run anyway**.
- **macOS**: Download the `*-universal.dmg` image and drag the app to **Applications**. Because this release is ad-hoc signed and not yet notarized by Apple, run `xattr -rd com.apple.quarantine "/Applications/oh-my-voice-type.app"` if macOS reports the app as damaged, then grant Microphone, Accessibility, and Input Monitoring permissions when prompted.

## [0.1.0] - 2026-11-27

### Added
- Global hotkey voice typing on Windows (`Right Alt`) and macOS (`Right Option`) with hold-to-talk, tap-to-latch, and chord passthrough.
- Speech recognition (ASR) and optional AI cleanup (LLM) provider profiles with live `/models` discovery and OS credential-vault API key storage.
- Floating recording pill, dictation history with search/pin/reprocess/audio export, custom dictionary hotwords, and durable interrupted-session recovery queue.
- Signed in-app updates via GitHub Releases with cryptographic signature verification.
- English and Simplified Chinese (`zh-CN`) interface.

### Installation notes
- **Windows**: Download the `*-setup.exe` installer (per-user NSIS install, no admin privileges required). If SmartScreen warns about an unrecognized app, click **More info → Run anyway**.
- **macOS**: Download the `*-universal.dmg` image and drag the app to **Applications**. Because this release is ad-hoc signed and not yet notarized by Apple, run `xattr -rd com.apple.quarantine "/Applications/oh-my-voice-type.app"` if macOS reports the app as damaged, then grant Microphone, Accessibility, and Input Monitoring permissions when prompted.
