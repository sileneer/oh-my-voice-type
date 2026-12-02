use ovt_core::config::SessionMode;
use ovt_core::history::HistoryFilter;
use std::sync::Mutex;
use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItem, Submenu, SubmenuBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};

const TRAY_ID: &str = "ovt-tray";

/// The tray menu is built once and its items are updated in place. Building a
/// new menu and swapping it in with `set_menu` on every state change (from
/// worker threads) left a menu whose clicks never reached the handler on
/// Windows: "Stop and transcribe" did nothing during a recording.
struct TrayItems {
    show: MenuItem<Wry>,
    pause: CheckMenuItem<Wry>,
    pause_menu: Submenu<Wry>,
    pause_30: MenuItem<Wry>,
    pause_60: MenuItem<Wry>,
    pause_120: MenuItem<Wry>,
    dictate: MenuItem<Wry>,
    translate: MenuItem<Wry>,
    edit: MenuItem<Wry>,
    ask: MenuItem<Wry>,
    notes: MenuItem<Wry>,
    translate_selection: MenuItem<Wry>,
    undo: MenuItem<Wry>,
    insert_last: MenuItem<Wry>,
    copy_last: MenuItem<Wry>,
    recent_menu: Submenu<Wry>,
    recent: [MenuItem<Wry>; RECENT_SLOTS],
    /// "Browse all…" inside the recent submenu: opens the keyboard palette.
    recents: MenuItem<Wry>,
    /// Saved phrases (voice snippets) typed without speaking their cue.
    phrase_menu: Submenu<Wry>,
    phrase: [MenuItem<Wry>; PHRASE_SLOTS],
    stop: MenuItem<Wry>,
    recovery: MenuItem<Wry>,
    settings: MenuItem<Wry>,
    update: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

static ITEMS: Mutex<Option<TrayItems>> = Mutex::new(None);

/// How many recent results the tray offers, and the entry ids those slots
/// currently point at. Ids are captured with the labels, so a click always
/// inserts the text the label showed.
const RECENT_SLOTS: usize = 5;
static RECENT_IDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// How many saved phrases the tray offers. The user controls the order, so the
/// first snippets are the ones they reach for most.
const PHRASE_SLOTS: usize = 8;

/// Texts behind the phrase slots, captured with the labels for the same reason
/// as [`RECENT_IDS`]: editing a snippet must not change what an open menu inserts.
static PHRASE_TEXTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &'static str| MenuItem::with_id(app, id, id, true, None::<&str>);
    let recent = [
        item("recent_0")?,
        item("recent_1")?,
        item("recent_2")?,
        item("recent_3")?,
        item("recent_4")?,
    ];
    let recents = item("recents")?;
    let recent_menu = SubmenuBuilder::new(app, "Recent results")
        .item(&recent[0])
        .item(&recent[1])
        .item(&recent[2])
        .item(&recent[3])
        .item(&recent[4])
        .separator()
        .item(&recents)
        .build()?;
    let phrase = [
        item("phrase_0")?,
        item("phrase_1")?,
        item("phrase_2")?,
        item("phrase_3")?,
        item("phrase_4")?,
        item("phrase_5")?,
        item("phrase_6")?,
        item("phrase_7")?,
    ];
    let phrase_menu = SubmenuBuilder::new(app, "Quick phrases")
        .item(&phrase[0])
        .item(&phrase[1])
        .item(&phrase[2])
        .item(&phrase[3])
        .item(&phrase[4])
        .item(&phrase[5])
        .item(&phrase[6])
        .item(&phrase[7])
        .build()?;
    let pause_30 = item("pause_30")?;
    let pause_60 = item("pause_60")?;
    let pause_120 = item("pause_120")?;
    let pause_menu = SubmenuBuilder::new(app, "Pause for…")
        .item(&pause_30)
        .item(&pause_60)
        .item(&pause_120)
        .build()?;
    let items = TrayItems {
        show: item("show")?,
        pause: CheckMenuItem::with_id(app, "pause", "pause", true, false, None::<&str>)?,
        pause_menu,
        pause_30,
        pause_60,
        pause_120,
        dictate: item("dictate")?,
        translate: item("translate")?,
        edit: item("edit")?,
        ask: item("ask")?,
        notes: item("notes")?,
        translate_selection: item("translate_selection")?,
        undo: item("undo")?,
        insert_last: item("insert_last")?,
        copy_last: item("copy_last")?,
        recent_menu,
        recent,
        recents,
        phrase_menu,
        phrase,
        stop: item("stop")?,
        recovery: item("recovery")?,
        settings: item("settings")?,
        update: item("update")?,
        quit: item("quit")?,
    };
    let menu = MenuBuilder::new(app)
        .item(&items.show)
        .separator()
        .item(&items.pause)
        .item(&items.pause_menu)
        .separator()
        .item(&items.dictate)
        .item(&items.translate)
        .item(&items.edit)
        .item(&items.ask)
        .item(&items.notes)
        .item(&items.translate_selection)
        .item(&items.undo)
        .item(&items.insert_last)
        .item(&items.copy_last)
        .item(&items.recent_menu)
        .item(&items.phrase_menu)
        .item(&items.stop)
        .separator()
        .item(&items.recovery)
        .item(&items.settings)
        .item(&items.update)
        .separator()
        .item(&items.quit)
        .build()?;
    *ITEMS.lock().unwrap_or_else(|error| error.into_inner()) = Some(items);
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("oh-my-voice-type")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, event| handle_menu(app, event.id().0.as_str()));
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true);
    }
    builder.build(app)?;
    update(app);
    Ok(())
}

