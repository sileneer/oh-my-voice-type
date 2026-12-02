# Changelog

All notable changes to `oh-my-voice-type` are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Cap the space recordings use** (Settings → Privacy → *Recording storage limit*, off by default): with *Keep successful recording audio* on, choose 500 MB, 1 GB or 5 GB and the oldest WAV files are removed once the folder grows past the budget — transcripts, pins, dictionary and warnings stay untouched. The limit is applied after each take, as soon as the setting is saved, and on the periodic maintenance tick.
- **Corrections teach the dictionary** (Settings → Personalization → *Add corrected names automatically*): fixing a misheard word in History now feeds the same name detector that watches AI cleanup, so the corrected spelling is used as a recognition hint for the next take. A toast names what was added, and the option still keeps everything on this machine.
- **Bring your data to a new machine** (first-run setup → *Restore a backup*): the welcome step can import a history backup exported on the old computer, merging transcripts, the personal dictionary, snippets and replacement rules before setup continues. Provider keys are never part of a backup, so the message says they still have to be entered here.
- **Recent results in the tray**: a *Recent results* submenu lists the five newest transcripts, and clicking one types it into the focused app after handing focus back — no trip through History for a phrase that was dictated a moment ago. The entry id is captured with the label, so a take that finishes while the menu is open cannot change which text gets inserted, the items are disabled while a recording is running, and editing, deleting, restoring or importing history refreshes the labels instead of leaving stale text.
- **See what local data costs** (Settings → Privacy → *Local data*): the panel reports how much disk the history database, kept recordings, interrupted takes and backups use, and refreshes after each cleanup, so *Delete all recordings*, *Clean interrupted sessions* and *Delete backups* have a visible effect.
- **A missing microphone no longer changes silently**: when the configured device is gone — a headset unplugged, a dock disconnected — the take still records from the system default, and the floating pill and the Settings microphone test say which device was used instead, so a quieter or different-sounding take is explained rather than mysterious.
- **Automatic local backups** (Settings → Privacy → *Back up automatically*, weekly by default): every interval the app writes the same JSON that *Export JSON backup* produces — history entries, the personal dictionary, voice snippets and replacement rules — into a `backups` folder inside the data folder and keeps the five newest files. The same panel shows when the newest backup was written, offers *Back up now* before a risky change, *Restore latest* to merge it back without deleting anything, and *Delete backups* so a copy never outlives a deliberate cleanup. A wrong *Clear history* or a damaged database no longer means the transcripts are gone; nothing leaves the device, an empty history is not backed up, and the schedule can be set to daily, weekly, monthly or off.
- **A notes outline you choose** (Settings → Modes and hotkeys → *Notes outline*): type the section names Notes mode should use, one per line (for example *Summary / Decisions / Action items*), and the structured notes follow that order and wording. A section nobody spoke about is left out, and every other mode ignores the outline.
- **Copy the last result** (tray menu): puts the most recent take on the clipboard, for pasting somewhere that is not an editable field. It shares the ten-minute window and the disabled-while-recording state with *Insert last result*.
- **Reuse the provider connection**: the HTTP client is now built once and shared, so a take reuses the TLS connection the previous one opened instead of paying a handshake on every dictation — a small but real cut in the delay between releasing the hotkey and text appearing.
- **Meeting-length recordings** (Settings → General → Maximum recording time, now up to 3600 seconds): a take streams straight to its pending WAV while recording and is decoded from disk to 16 kHz in blocks when it ends, so a long recording no longer keeps its native-rate audio in memory. Live takes, recovered retries and the trim step all use the streaming path; the *nearing the time limit* warning now fires 60 seconds before the configured limit instead of always at eight minutes.
- **Microphone check during setup**: a new onboarding step between permissions and the hotkey lets you pick the input device and run the same microphone test as Settings, with a good / quiet / silent verdict. The chosen device is saved when setup finishes, so a muted or wrong microphone — the most common cause of an empty first dictation — is caught before the first take.
- **Review what still needs a check from Home**: a take whose delivery was never confirmed — a background-recovered take, a transcript imported from an audio file, or a reprocessed entry — now shows a count on Home with a *Review these* button that opens History already filtered to *Needs review*. The action on the recovery toast goes straight to the same view.
- **Finish a take from the pill**: the floating pill's round button now stops and transcribes, exactly like the hotkey or the tray, and a small × discards the take. Before, the only button cancelled, so a hands-free or long take could not be finished with the mouse without losing the recording.
- **Recording problems show in the pill**: a warning such as *no microphone activity* or *nearing the time limit* now appears in the floating pill for eight seconds, in the interface language, so a muted or wrong microphone is visible even when the main window is hidden behind the app being dictated into. Previously that warning was only a toast in the main window.
- **Interrupted takes recover on their own** (Settings → Privacy, on by default): a take that failed because the network or the provider was briefly down is retried in the background — up to three times with a growing pause — and the text is saved as *needs review*. The main window shows a toast that opens History; when it is not in front, the floating pill says *Recovered · saved to History* instead. Nothing is typed into another app, a take that already lost its recording is left for the user to discard, and switching the option off keeps recovery manual.
- **Learn a name from any app** (Settings → Modes and hotkeys, unbound by default): select a word or name in any window, press the key, and it is added to the personal dictionary — the spelling is then used as a speech hint and prompt context everywhere. A toast confirms the term; a password field or an empty selection is not read, and a running take keeps the key quiet.
- **Part progress for long takes**: when a recording is transcribed in several parts, the floating pill now reads *Transcribing part 2 of 3…* instead of an open-ended spinner, so a long take looks alive rather than stuck. Takes that fit in one upload keep the plain *Processing…* label.
- **Skip an update version** (Settings → About → update panel): *Skip this version* stops the offer — including the tray and toolbar hints — until a newer release is published. The panel says which version is being skipped, and *Offer it again* brings the offer back after a check; the choice is saved with the other preferences.
- **Long takes are transcribed in parts**: a recording above the provider's upload ceiling (24 MB for OpenAI-compatible endpoints, roughly 13 minutes at 16 kHz) is now split at the quietest moment before the limit and transcribed piece by piece, then joined into one transcript, instead of failing as a single oversized upload. Every part keeps the same language and vocabulary, a transient failure retries only the affected part, and CJK/Latin joins follow the usual spacing rules.
- **Preview what AI cleanup will do** (Settings → Personalization → *Preview the result*): paste a rough sentence and the saved tone, dictionary, custom instructions, snippets and replacements run over it exactly like a take, showing the text that would be typed. Nothing is recorded, inserted or stored, so a new tone or instruction can be tried before it is used for real.
- **Insert-last-result hotkey** (Settings → Modes and hotkeys, unbound by default): a global key types the most recent result into the focused app, so the tray action no longer needs the tray. It stays quiet while a take is running or when the last result has expired, and the duplicate-binding check counts it like every other key.
- **One automatic retry for AI cleanup**: the rule speech recognition already had now covers the LLM stage — a dropped connection, timeout, rate limit or provider 5xx is retried once after a short pause, so dictation, notes and translation do not fall back to raw text (or fail outright) on a momentary hiccup. A bad key or malformed response still fails at once.
- **Undo a history deletion**: the toast after deleting one entry, the filtered batch or the whole history now offers *Undo*, which puts the transcripts back with their timestamp, mode, app, pin and delivery status. Recordings are not restored — their files went with the entries — and after a restart a deletion stays final.
- **Pause for 30 minutes, 1 hour or 2 hours from the tray**: *Pause for…* switches voice input back on by itself when the meeting or call is over — no silent forgetting to resume — and the Home banner names the exact time it comes back, so a paused state is never mistaken for a broken hotkey. Resuming by hand (tray or Home) cancels the timer, and the menu keeps both entries in step.
- **Delete one recording without losing the text** (History → details): after listening to a take, drop its retained WAV while the transcript and every other detail stay; the file is removed from disk right away. Settings → Privacy → *Delete all recordings* does the same for every entry at once and reports how many files went.
- **Play the recording back** (History → details, when *Keep audio* is on): a player in the details sheet replays the take behind an entry, so a doubtful transcript can be checked against what was actually said without exporting the WAV. The file is loaded only while the sheet is open and released when it closes.
- **Custom instructions for AI** (Settings → Modes and hotkeys): one free-text box added to every AI request — dictation cleanup, notes, translation, Ask and selection edits — for standing preferences such as British spelling, no em dashes, or keeping technical terms in English. It sits below each mode's own rules, so it can change spelling and style but never turns a dictation into an answer; the length is capped so a stray paste cannot bloat every request.
- **Insert the last result anywhere** (tray menu → *Insert last result*): type the text of the last successful take — dictated, translated or a transcribed audio file — into whatever app is in front now, without digging through History. It stays available for ten minutes, is disabled while a take is running or when there is nothing recent, and uses the same safety checks as inserting from History.
- **One automatic retry for speech recognition**: a dropped connection, timeout, rate limit or provider 5xx is retried once after a short pause, so a finished take is not sent to the recovery queue by a momentary network blip. Invalid keys and malformed responses still fail immediately instead of retrying.
- **Export the personal dictionary** (Settings → Personalization → Personal dictionary): the companion of *Import list* saves every term as a `.csv`/`.txt` list, with `, hits` where a term ranks above the default. The file re-imports unchanged, so vocabulary can be edited in a spreadsheet or moved between machines.
- **Transcribe an audio file** (History → *Transcribe audio…*): pick a voice memo or meeting clip (mp3, m4a, wav, flac, ogg, up to 10 minutes) and it goes through the same speech recognition and AI cleanup as a live take, then lands in history as *needs review* with a details sheet — nothing is typed into another app. Decoding runs off the UI thread and damaged frames are skipped rather than failing the whole file.
- **Tone on Home**: the take panel now has a tone picker next to the dictation language — Default, Professional, Friendly, Direct, Detailed, or a custom tone saved in Settings — so the next dictation can be formal or casual without opening Settings. It is the same default-tone setting, and the choice persists like the language picker.
- **Import a personal dictionary** (Settings → Personalization → Personal dictionary): pick a `.csv` or `.txt` list — one term per line, optionally `term, 4` to set how often it ranks first — and merge it in. Existing spellings win, duplicates are skipped, and the toast reports how many terms were added, so importing the same file twice is harmless.
- **Microphone boost** (Settings → General → Microphone and audio, off by default): amplify a quiet microphone by +6, +12 or +18 dB before transcription. The gain is applied at capture time (clipped at full scale), so the level meter, silence detection and the recording all agree, and a loud room is not distorted.
- **Recording chimes** (Settings → General → Microphone and audio, off by default): a short system sound when recording starts and another when it stops, so a take is audible even when the floating pill is out of sight or the screen is busy. The start chime plays before the optional output mute, and the stop chime after it is lifted.
- **Keep one app out of history** (Settings → Personalization → Tone by app): an app rule can now insert text normally while storing nothing in local history — a journal, a health portal or a shared machine — while every other app keeps its entries. Interrupted-session recovery still works; the finished entry is simply never written.
- **Secondary dictation key** (Settings → Modes and hotkeys): bind a second key — Right Option next to Fn on a MacBook, for example — and either key starts and stops the same dictation. It counts as a binding for duplicate detection, and a settings file with the same key twice no longer breaks hotkey installation.
- **Search every setting** (Settings): a search box above the sections finds a control by its label or hint — in the interface language — and jumps straight to it with a brief highlight, so options such as the microphone test or a per-app rule no longer need hunting through six tabs.
- **Rewrite a saved dictation in another tone** (History → details → *Reprocess transcript* → *Rewrite tone*): pick Professional, Friendly, Direct or Detailed and the stored text is rewritten into a new entry, so both versions can be compared. Only wording and tone change — facts, names and numbers stay — and the original entry is kept.
- **See where you dictate most** (Home → Your dictation): the usage card now lists the apps and modes used over the last 30 days with session counts, next to the existing totals and the seven-day chart.
- **Spoken punctuation** (Settings → Modes and hotkeys, off by default): say “逗号”, “句号”, “问号”, “感叹号”, “分号”, “冒号”, “顿号”, “省略号” or “破折号” on its own and the mark is inserted. It runs before AI cleanup, so the model sees normal punctuation, and a name only counts when it is set off by a pause — a sentence that merely mentions punctuation keeps its words.
- **Pause dictation everywhere** (tray menu): switch voice input off for a meeting, a call or a game and back on with one click. While paused the hotkeys and the Start button stay quiet, the tray item reads *Resume dictation*, and Home shows a banner with a Resume button. The pause is not saved, so restarting the app starts fresh.
- **Pause dictation for one app** (Settings → Personalization → Tone by app): a rule can refuse to start voice input while a named app is in front — a password manager, a banking app or a game — while every other window keeps dictating. It blocks recording itself, not just insertion, so nothing is captured there.
- **Retry all interrupted sessions**: the recovery list on History can retry every waiting session in one go instead of one by one after an outage.
- **Undo hotkey** (Settings → Modes and hotkeys, unbound by default): press a global key to take back the last insertion without opening the tray. It does nothing when there is nothing recent to undo or a take is running, and uses the same safety checks as the tray action.
- **Translation target per app** (Settings → Personalization → Tone by app): pin the Translate-mode target for one application, so a Chinese chat window and an English editor each translate without changing the picker. A target chosen on Home for the current take still wins.
- **History backups carry personalization**: the JSON backup now also includes voice snippets and replacement rules, so moving to another machine brings the same phrases and corrections. A cue or source phrase that already exists locally is kept as it is.
- **CSV history export**: History → Export can save every entry as a spreadsheet (time, mode, app, target language, delivery, final text and raw transcript). UTF-8 with a BOM so Excel shows Chinese correctly.
- **See what AI cleanup changed**: history details highlight the words cleanup added in the final text and the words it replaced in the original transcript, so a rewrite can be checked at a glance.
- **Reprocess a transcript as something else**: history details can now clean a stored transcript up again, turn it into structured notes, or translate it to a chosen language without recording again. The result is saved as a new entry and the original is kept, so both can be compared. Cleaning up again also works when AI cleanup is switched off globally.
- **Insert a waiting result by hand**: sessions that were interrupted or could not be delivered now have *Insert now* on the recovery list, so the recovered text can be typed into the previous app without re-running the take. The row is only removed once the insertion succeeded, and its history entry switches from *needs review* to *inserted*.
- **A mode per app** (Settings → Personalization → Tone by app): a rule can pin the main dictation action to notes, translation or ask for one application, so a notes app always gets structured notes and a chat window can translate without touching the picker. Only the primary action is redirected: a mode started on purpose (its own hotkey or the Home picker) wins.
- **Clipboard-only per app**: the same app rules can now choose the delivery method, so a remote desktop can always receive the text on the clipboard while every other app is typed normally. Rules follow the global *clipboard-only* switch unless they set it.
- **Filters now drive export and delete**: History → Export writes only the entries matching the active filters (search, mode, delivery, app, pinned, date range) and says so in the menu, and a new *Delete matched (N)* action removes exactly those entries after confirming the count.
- **Ask about selected text**: select a paragraph, press the Ask hotkey (or pick Ask on Home) and the question is answered about that text — "summarize this", "what does this mean", "turn this into an email". With nothing selected the question stands alone, and a selection in a password field is never read.
- **Microphone test** (Settings → General → Microphone and audio): records a moment with the selected microphone and reports whether the signal is good, very quiet or silent, so a muted or wrong device is found before the next take.
- **Search hits stand out in history**: words matching the search box are highlighted in each row, so a hit inside a long transcript is visible before opening it.
- **Time left in the pill**: during the last 30 seconds before the configured recording limit the pill shows how long is left, so a long take never ends as a surprise. Error messages also stay for six seconds instead of one and a half.
- **Reprocessing works without speech settings**: *Reprocess transcript* (clean up again, notes, translation) no longer needs an ASR profile or its key — only the LLM is involved, and without one the deterministic formatting rules still apply.
- **Local model servers need no API key**: a provider profile pointing at this machine (`localhost`, `127.x`, `::1`) can be saved and used without a key, so whisper.cpp, Ollama and LM Studio work out of the box — model discovery runs keyless and no empty bearer header is sent. Cloud endpoints still require a key.