pub fn update(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let active = crate::dictation::is_active();
    let pending = app
        .try_state::<crate::commands::AppState>()
        .and_then(|state| state.pending.as_ref().and_then(|repo| repo.list().ok()))
        .map_or(0, |tasks| tasks.len());
    let zh = app
        .try_state::<crate::commands::AppState>()
        .and_then(|state| state.config.snapshot().ok())
        .is_some_and(|settings| settings.ui.locale == "zh-CN");
    let paused = crate::commands::is_paused(app);
    // Newest results with text worth reusing, in the order the submenu shows.
    let recent_entries = app
        .try_state::<crate::commands::AppState>()
        .and_then(|state| {
            state.history.as_ref().and_then(|history| {
                history
                    .list_filtered(&HistoryFilter {
                        limit: RECENT_SLOTS as u32,
                        newest_first: true,
                        ..HistoryFilter::default()
                    })
                    .ok()
            })
        })
        .map(|page| page.entries)
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| !entry.final_text.trim().is_empty() || !entry.raw_text.trim().is_empty())
        .collect::<Vec<_>>();
    let tooltip = if active {
        if zh {
            "正在录音或处理…".to_string()
        } else {
            "Recording or processing…".to_string()
        }
    } else if paused {
        if zh {
            "oh-my-voice-type · 已暂停".to_string()
        } else {
            "oh-my-voice-type · paused".to_string()
        }
    } else if pending > 0 {
        if zh {
            format!("oh-my-voice-type · {pending} 个待恢复任务")
        } else {
            format!("oh-my-voice-type · {pending} interrupted sessions")
        }
    } else {
        "oh-my-voice-type".to_string()
    };
    let _ = tray.set_tooltip(Some(tooltip));

    let guard = ITEMS.lock().unwrap_or_else(|error| error.into_inner());
    let Some(items) = guard.as_ref() else {
        return;
    };
    let label = |en: &str, zh_text: &str| {
        if zh {
            zh_text.to_string()
        } else {
            en.to_string()
        }
    };
    let set = |item: &MenuItem<Wry>, text: String, enabled: bool| {
        let _ = item.set_text(text);
        let _ = item.set_enabled(enabled);
    };
    set(
        &items.show,
        label("Open oh-my-voice-type", "打开 oh-my-voice-type"),
        true,
    );
    let _ = items.pause.set_checked(paused);
    // CheckMenuItem has no shared `MenuItem` handle for the closure above.
    let _ = items.pause.set_text(label(
        if paused {
            "Resume dictation"
        } else {
            "Pause dictation"
        },
        if paused {
            "恢复听写"
        } else {
            "暂停听写"
        },
    ));
    let _ = items.pause.set_enabled(true);
    let _ = items.pause_menu.set_text(label("Pause for…", "暂停…"));
    let _ = items.pause_menu.set_enabled(!active && !paused);
    let timed_pause = !active && !paused;
    set(&items.pause_30, label("30 minutes", "30 分钟"), timed_pause);
    set(&items.pause_60, label("1 hour", "1 小时"), timed_pause);
    set(&items.pause_120, label("2 hours", "2 小时"), timed_pause);
    // Starting anything while paused would only show the same refusal, so the
    // menu says "paused" instead of offering dead entries.
    set(&items.dictate, label("Dictate", "听写"), !active && !paused);
    set(
        &items.translate,
        label("Translate", "翻译"),
        !active && !paused,
    );
    set(
        &items.edit,
        label("Edit selection", "编辑选区"),
        !active && !paused,
    );
    set(&items.ask, label("Ask", "提问"), !active && !paused);
    set(&items.notes, label("Notes", "笔记"), !active && !paused);
    set(
        &items.translate_selection,
        label("Translate selection", "翻译选区"),
        !active,
    );
    set(
        &items.undo,
        label("Undo last insertion", "撤销上次插入"),
        !active && crate::dictation::has_undoable_insertion(),
    );
    set(
        &items.insert_last,
        label("Insert last result", "插入上次结果"),
        !active && crate::dictation::has_recent_result(),
    );
    set(
        &items.copy_last,
        label("Copy last result", "复制上次结果"),
        !active && crate::dictation::has_recent_result(),
    );
    let mut ids = Vec::new();
    for (index, slot) in items.recent.iter().enumerate() {
        match recent_entries.get(index) {
            Some(entry) => {
                ids.push(entry.id.clone());
                let text = if entry.final_text.trim().is_empty() {
                    &entry.raw_text
                } else {
                    &entry.final_text
                };
                set(
                    slot,
                    format!("{}. {}", index + 1, recent_preview(text)),
                    !active,
                );
            }
            None => set(slot, "—".to_string(), false),
        }
    }
    *RECENT_IDS.lock().unwrap_or_else(|error| error.into_inner()) = ids;
    let _ = items
        .recent_menu
        .set_text(label("Recent results", "最近结果"));
    let _ = items
        .recent_menu
        .set_enabled(!active && !recent_entries.is_empty());
    set(
        &items.recents,
        label("Browse all…", "浏览全部…"),
        !active && !recent_entries.is_empty(),
    );
    // Saved phrases can also be typed without speaking their cue. The text is
    // captured with the label, so editing a snippet cannot change what a menu
    // that is already open inserts.
    let snippets = app
        .try_state::<crate::commands::AppState>()
        .and_then(|state| state.config.snapshot().ok())
        .map(|settings| settings.dictation.snippets)
        .unwrap_or_default();
    let phrases = phrase_slots(&snippets);
    for (index, slot) in items.phrase.iter().enumerate() {
        match phrases.get(index) {
            Some((trigger, _)) => set(
                slot,
                format!("{}. {}", index + 1, recent_preview(trigger)),
                !active,
            ),
            None => set(slot, "—".to_string(), false),
        }
    }
    *PHRASE_TEXTS
        .lock()
        .unwrap_or_else(|error| error.into_inner()) =
        phrases.iter().map(|(_, text)| text.clone()).collect();
    let _ = items.phrase_menu.set_text(label("Quick phrases", "常用语"));
    let _ = items
        .phrase_menu
        .set_enabled(!active && !phrases.is_empty());
    set(
        &items.stop,
        label("Stop and transcribe", "停止并转写"),
        active,
    );
    set(
        &items.recovery,
        label("Interrupted sessions", "中断的会话"),
        true,
    );
    set(&items.settings, label("Settings", "设置"), true);
    set(&items.update, update_label(zh), true);
    set(&items.quit, label("Quit", "退出"), true);
}

fn update_label(zh: bool) -> String {
    let updater = crate::updater::status();
    let (en, zh_text) = match (updater.status, updater.update.as_ref()) {
        (crate::updater::UpdaterStatus::Ready, _) => (
            "Restart to finish update".to_string(),
            "重启以完成更新".to_string(),
        ),
        (crate::updater::UpdaterStatus::Available, Some(info)) => (
            format!("Install update {}", info.version),
            format!("安装更新 {}", info.version),
        ),
        (
            crate::updater::UpdaterStatus::Downloading | crate::updater::UpdaterStatus::Installing,
            _,
        ) => ("Updating…".to_string(), "正在更新…".to_string()),
        _ => ("Check for updates".to_string(), "检查更新".to_string()),
    };
    if zh {
        zh_text
    } else {
        en
    }
}

fn handle_menu(app: &AppHandle, id: &str) {
    tracing::info!(menu = id, "tray menu item selected");
    match id {
        "show" => show_main(app),
        "pause" => {
            crate::commands::set_paused(app, !crate::commands::is_paused(app));
        }
        "pause_30" => crate::commands::pause_for(app, std::time::Duration::from_secs(30 * 60)),
        "pause_60" => crate::commands::pause_for(app, std::time::Duration::from_secs(60 * 60)),
        "pause_120" => crate::commands::pause_for(app, std::time::Duration::from_secs(120 * 60)),
        "dictate" => spawn_start(app, SessionMode::Dictate),
        "translate" => spawn_start(app, SessionMode::Translate),
        "edit" => spawn_start(app, SessionMode::EditSelection),
        "ask" => spawn_start(app, SessionMode::Ask),
        "notes" => spawn_start(app, SessionMode::Notes),
        "translate_selection" => spawn_translate_selection(app),
        "undo" => undo_last(app),
        "insert_last" => insert_last(app),
        "copy_last" => copy_last(app),
        "recents" => crate::commands::show_recents(app),
        id if id.starts_with("recent_") => {
            if let Ok(index) = id["recent_".len()..].parse::<usize>() {
                insert_recent(app, index);
            }
        }
        id if id.starts_with("phrase_") => {
            if let Ok(index) = id["phrase_".len()..].parse::<usize>() {
                insert_phrase(app, index);
            }
        }
        "stop" => {
            let _ = crate::dictation::request_stop(app);
        }
        "recovery" => navigate(app, "history"),
        "settings" => navigate(app, "settings"),
        "update" => handle_update(app),
        "quit" => app.exit(0),
        _ => {}
    }
}