## [0.1.5] - 2026-12-02

### Added
- **Ask mode**: speak a question or a request and the AI answer is typed at the cursor. Pick it on Home, bind a hotkey in Settings → Modes and hotkeys, or start it from the tray. Dictation formatting, snippets and spoken commands are never applied to an answer.
- **Dictation language**: choose the recognition language in Settings → Modes and hotkeys (15 languages, default Auto detect) instead of always relying on the provider's auto-detection.
- **Undo last insertion**: the tray menu can remove the text typed by the most recent dictation within two minutes. It refuses when focus moved to another app or the text around the cursor changed, so it cannot delete what you typed yourself.
- **Copy original**: history details can copy the raw speech-recognition transcript next to the cleaned text.
- **Translate a selection without recording**: select text in any app and use *Translate selection* from the tray or the button on Home (Translate mode). The translation replaces the selection in place and is saved to history; if the selection moved meanwhile, it is copied to the clipboard instead.
- **Tone presets** (Settings → Personalization): Professional, Friendly, Direct and Detailed fill the default tone with one click, alongside the free-form instruction.
- **More translation languages**: 33 additional targets, from Afrikaans to Urdu.
- **Per-app cleanup bypass** (Settings → Personalization → Tone by app): tick *Skip AI cleanup* for an app such as an IDE or terminal to insert the raw transcript there while cleanup stays on everywhere else.
- **Translate-selection hotkey**: bind a global key in Settings → Modes and hotkeys. Releasing the key translates the selected text in place, without recording; chords such as the key plus Tab never trigger it.
- **Launch at login** (Settings → General): start in the tray when you sign in to the system, without opening the main window.
- **History export**: the History page can save every stored entry as a Markdown file, newest first, with time, mode, app and target language.
- **Quick language switch** on Home: change the dictation language without opening Settings; the selected language applies to the next take.
- **Bulk dictionary entries**: add several names or terms at once by separating them with commas.
- **Notes mode**: speak freely and get structured notes inserted at the cursor — short paragraphs, dashes for lists, headings only when you announce a topic. Start it from Home, the tray, or its own hotkey.
- **App filter in history**: narrow the history list to entries dictated into one application.
- **Suggested vocabulary**: history details suggest terms the AI corrected (for example a misheard product name) and add them to the personal dictionary with one click.
- **Output formatting per app**: each app rule in Settings → Personalization → Tone by app can now override the global Chinese–Latin spacing and final full stop, so a chat window can drop the period while a document keeps it.
- **Recognition language per app**: the same app rules can also pin a dictation language (or force auto-detection) for one application, so a Chinese chat window and an English editor each get the right recogniser without switching the picker.
- **Text replacements** (Settings → Personalization): deterministic find-and-replace rules run after cleanup and snippets, so a name the recogniser always misspells comes out right every time. Latin text matches whole words only, and an empty replacement deletes the phrase (handy for filler words).
- **Weekly activity on Home**: the usage card now shows a seven-day bar chart of dictation sessions, with the date, session count and word count on hover.
- **Snippet placeholders**: snippets and replacements may contain `{date}`, `{time}` or `{datetime}`, filled in with the local clock at insertion time — say "today" and get `2026-12-01`.
- **Punctuation per app**: app rules can also pin the punctuation width (keep, full-width after Chinese, half-width everywhere), completing the per-app output formatting next to spacing, final full stop and recognition language.
- **Fix a misheard name for good**: history details now offer *Always replace “cube cronets” with “Kubernetes”* next to the dictionary suggestion, adding a text replacement rule in one click.
- **Auto-stop after a pause** (Settings → Modes and hotkeys, off by default): hands-free dictation ends the take on its own after 2–8 seconds of silence once you have clearly started speaking, so the hotkey only has to start it.
- **History backup and restore**: History → Export now offers a JSON backup next to the Markdown document, and *Restore* merges a backup back into the current history. The backup also carries the personal dictionary, so names learned on one machine keep working on another; entries and terms that already exist keep their newer text and spelling, and audio files stay on the original device.
- **Insert again from history**: history details can type a stored entry into the app you were just using, without recording it again. The main window steps aside first, and the usual spacing rules and *Undo last insertion* still apply.
- **Spoken undo**: say “scratch that” (or “撤销”, “删除刚才的”) on its own right after a dictation to take back the text that was just typed. It runs the same safety checks as the tray's *Undo last insertion*, and the phrase is dictated normally when there is nothing recent to undo.
- **Clipboard-only mode** (Settings → Modes and hotkeys, off by default): every result is put on the clipboard instead of being typed, ready to paste yourself. Useful where an app blocks simulated keystrokes, such as a remote desktop; history and recovery entries are still recorded.
- **Recent results on Home** now have *Copy* and *Insert again* buttons, so the last few dictations can be reused without opening History.
- **Speak to edit the last dictation**: the *Edit selection* hotkey now also works with nothing selected — if you just dictated in that app, say “make it shorter” and the inserted text is rewritten in place. The text is deleted only after verifying the cursor still sits right after it.
- **Edit stored history**: history details can fix a misheard word before copying or inserting the text again. The raw transcript and every other field are kept, so *Copy original* and the dictionary suggestions still work.
- **Learn corrected names automatically** (Settings → Personalization → Personal dictionary, off by default): when AI cleanup fixes a name, the corrected spelling is added to the dictionary without asking, so the next take hears it right.
- **Save a dictation as a snippet**: history details can turn a good take into a voice snippet in one step — type the cue, and saying it later inserts the text exactly, without AI cleanup.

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