fn handle_update(app: &AppHandle) {
    use crate::updater::UpdaterStatus;
    let status = crate::updater::status().status;
    navigate_to(app, "settings", Some("about"));
    match status {
        UpdaterStatus::Ready => {
            if let Err(error) = crate::updater::restart(app) {
                let _ = app.emit("session:error", serde_json::json!({ "message": error }));
            }
        }
        // The settings page shows the release notes and the install button.
        UpdaterStatus::Available
        | UpdaterStatus::Checking
        | UpdaterStatus::Downloading
        | UpdaterStatus::Installing => {}
        _ => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = crate::updater::check(&app, crate::updater::CheckKind::Manual).await;
            });
        }
    }
}

fn spawn_start(app: &AppHandle, mode: SessionMode) {
    let app = app.clone();
    // `start` is synchronous and blocks (keychain, UI Automation); running it
    // inside an async task panicked. Keep it off the main thread as well so
    // the tray menu stays responsive.
    tauri::async_runtime::spawn_blocking(move || {
        let target_language = app
            .try_state::<crate::commands::AppState>()
            .and_then(|state| state.config.snapshot().ok())
            .map(|settings| settings.dictation.translate_target);
        if let Err(error) = crate::dictation::start_from_own_ui(
            &app,
            crate::dictation::SessionRequest {
                mode,
                target_language,
                source: crate::dictation::SessionSource::Tray,
            },
        ) {
            crate::dictation::report_start_error(&app, &error.to_string());
        }
    });
}

/// Translate the selection without recording; the work itself mixes blocking
/// accessibility calls with an async LLM request, so it runs as a task.
fn spawn_translate_selection(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = crate::dictation::translate_selection(&app).await {
            let _ = app.emit(
                "session:error",
                serde_json::json!({ "message": error.to_string() }),
            );
        }
    });
}

/// Undo runs on a plain worker: handing focus back and replaying Backspaces
/// blocks, and the tray menu handler must return promptly.
fn undo_last(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = crate::dictation::undo_last_insertion(&app) {
            let _ = app.emit(
                "session:error",
                serde_json::json!({ "message": error.to_string() }),
            );
        }
    });
}

/// Typing into the focused app blocks on the same focus hand-off as a normal
/// delivery, so it also belongs on a worker thread.
fn insert_last(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = crate::dictation::insert_last_result(&app) {
            let _ = app.emit(
                "session:error",
                serde_json::json!({ "message": error.to_string() }),
            );
        }
    });
}

/// Type one of the recent results shown in the tray submenu. The entry id was
/// captured with the label, so a take finishing while the menu is open cannot
/// shift which text lands in the focused app.
fn insert_recent(app: &AppHandle, index: usize) {
    let id = RECENT_IDS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(index)
        .cloned();
    let Some(id) = id else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<crate::commands::AppState>();
        let Some(history) = state.history.as_ref() else {
            return;
        };
        let entry = match history.get(&id) {
            Ok(Some(entry)) => entry,
            Ok(None) => {
                let _ = app.emit(
                    "session:error",
                    serde_json::json!({
                        "message": "that recent result is no longer in history"
                    }),
                );
                return;
            }
            Err(error) => {
                let _ = app.emit(
                    "session:error",
                    serde_json::json!({ "message": error.to_string() }),
                );
                return;
            }
        };
        let text = if entry.final_text.trim().is_empty() {
            entry.raw_text
        } else {
            entry.final_text
        };
        if let Err(error) = crate::dictation::insert_stored_text(&app, &text) {
            let _ = app.emit(
                "session:error",
                serde_json::json!({ "message": error.to_string() }),
            );
            return;
        }
        crate::dictation::remember_result(&text);
        update(&app);
    });
}

/// Type one of the saved phrases shown in the tray submenu. Placeholders are
/// filled at click time, so "{date}" is the day the phrase is used, not the day
/// the menu was built. Typing blocks on the focus hand-off like every delivery,
/// hence a worker thread.
fn insert_phrase(app: &AppHandle, index: usize) {
    let text = PHRASE_TEXTS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(index)
        .cloned();
    let Some(text) = text else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let text = ovt_core::postprocess::expand_placeholders(
            &text,
            &ovt_core::postprocess::PlaceholderValues::now(),
        );
        if let Err(error) = crate::dictation::insert_stored_text(&app, &text) {
            let _ = app.emit(
                "session:error",
                serde_json::json!({ "message": error.to_string() }),
            );
            return;
        }
        crate::dictation::remember_result(&text);
        update(&app);
    });
}

/// The phrases the tray offers: cue plus text, blank rows dropped so a
/// half-finished snippet does not become an empty menu item, and capped at the
/// number of slots the menu was built with.
fn phrase_slots(snippets: &[ovt_core::config::Snippet]) -> Vec<(String, String)> {
    snippets
        .iter()
        .filter(|snippet| !snippet.trigger.trim().is_empty() && !snippet.text.trim().is_empty())
        .take(PHRASE_SLOTS)
        .map(|snippet| (snippet.trigger.trim().to_string(), snippet.text.clone()))
        .collect()
}

/// One-line, length-capped preview for a tray label: a newline or a long
/// paragraph would make the menu row unreadable.
fn recent_preview(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = line.chars();
    let short: String = chars.by_ref().take(44).collect();
    if chars.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

/// The clipboard belongs to the OS and can block for a moment; keep it off the
/// tray handler's thread like the other actions.
fn copy_last(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = crate::dictation::copy_last_result(&app) {
            let _ = app.emit(
                "session:error",
                serde_json::json!({ "message": error.to_string() }),
            );
        }
    });
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // Starting from the main window minimizes it (focus goes back to the
        // target app); show() alone leaves a minimized window minimized.
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn navigate(app: &AppHandle, tab: &str) {
    navigate_to(app, tab, None);
}

fn navigate_to(app: &AppHandle, tab: &str, section: Option<&str>) {
    show_main(app);
    let _ = app.emit(
        "app:navigate",
        serde_json::json!({ "tab": tab, "section": section }),
    );
}

#[cfg(test)]
mod tests {
    use super::{phrase_slots, recent_preview, PHRASE_SLOTS};
    use ovt_core::config::Snippet;

    fn snippet(trigger: &str, text: &str) -> Snippet {
        Snippet {
            trigger: trigger.into(),
            text: text.into(),
        }
    }

    #[test]
    fn phrase_slots_drop_blank_rows_and_stop_at_the_menu_size() {
        let snippets = vec![
            snippet("", "text without a cue"),
            snippet("my email", "me@example.com"),
            snippet("blank text", "   "),
        ];
        assert_eq!(
            phrase_slots(&snippets),
            vec![("my email".to_string(), "me@example.com".to_string())]
        );
        let mut many = snippets;
        for index in 0..20 {
            many.push(snippet(&format!("cue {index}"), &format!("text {index}")));
        }
        assert_eq!(phrase_slots(&many).len(), PHRASE_SLOTS);
        assert_eq!(phrase_slots(&many)[0].0, "my email");
    }

    #[test]
    fn previews_collapse_whitespace_and_cap_length() {
        assert_eq!(recent_preview("hello\n\tworld"), "hello world");
        assert_eq!(recent_preview("  short  "), "short");
        let long = "字".repeat(60);
        let preview = recent_preview(&long);
        assert_eq!(preview.chars().count(), 45);
        assert!(preview.ends_with('…'));
    }
}
