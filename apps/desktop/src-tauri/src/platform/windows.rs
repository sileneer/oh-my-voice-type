//! Windows integration:
//! - `WindowsInserter`: UI Automation value insertion at the caret (strategy
//!   ladder level 1), falling back to clipboard write + synthesized paste
//!   (SendInput) with clipboard restore and elevated-target detection.
//! - `WindowsContext`: foreground window app name / title.
//! - `WindowsHotkey`: low-level keyboard hook (`WH_KEYBOARD_LL`) feeding the
//!   shared gesture decoder.
//!
//! The hook does not suppress the activation key; chords therefore keep
//! working for the target app (the gesture decoder cancels takes on chords).

use crate::platform::{HotkeyCallback, HotkeyHandle, HotkeyListener, OutputMuteGuard};
use ovt_core::hotkey::{Edge, GestureDecoder, HotkeyEvent};
use ovt_core::Result;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{BSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_TIMEOUT, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, ERole, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationValuePattern,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_INSERT, VK_RETURN, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetClassNameW, GetForegroundWindow, GetMessageW,
    GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
    IsWindowVisible, PostThreadMessageW, SendMessageTimeoutW, SetForegroundWindow,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, GWL_STYLE, HC_ACTION,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, SMTO_NORMAL, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub use super::{ContextProvider, TargetInfo, TextInserter};

static SESSION_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn set_session_active(active: bool) {
    SESSION_ACTIVE.store(active, Ordering::SeqCst);
}

/// Two distinct system sounds: a soft chime when recording starts, the plain
/// notification tone when it ends. `MessageBeep` is asynchronous and never
/// blocks the session thread.
pub fn feedback_sound(sound: super::FeedbackSound) {
    use windows::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONASTERISK, MB_OK};
    let kind = match sound {
        super::FeedbackSound::Start => MB_ICONASTERISK,
        super::FeedbackSound::Stop => MB_OK,
    };
    unsafe {
        let _ = MessageBeep(kind);
    }
}

// ---------------------------------------------------------------------------
// Insertion
// ---------------------------------------------------------------------------

pub struct WindowsInserter;

impl Default for WindowsInserter {
    fn default() -> Self {
        Self
    }
}

impl TextInserter for WindowsInserter {
    fn insert(&self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        ensure_not_elevated()?;
        // Strategy ladder level 1: UI Automation value insertion, no clipboard.
        // Level 2 (clipboard + paste) covers everything UIA cannot edit:
        // terminals, rich editors, and every failure mode.
        if uia_direct_insert(text) {
            return Ok(());
        }
        paste_with_restore(text)
    }

    fn copy(&self, text: &str) -> Result<()> {
        clipboard_set_text(text)
    }
}

/// Capped document size for the consistency check in [`try_uia_value_insert`];
/// beyond this the read-modify-write cost outweighs the paste fallback.
const DIRECT_INSERT_MAX_CHARS: usize = 20_000;

/// Strategy ladder level 1: insert at the caret through UI Automation without
/// touching the clipboard. Empty fields take the text as-is; other fields are
/// spliced at the caret (replacing any selection), but only when the
/// TextPattern view of the document matches the field value exactly, so
/// line-ending or rich-text differences can never move the insertion point.
/// `false` = the control does not accept direct edits; the caller falls back
/// to the clipboard ladder.
fn uia_direct_insert(text: &str) -> bool {
    let automation = match automation() {
        Ok(automation) => automation,
        Err(_) => return false,
    };
    match unsafe { try_uia_value_insert(&automation, text) } {
        Ok(true) => {
            tracing::info!("inserted via UI Automation value set");
            true
        }
        Ok(false) => {
            tracing::info!("UIA direct insert unsupported; falling back to clipboard paste");
            false
        }
        Err(error) => {
            tracing::warn!(error = %error, "UIA direct insert failed; falling back to clipboard paste");
            false
        }
    }
}

unsafe fn try_uia_value_insert(automation: &IUIAutomation, text: &str) -> Result<bool> {
    let element = automation
        .GetFocusedElement()
        .map_err(|error| accessibility_error("focused element", error))?;
    let secure = element
        .CurrentIsPassword()
        .map(|value| value.as_bool())
        .unwrap_or(false);
    if secure {
        // Refuse to set values in password fields; the clipboard path keeps
        // the v1 behavior for them.
        return Ok(false);
    }
    // Classic Win32 Edit / RichEdit controls take EM_REPLACESEL: a native
    // caret insert that stays on the control's undo stack (a SetValue maps to
    // WM_SETTEXT, which empties it).
    let hwnd = element
        .CurrentNativeWindowHandle()
        .unwrap_or(HWND(std::ptr::null_mut()));
    if let Some(inserted) = win32_edit_replace_selection(hwnd, text) {
        return Ok(inserted);
    }
    let pattern = element
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .map_err(|_| ovt_core::Error::Unsupported("no UI Automation value pattern".into()))?;
    if pattern
        .CurrentIsReadOnly()
        .map(|value| value.as_bool())
        .unwrap_or(true)
    {
        return Ok(false);
    }
    let current = pattern
        .CurrentValue()
        .map_err(|error| accessibility_error("field value", error))?
        .to_string();
    let text_pattern = element
        .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        .ok();
    if current.is_empty() {
        // An empty Value is only trusted when the document agrees: some rich
        // controls report "" while showing text, and SetValue would wipe it.
        if let Some(text_pattern) = text_pattern.as_ref() {
            let document_text = text_pattern
                .DocumentRange()
                .and_then(|document| document.GetText(-1))
                .map_err(|error| accessibility_error("document text", error))?;
            if !document_text.is_empty() {
                return Ok(false);
            }
        }
    }
    let (new_value, restore) = if current.is_empty() {
        (
            text.to_string(),
            Some(RestoreCaret {
                doc_len: 0,
                start: 0,
                removed: 0,
                inserted: text.encode_utf16().count(),
            }),
        )
    } else {
        let Some(pattern_ref) = text_pattern.as_ref() else {
            // No caret information for a non-empty field; a blind SetValue
            // would clobber the text.
            return Ok(false);
        };
        match unsafe { caret_splice(pattern_ref, &current, text)? } {
            Some((new_value, restore)) => (new_value, Some(restore)),
            None => return Ok(false),
        }
    };
    pattern
        .SetValue(&BSTR::from(new_value.as_str()))
        .map_err(|error| accessibility_error("value insertion", error))?;
    if let (Some(text_pattern), Some(restore)) = (&text_pattern, restore) {
        // Best effort: SetValue leaves WinUI controls with a selection their
        // TextPattern refuses to move, which would make the next dictation
        // miss the smart spacing. Re-seat the caret from a fresh range.
        let _ = unsafe { restore_caret_at_end(text_pattern, &restore) };
    }
    Ok(true)
}

/// Where the caret belongs after a direct insert: at the end of the inserted
/// text. All offsets in UTF-16 code units of the old document.
struct RestoreCaret {
    doc_len: usize,
    start: usize,
    removed: usize,
    inserted: usize,
}

unsafe fn restore_caret_at_end(
    pattern: &IUIAutomationTextPattern,
    info: &RestoreCaret,
) -> Result<()> {
    let document = pattern
        .DocumentRange()
        .map_err(|error| accessibility_error("document range", error))?;
    let caret = document
        .Clone()
        .map_err(|error| accessibility_error("caret range", error))?;
    // Degenerate at the document end, then back up to the end of the text we
    // just inserted (in the new document's coordinates).
    caret
        .MoveEndpointByRange(
            TextPatternRangeEndpoint_Start,
            &document,
            TextPatternRangeEndpoint_End,
        )
        .map_err(|error| accessibility_error("caret range move", error))?;
    let back =
        (info.doc_len - info.removed + info.inserted).saturating_sub(info.start + info.inserted);
    if back > 0 {
        caret
            .MoveEndpointByUnit(
                TextPatternRangeEndpoint_Start,
                TextUnit_Character,
                -(back as i32),
            )
            .map_err(|error| accessibility_error("caret range move", error))?;
        // Collapse onto the moved start: selecting [start, doc end] would
        // leave the text after the insertion selected, and the next keystroke
        // would delete it.
        caret
            .MoveEndpointByRange(
                TextPatternRangeEndpoint_End,
                &caret
                    .Clone()
                    .map_err(|error| accessibility_error("caret range", error))?,
                TextPatternRangeEndpoint_Start,
            )
            .map_err(|error| accessibility_error("caret range move", error))?;
    }
    caret
        .Select()
        .map_err(|error| accessibility_error("caret restore", error))?;
    Ok(())
}

/// Replacement text for the field value: `current` with the caret selection
/// (in UTF-16 code units, from the TextPattern view) replaced by `text`, plus
/// the caret-restore info. `Ok(None)` = no trustworthy caret, fall back to
/// the clipboard.
unsafe fn caret_splice(
    pattern: &IUIAutomationTextPattern,
    current: &str,
    text: &str,
) -> Result<Option<(String, RestoreCaret)>> {
    let ranges = pattern
        .GetSelection()
        .map_err(|error| accessibility_error("text selection", error))?;
    if ranges.Length().unwrap_or(0) != 1 {
        return Ok(None);
    }
    let caret = ranges
        .GetElement(0)
        .map_err(|error| accessibility_error("caret range", error))?;
    let document = pattern
        .DocumentRange()
        .map_err(|error| accessibility_error("document range", error))?;
    let document_text = document
        .GetText(-1)
        .map_err(|error| accessibility_error("document text", error))?
        .to_string();
    if document_text != current || document_text.chars().count() > DIRECT_INSERT_MAX_CHARS {
        return Ok(None);
    }
    // The caret offset is the length of [document start, selection start].
    // CompareEndpoints only promises a sign (Chromium returns -1/0/1), so it
    // cannot serve as an offset.
    let prefix = document
        .Clone()
        .map_err(|error| accessibility_error("caret prefix range", error))?;
    prefix
        .MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            &caret,
            TextPatternRangeEndpoint_Start,
        )
        .map_err(|error| accessibility_error("caret prefix range", error))?;
    let prefix_text = prefix
        .GetText(-1)
        .map_err(|error| accessibility_error("caret prefix text", error))?
        .to_string();
    let selection = caret.GetText(-1).unwrap_or_default().to_string();
    // Both pieces must line up with the value, or the offset is untrustworthy.
    let Some(rest) = current.strip_prefix(prefix_text.as_str()) else {
        return Ok(None);
    };
    if !rest.starts_with(selection.as_str()) {
        return Ok(None);
    }
    let start = prefix_text.encode_utf16().count();
    let removed = selection.encode_utf16().count();
    let inserted = text.encode_utf16().count();
    Ok(Some((
        splice_utf16(current, start, start + removed, text),
        RestoreCaret {
            doc_len: document_text.encode_utf16().count(),
            start,
            removed,
            inserted,
        },
    )))
}

/// Replace `value[start..end]` (UTF-16 code units) with `text`; an empty span
/// inserts at the offset. UIA text offsets are UTF-16 based, so surrogate
/// pairs are handled by counting, not by chars.
fn splice_utf16(value: &str, start: usize, end: usize, text: &str) -> String {
    let mut result = String::with_capacity(value.len() + text.len());
    let mut consumed = 0usize;
    let mut inserted = false;
    for ch in value.chars() {
        if !inserted && consumed >= start {
            result.push_str(text);
            inserted = true;
        }
        if !(consumed >= start && consumed < end) {
            result.push(ch);
        }
        consumed += ch.len_utf16();
    }
    if !inserted {
        result.push_str(text);
    }
    result
}

const EM_REPLACESEL: u32 = 0x00C2;
const ES_READONLY: i32 = 0x0800;

/// Insert at the caret of a classic Win32 Edit / RichEdit control with an
/// undoable `EM_REPLACESEL` (the window manager marshals it across processes).
/// `None` = not such a control, try UI Automation; `Some(false)` = read-only
/// or the message could not be sent at all, fall back to the clipboard.
unsafe fn win32_edit_replace_selection(hwnd: HWND, text: &str) -> Option<bool> {
    if hwnd.0.is_null() {
        return None;
    }
    let class = window_class(hwnd);
    let is_edit =
        class.eq_ignore_ascii_case("Edit") || class.to_ascii_lowercase().starts_with("richedit");
    if !is_edit {
        return None;
    }
    if GetWindowLongW(hwnd, GWL_STYLE) & ES_READONLY != 0 {
        return Some(false);
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SMTO_NORMAL, not SMTO_ABORTIFHUNG: a timeout must always mean "sent".
    // The message is not cancelled when the wait runs out; a slow (or briefly
    // hung) target still inserts the text once it catches up, so falling back
    // to paste then would insert it twice.
    let sent = SendMessageTimeoutW(
        hwnd,
        EM_REPLACESEL,
        WPARAM(1), // can undo
        LPARAM(wide.as_ptr() as isize),
        SMTO_NORMAL,
        1_000,
        None,
    );
    if sent.0 != 0 {
        tracing::info!(class = %class, "inserted via EM_REPLACESEL");
        return Some(true);
    }
    if GetLastError() == ERROR_TIMEOUT {
        tracing::warn!(class = %class, "EM_REPLACESEL timed out; the target will apply it late");
        return Some(true);
    }
    Some(false)
}

/// How long the dictated text stays on the clipboard after Ctrl+V. Targets read
/// the clipboard asynchronously; 700 ms was short enough that a busy app (large
/// Electron/Office windows) could paste the restored old content instead.
const CLIPBOARD_RESTORE_DELAY: Duration = Duration::from_millis(1500);

enum ClipboardSnapshot {
    Text(String),
    Image(arboard::ImageData<'static>),
    Empty,
}

fn clipboard_snapshot() -> ClipboardSnapshot {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return ClipboardSnapshot::Empty;
    };
    if let Ok(text) = clipboard.get_text() {
        return ClipboardSnapshot::Text(text);
    }
    // Only text was saved before, so a copied screenshot was silently replaced
    // by the dictation.
    match clipboard.get_image() {
        Ok(image) => ClipboardSnapshot::Image(image.to_owned_img()),
        Err(_) => ClipboardSnapshot::Empty,
    }
}

fn clipboard_restore(snapshot: ClipboardSnapshot) {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return;
    };
    let _ = match snapshot {
        ClipboardSnapshot::Text(text) => clipboard.set_text(text),
        ClipboardSnapshot::Image(image) => clipboard.set_image(image),
        ClipboardSnapshot::Empty => clipboard.clear(),
    };
}

fn paste_with_restore(text: &str) -> Result<()> {
    let previous = clipboard_snapshot();
    clipboard_set_transient_text(text)?;
    std::thread::sleep(Duration::from_millis(30));
    send_paste_keystrokes()?;
    let inserted = text.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(CLIPBOARD_RESTORE_DELAY);
        // Leave the clipboard alone if the user copied something meanwhile.
        if clipboard_get_text().as_deref() == Some(inserted.as_str()) {
            clipboard_restore(previous);
        }
    });
    Ok(())
}

/// The paste-only copy is kept out of Win+V history and cloud clipboard sync:
/// it is restored a moment later and dictated text should not linger there.
fn clipboard_set_transient_text(text: &str) -> Result<()> {
    use arboard::SetExtWindows;
    let mut cb = arboard::Clipboard::new()
        .map_err(|e| ovt_core::Error::Insert(format!("clipboard unavailable: {e}")))?;
    cb.set()
        .exclude_from_history()
        .exclude_from_cloud()
        .text(text.to_string())
        .map_err(|e| ovt_core::Error::Insert(format!("clipboard write failed: {e}")))
}

fn clipboard_set_text(text: &str) -> Result<()> {
    let mut cb = arboard::Clipboard::new()
        .map_err(|e| ovt_core::Error::Insert(format!("clipboard unavailable: {e}")))?;
    cb.set_text(text.to_string())
        .map_err(|e| ovt_core::Error::Insert(format!("clipboard write failed: {e}")))
}

fn clipboard_get_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Press Backspace `count` times in the focused window. Used to undo the last
/// insertion: a UIA value write and plenty of editors never put that insert on
/// the undo stack, so Ctrl+Z is not reliable.
pub fn delete_backwards(count: usize) -> Result<()> {
    if count == 0 {
        return Ok(());
    }
    ensure_not_elevated()?;
    // Long dictations mean hundreds of keys; send them in bounded batches so a
    // single SendInput never has to allocate a huge array.
    const BATCH: usize = 64;
    let mut remaining = count;
    while remaining > 0 {
        let n = remaining.min(BATCH);
        let mut inputs = Vec::with_capacity(n * 2);
        for _ in 0..n {
            inputs.push(key_input(VK_BACK.0, false));
            inputs.push(key_input(VK_BACK.0, true));
        }
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent != inputs.len() as u32 {
            return Err(ovt_core::Error::Insert(
                "the focused window blocks simulated input (elevated app?)".into(),
            ));
        }
        remaining -= n;
        if remaining > 0 {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    Ok(())
}

/// Press Enter once in the focused window. Used by an app rule that sends a
/// chat message right after dictating into it.
pub fn press_enter() -> Result<()> {
    ensure_not_elevated()?;
    let inputs = [key_input(VK_RETURN.0, false), key_input(VK_RETURN.0, true)];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        return Err(ovt_core::Error::Insert(
            "the focused window blocks simulated input (elevated app?)".into(),
        ));
    }
    Ok(())
}

fn send_paste_keystrokes() -> Result<()> {
    let (mods, key) = paste_shortcut_for_foreground();
    let mut inputs: Vec<INPUT> = Vec::new();
    for &m in &mods {
        inputs.push(key_input(m, false));
    }
    inputs.push(key_input(key, false));
    inputs.push(key_input(key, true));
    for &m in mods.iter().rev() {
        inputs.push(key_input(m, true));
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent != inputs.len() as u32 {
        return Err(ovt_core::Error::Insert(
            "the focused window blocks simulated input (elevated app?) — text copied to the clipboard instead"
                .into(),
        ));
    }
    Ok(())
}

/// Marks keystrokes this app synthesizes (paste, menu mask) so its own hook
/// can tell them apart from other injected input ("OVT" + 0x01).
const OVT_INJECTED_TAG: usize = 0x4F56_5401;

fn key_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: OVT_INJECTED_TAG,
            },
        },
    }
}

/// Ctrl+V is wrong in most terminals; route per app.
fn paste_shortcut_for(class_and_exe: &str) -> (Vec<u16>, u16) {
    let name = class_and_exe.to_lowercase();
    let is_terminalish = ["consolewindowclass", "conhost", "mintty", "windowsterminal"]
        .iter()
        .any(|t| name.contains(t));
    if is_terminalish {
        (vec![VK_SHIFT.0], VK_INSERT.0)
    } else {
        (vec![VK_CONTROL.0], VK_V.0)
    }
}

fn paste_shortcut_for_foreground() -> (Vec<u16>, u16) {
    let exe = foreground_exe();
    let class = foreground_class();
    paste_shortcut_for(&format!("{class} {exe}"))
}

fn foreground_class() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut buf = [0u16; 256];
        let n = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..(n.max(0) as usize).min(256)])
    }
}

fn foreground_exe() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok {
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            path.rsplit(['\\', '/']).next().unwrap_or("").to_string()
        } else {
            String::new()
        }
    }
}

/// Refuse when the target app runs elevated and this app does not: UIPI drops
/// SendInput into higher-integrity windows *silently*, so the session reported
/// "inserted" while nothing was typed. Returning an error makes the host copy
/// the text and say so. The old check (can we open the process?) always
/// passed, because limited-query access is granted to elevated processes too.
fn ensure_not_elevated() -> Result<()> {
    let Some(pid) = foreground_pid(unsafe { GetForegroundWindow() }) else {
        return Ok(());
    };
    let own = process_elevated(unsafe { GetCurrentProcessId() }).unwrap_or(false);
    if !own && process_elevated(pid) == Some(true) {
        return Err(ovt_core::Error::Insert(
            "the focused app runs as administrator, which blocks typed input from this app — the text was copied to the clipboard instead"
                .into(),
        ));
    }
    Ok(())
}

/// Whether a process runs with an elevated (administrator) token; `None` when
/// the token cannot be read, which is treated as "not known to be elevated".
fn process_elevated(pid: u32) -> Option<bool> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::OpenProcessToken;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        let _ = CloseHandle(process);
        opened.ok()?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        let queried = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut std::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        let _ = CloseHandle(token);
        queried.ok()?;
        Some(elevation.TokenIsElevated != 0)
    }
}

// ---------------------------------------------------------------------------
// Foreground context
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct WindowsContext;

impl WindowsContext {
    fn base_target(&self) -> TargetInfo {
        let hwnd = unsafe { GetForegroundWindow() };
        let pid = foreground_pid(hwnd);
        let title = window_title(hwnd);
        let class = foreground_class();
        let exe = foreground_exe();
        let app_name = if !exe.is_empty() {
            exe.trim_end_matches(".exe").to_string()
        } else if !class.is_empty() {
            class
        } else {
            "unknown".to_string()
        };
        let stable_target_id = Some(format!("{}:{}", pid.unwrap_or(0), hwnd.0 as isize));
        TargetInfo {
            app_name: Some(app_name),
            window_title: if title.is_empty() { None } else { Some(title) },
            process_id: pid,
            stable_target_id,
            accessibility_ok: automation().is_ok(),
            ..TargetInfo::default()
        }
    }
}

impl ContextProvider for WindowsContext {
    fn target(&self) -> TargetInfo {
        self.base_target()
    }

    fn capture(&self) -> Result<TargetInfo> {
        let mut info = self.base_target();
        if let Ok(automation) = automation() {
            if let Ok(element) = unsafe { automation.GetFocusedElement() } {
                info.secure_field = unsafe { element.CurrentIsPassword() }
                    .map(|value| value.as_bool())
                    .unwrap_or(false);
            }
        }
        Ok(info)
    }

    fn capture_selection(&self) -> Result<TargetInfo> {
        let mut info = self.base_target();
        let automation = automation()?;
        let element = unsafe { automation.GetFocusedElement() }
            .map_err(|error| accessibility_error("focused element", error))?;
        let secure = unsafe { element.CurrentIsPassword() }
            .map(|value| value.as_bool())
            .unwrap_or(false);
        if secure {
            return Err(ovt_core::Error::Insert(
                "the focused field is a password field; selection editing is blocked".into(),
            ));
        }
        let pattern =
            unsafe { element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
                .map_err(|_| {
                ovt_core::Error::Unsupported(
                    "the focused control does not expose a supported UI Automation text selection"
                        .into(),
                )
            })?;
        let ranges = unsafe { pattern.GetSelection() }
            .map_err(|error| accessibility_error("text selection", error))?;
        if unsafe { ranges.Length() }.unwrap_or(0) != 1 {
            return Err(ovt_core::Error::Insert(
                "select non-empty text in the target app before editing".into(),
            ));
        }
        let range = unsafe { ranges.GetElement(0) }
            .map_err(|error| accessibility_error("selected text range", error))?;
        let text = unsafe { range.GetText(-1) }
            .map_err(|error| accessibility_error("selected text", error))?;
        let selection = text.to_string();
        if selection.is_empty() {
            return Err(ovt_core::Error::Insert(
                "the selection is empty; select text before editing".into(),
            ));
        }
        let element_pid = unsafe { element.CurrentProcessId() }
            .ok()
            .map(|pid| pid as u32);
        let element_hwnd =
            unsafe { element.CurrentNativeWindowHandle() }.unwrap_or(HWND(std::ptr::null_mut()));
        if element_pid.is_some() {
            info.process_id = element_pid;
        }
        if !element_hwnd.0.is_null() {
            info.stable_target_id = Some(format!(
                "{}:{}",
                info.process_id.unwrap_or(0),
                element_hwnd.0 as isize
            ));
        }
        info.selection_hash = Some(super::revision_hash(
            &info.stable_target_id,
            &Some(selection.clone()),
            &info.app_name,
        ));
        info.selection_revision = info.selection_hash.clone();
        info.selection = Some(selection);
        info.selection_supported = true;
        info.accessibility_ok = true;
        Ok(info)
    }

    fn text_before_caret(&self, max_chars: usize) -> Option<String> {
        if max_chars == 0 {
            return None;
        }
        let automation = automation().ok()?;
        unsafe {
            let element = automation.GetFocusedElement().ok()?;
            if element
                .CurrentIsPassword()
                .is_ok_and(|secure| secure.as_bool())
            {
                return None;
            }
            let pattern = element
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            let ranges = pattern.GetSelection().ok()?;
            if ranges.Length().ok()? < 1 {
                return None;
            }
            // The selection (degenerate at the caret) extended backwards.
            let before = ranges.GetElement(0).ok()?.Clone().ok()?;
            before
                .MoveEndpointByUnit(
                    TextPatternRangeEndpoint_Start,
                    TextUnit_Character,
                    -(max_chars.min(4000) as i32),
                )
                .ok()?;
            before
                .MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    &ranges.GetElement(0).ok()?,
                    TextPatternRangeEndpoint_Start,
                )
                .ok()?;
            Some(before.GetText(-1).ok()?.to_string())
        }
    }

    fn replace_selection(&self, expected: &TargetInfo, text: &str) -> Result<()> {
        let current = self.capture_selection()?;
        if current.secure_field {
            return Err(ovt_core::Error::Insert(
                "refusing to replace text in a secure field".into(),
            ));
        }
        if current.stable_target_id != expected.stable_target_id
            || current.selection_revision != expected.selection_revision
            || current.selection_hash != expected.selection_hash
        {
            return Err(ovt_core::Error::Insert(
                "the target or selection changed; text was copied for manual paste instead".into(),
            ));
        }
        let automation = automation()?;
        let element = unsafe { automation.GetFocusedElement() }
            .map_err(|error| accessibility_error("focused element", error))?;
        let pattern =
            unsafe { element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
                .map_err(|_| {
                ovt_core::Error::Unsupported(
                    "this control does not support UI Automation selection replacement".into(),
                )
            })?;
        let ranges = unsafe { pattern.GetSelection() }
            .map_err(|error| accessibility_error("text selection", error))?;
        let range = unsafe { ranges.GetElement(0) }
            .map_err(|error| accessibility_error("selected text range", error))?;
        unsafe { range.Select() }
            .map_err(|error| accessibility_error("selection activation", error))?;
        ensure_not_elevated()?;
        paste_with_restore(text)
    }
}

fn automation() -> Result<IUIAutomation> {
    unsafe {
        // A session worker initializes its own MTA. If the caller already has
        // an STA, RPC_E_CHANGED_MODE is harmless and the existing COM apartment
        // continues to service the interface.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).map_err(|error| {
            ovt_core::Error::Unsupported(format!("UI Automation is unavailable: {error}"))
        })
    }
}

fn accessibility_error(operation: &str, error: windows::core::Error) -> ovt_core::Error {
    ovt_core::Error::Unsupported(format!("UI Automation {operation} failed: {error}"))
}

fn foreground_pid(hwnd: HWND) -> Option<u32> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

fn window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; len as usize + 1];
        let count = GetWindowTextW(hwnd, &mut buffer);
        String::from_utf16_lossy(&buffer[..count.max(0) as usize])
    }
}

pub fn is_own_target(target: &TargetInfo) -> bool {
    target.process_id == Some(unsafe { GetCurrentProcessId() })
}

/// Last foreground window owned by another process (raw HWND value).
static LAST_EXTERNAL_FOREGROUND: AtomicIsize = AtomicIsize::new(0);

/// Remember which app the user was in. Clicking the tray menu or the main
/// window's start button makes this process the foreground, and a session must
/// never type into itself, so those starts hand focus back to this window.
pub fn start_foreground_tracker() {
    let _ = std::thread::Builder::new()
        .name("ovt-foreground".into())
        .spawn(|| {
            let own = unsafe { GetCurrentProcessId() };
            loop {
                let hwnd = unsafe { GetForegroundWindow() };
                if !hwnd.0.is_null()
                    && foreground_pid(hwnd).is_some_and(|pid| pid != own)
                    && unsafe { IsWindowVisible(hwnd) }.as_bool()
                    && !is_shell_surface(&window_class(hwnd))
                {
                    LAST_EXTERNAL_FOREGROUND.store(hwnd.0 as isize, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
}

/// Taskbar, tray overflow, desktop and Start/flyout hosts briefly take the
/// foreground when the user reaches for the tray icon. They are not places to
/// type into, and recording them made a tray start hand focus to a flyout that
/// had already closed, so the start failed.
fn is_shell_surface(class: &str) -> bool {
    matches!(
        class,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "XamlExplorerHostIslandWindow"
            | "Windows.UI.Core.CoreWindow"
            | "Progman"
            | "WorkerW"
    )
}

fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..(n.max(0) as usize).min(buf.len())])
}

/// Re-activate the window a session captured (`stable_target_id` is
/// "pid:hwnd"), if it still exists and still belongs to that process.
pub fn focus_target(target: &TargetInfo) -> bool {
    let Some((pid, raw)) = target
        .stable_target_id
        .as_deref()
        .and_then(|id| id.split_once(':'))
        .and_then(|(pid, hwnd)| Some((pid.parse::<u32>().ok()?, hwnd.parse::<isize>().ok()?)))
    else {
        return false;
    };
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    unsafe {
        IsWindow(Some(hwnd)).as_bool()
            && foreground_pid(hwnd) == Some(pid)
            && SetForegroundWindow(hwnd).as_bool()
    }
}

/// Bring back the last external app. Allowed by Windows' foreground lock
/// because this process currently owns the foreground.
pub fn focus_previous_app() -> bool {
    let raw = LAST_EXTERNAL_FOREGROUND.load(Ordering::Relaxed);
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    unsafe { IsWindow(Some(hwnd)).as_bool() && SetForegroundWindow(hwnd).as_bool() }
}

pub fn foreground_work_area() -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let area = info.rcWork;
        Some((
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
        ))
    }
}

enum MuteCommand {
    Restore(Sender<Result<()>>),
}

struct WindowsMuteGuard {
    commands: Sender<MuteCommand>,
    restored: bool,
}

impl OutputMuteGuard for WindowsMuteGuard {
    fn restore(&mut self) -> Result<()> {
        if self.restored {
            return Ok(());
        }
        let (reply, receiver) = channel();
        self.commands
            .send(MuteCommand::Restore(reply))
            .map_err(|_| ovt_core::Error::Audio("output mute worker stopped".into()))?;
        let result = receiver
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| ovt_core::Error::Audio("output mute restore timed out".into()))?;
        result?;
        self.restored = true;
        Ok(())
    }
}

pub fn mute_output() -> Result<Box<dyn OutputMuteGuard>> {
    let (command_tx, command_rx) = channel::<MuteCommand>();
    let (ready_tx, ready_rx) = channel::<Result<()>>();
    std::thread::Builder::new()
        .name("ovt-output-mute".into())
        .spawn(move || {
            let setup = (|| -> Result<()> {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let enumerator: IMMDeviceEnumerator =
                        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(
                            |error| ovt_core::Error::Audio(format!("audio endpoint: {error}")),
                        )?;
                    let device = enumerator
                        .GetDefaultAudioEndpoint(eRender, ERole(eConsole.0))
                        .map_err(|error| {
                            ovt_core::Error::Audio(format!("default output endpoint: {error}"))
                        })?;
                    let volume: IAudioEndpointVolume =
                        device.Activate(CLSCTX_ALL, None).map_err(|error| {
                            ovt_core::Error::Audio(format!("endpoint volume: {error}"))
                        })?;
                    let was_muted =
                        volume
                            .GetMute()
                            .map(|muted| muted.as_bool())
                            .map_err(|error| {
                                ovt_core::Error::Audio(format!("read output mute: {error}"))
                            })?;
                    volume.SetMute(true, std::ptr::null()).map_err(|error| {
                        ovt_core::Error::Audio(format!("mute system output: {error}"))
                    })?;
                    ready_tx
                        .send(Ok(()))
                        .map_err(|_| ovt_core::Error::Audio("mute caller disconnected".into()))?;
                    loop {
                        match command_rx.recv() {
                            Ok(MuteCommand::Restore(reply)) => {
                                let restored =
                                    volume
                                        .SetMute(was_muted, std::ptr::null())
                                        .map_err(|error| {
                                            ovt_core::Error::Audio(format!(
                                                "restore system output mute: {error}"
                                            ))
                                        });
                                let done = restored.is_ok();
                                let _ = reply.send(restored);
                                if done {
                                    break;
                                }
                            }
                            Err(_) => {
                                let _ = volume.SetMute(was_muted, std::ptr::null());
                                break;
                            }
                        }
                    }
                }
                Ok(())
            })();
            if let Err(error) = setup {
                let _ = ready_tx.send(Err(error));
            }
        })
        .map_err(|error| ovt_core::Error::Audio(format!("start output mute worker: {error}")))?;
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| ovt_core::Error::Audio("output mute startup timed out".into()))??;
    Ok(Box::new(WindowsMuteGuard {
        commands: command_tx,
        restored: false,
    }))
}

// ---------------------------------------------------------------------------
// Global hotkey (low-level keyboard hook)
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct WindowsHotkey;

impl HotkeyListener for WindowsHotkey {
    fn start(
        &self,
        key: &str,
        smart: bool,
        callback: HotkeyCallback,
    ) -> Result<Box<dyn HotkeyHandle + Send + Sync>> {
        let Some(vk) = parse_hotkey_key(key) else {
            return Err(ovt_core::Error::Config(format!(
                "unsupported hotkey {key:?} (use right-alt, left-alt, right-ctrl, f6..f12)"
            )));
        };
        let (tx, rx) = std::sync::mpsc::channel::<Result<u32>>();
        std::thread::Builder::new()
            .name("ovt-hotkey-hook".into())
            .spawn(move || run_hotkey_thread(vk, smart, Duration::from_millis(350), callback, tx))
            .map_err(|e| ovt_core::Error::Unsupported(format!("cannot start hook thread: {e}")))?;
        let thread_id = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| ovt_core::Error::Unsupported("hotkey hook did not start".into()))??;
        Ok(Box::new(WinHookHandle {
            thread_id: Some(thread_id),
        }))
    }
}

fn parse_hotkey_key(key: &str) -> Option<u16> {
    Some(match key.trim().to_lowercase().as_str() {
        "right-alt" | "rightalt" | "ralt" => 0xA5, // VK_RMENU
        "left-alt" | "leftalt" | "lalt" => 0xA4,   // VK_LMENU
        "right-ctrl" | "rightctrl" | "rctrl" => 0xA3,
        "left-ctrl" | "leftctrl" | "lctrl" => 0xA2,
        "right-shift" | "rightshift" | "rshift" => 0xA1,
        "f6" => 0x75,
        "f7" => 0x76,
        "f8" => 0x77,
        "f9" => 0x78,
        "f10" => 0x79,
        "f11" => 0x7A,
        "f12" => 0x7B,
        "pause" => 0x13,
        _ => return None,
    })
}

struct HookCtx {
    vk: u16,
    decoder: GestureDecoder,
    callback: HotkeyCallback,
    /// The activation key is physically down (used to skip auto-repeat).
    key_down: bool,
}

/// `VK_LMENU` / `VK_RMENU`. A lone Alt press and release activates the menu bar
/// of the focused app, which then swallows the synthesized paste.
fn is_alt_vk(vk: u16) -> bool {
    matches!(vk, 0xA4 | 0xA5)
}

/// Unassigned virtual key (the same "menu mask" key AutoHotkey uses). Tapping
/// it while Alt is down makes Windows treat the Alt press as a chord, so no
/// menu activation happens on release.
const VK_MENU_MASK: u16 = 0xE8;

/// AltGr layouts synthesize an `LCtrl` edge with this scan code around every
/// Right Alt edge; it is not a real chord key.
const ALTGR_FAKE_LCTRL_SCAN: u32 = 0x21D;

fn is_ignored_hook_event(kb: &KBDLLHOOKSTRUCT) -> bool {
    // Our own SendInput (paste keystrokes, the menu mask) must not reach the
    // gesture decoder, where it would look like a chord and cancel the take.
    // Match only events this app injected (tagged via `dwExtraInfo`). Ignoring
    // every LLKHF_INJECTED event also dropped keys from remappers (PowerToys
    // Keyboard Manager, AutoHotkey), the On-Screen Keyboard and accessibility
    // tools, so a key remapped to Right Alt could no longer start dictation.
    let ours = kb.flags.0 & LLKHF_INJECTED.0 != 0 && kb.dwExtraInfo == OVT_INJECTED_TAG;
    let altgr_ctrl = kb.vkCode == 0xA2 && kb.scanCode == ALTGR_FAKE_LCTRL_SCAN;
    ours || altgr_ctrl
}

fn send_menu_mask() {
    let inputs = [
        key_input(VK_MENU_MASK, false),
        key_input(VK_MENU_MASK, true),
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn run_hotkey_thread(
    vk: u16,
    smart: bool,
    threshold: Duration,
    callback: HotkeyCallback,
    tx: Sender<Result<u32>>,
) {
    let ctx = Arc::new(Mutex::new(HookCtx {
        vk,
        decoder: GestureDecoder::new(threshold, smart),
        callback,
        key_down: false,
    }));
    CTX.with(|slot| {
        *slot.borrow_mut() = Some(ctx.clone());
    });
    let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), None, 0) };
    let Ok(hook) = hook else {
        let _ = tx.send(Err(ovt_core::Error::Unsupported(
            "global keyboard hook could not be installed (Win32 error)".into(),
        )));
        return;
    };
    let _ = tx.send(Ok(unsafe { GetCurrentThreadId() }));
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(hook);
    }
}

thread_local! {
    static CTX: RefCell<Option<Arc<Mutex<HookCtx>>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if is_ignored_hook_event(kb) {
            return unsafe { CallNextHookEx(None, code, wparam, lparam) };
        }
        if kb.vkCode == 0x1B && SESSION_ACTIVE.load(Ordering::SeqCst) {
            let ctx_opt = CTX.with(|slot| slot.borrow().clone());
            if let Some(ctx_arc) = ctx_opt {
                if let Ok(mut ctx) = ctx_arc.lock() {
                    ctx.decoder.reset();
                    (ctx.callback)(HotkeyEvent::Cancel);
                }
            }
            return LRESULT(1);
        }
        let edge = match wparam.0 as u32 {
            WM_KEYDOWN | WM_SYSKEYDOWN => Some(Edge::Down),
            WM_KEYUP | WM_SYSKEYUP => Some(Edge::Up),
            _ => None,
        };
        if let Some(edge) = edge {
            let ctx_opt = CTX.with(|slot| slot.borrow().clone());
            if let Some(ctx_arc) = ctx_opt {
                if let Ok(mut ctx) = ctx_arc.lock() {
                    let is_target = kb.vkCode == u32::from(ctx.vk);
                    if is_target && edge == Edge::Down && !ctx.key_down && is_alt_vk(ctx.vk) {
                        send_menu_mask();
                    }
                    if is_target {
                        ctx.key_down = edge == Edge::Down;
                    }
                    if is_target && edge == Edge::Down {
                        ctx.decoder
                            .sync_session(SESSION_ACTIVE.load(Ordering::SeqCst));
                    }
                    let event = if is_target {
                        ctx.decoder.on_edge(edge, Instant::now())
                    } else if edge == Edge::Down {
                        ctx.decoder.note_other_key()
                    } else {
                        None
                    };
                    if let Some(ev) = event {
                        (ctx.callback)(ev);
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

struct WinHookHandle {
    thread_id: Option<u32>,
}

impl HotkeyHandle for WinHookHandle {
    fn stop(&mut self) {
        if let Some(id) = self.thread_id.take() {
            unsafe {
                let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for WinHookHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_utf16_replaces_spans_and_appends() {
        assert_eq!(splice_utf16("hello", 2, 2, "X"), "heXllo");
        assert_eq!(splice_utf16("hello", 1, 3, "X"), "hXlo");
        // A surrogate pair counts as two UTF-16 units and is removed whole.
        assert_eq!(splice_utf16("a😀b", 1, 3, "x"), "axb");
        assert_eq!(splice_utf16("abc", 5, 5, "Z"), "abcZ");
        assert_eq!(splice_utf16("", 0, 0, "hi"), "hi");
    }

    #[test]
    fn hotkey_names_parse() {
        assert_eq!(parse_hotkey_key("right-alt"), Some(0xA5));
        assert_eq!(parse_hotkey_key("right-ctrl"), Some(0xA3));
        assert_eq!(parse_hotkey_key("F8"), Some(0x77));
        assert_eq!(parse_hotkey_key("nope"), None);
    }

    #[test]
    fn injected_and_altgr_events_are_ignored() {
        let tagged = |vk: u32, scan: u32, flags: u32, extra: usize| KBDLLHOOKSTRUCT {
            vkCode: vk,
            scanCode: scan,
            flags: windows::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT_FLAGS(flags),
            dwExtraInfo: extra,
            ..KBDLLHOOKSTRUCT::default()
        };
        let event = |vk: u32, scan: u32, flags: u32| tagged(vk, scan, flags, 0);
        // Our own Ctrl+V and menu-mask keystrokes carry the tag.
        let ours = |vk: u16| {
            // SAFETY: key_input always builds a keyboard INPUT.
            let extra = unsafe { key_input(vk, false).Anonymous.ki.dwExtraInfo };
            tagged(u32::from(vk), 0, LLKHF_INJECTED.0, extra)
        };
        assert!(is_ignored_hook_event(&ours(VK_V.0)));
        assert!(is_ignored_hook_event(&ours(VK_MENU_MASK)));
        // Other injectors (PowerToys remaps, AutoHotkey, OSK) still count:
        // a key remapped to Right Alt must start dictation.
        assert!(!is_ignored_hook_event(&event(0xA5, 0x38, LLKHF_INJECTED.0)));
        assert!(!is_ignored_hook_event(&tagged(
            0xA5,
            0x38,
            LLKHF_INJECTED.0,
            7
        )));
        // AltGr's synthesized left Ctrl.
        assert!(is_ignored_hook_event(&event(
            0xA2,
            ALTGR_FAKE_LCTRL_SCAN,
            0
        )));
        // A real left Ctrl or letter is a genuine chord key.
        assert!(!is_ignored_hook_event(&event(0xA2, 0x1D, 0)));
        assert!(!is_ignored_hook_event(&event(0x41, 0x1E, 0)));
        assert!(is_alt_vk(0xA5) && is_alt_vk(0xA4) && !is_alt_vk(0xA3));
    }

    #[test]
    fn focus_target_refuses_unusable_target_ids() {
        let target = |id: Option<&str>| TargetInfo {
            stable_target_id: id.map(str::to_string),
            ..TargetInfo::default()
        };
        assert!(!focus_target(&target(None)));
        assert!(!focus_target(&target(Some("not-an-id"))));
        assert!(!focus_target(&target(Some("1234:0"))));
        // A handle that is no window at all is never activated.
        assert!(!focus_target(&target(Some("1234:1"))));
    }

    #[test]
    fn reads_this_process_elevation() {
        // The test runner can always read its own token; a non-admin shell is
        // not elevated. (Asserting only that it is readable keeps the test
        // valid when CI happens to run elevated.)
        assert!(process_elevated(unsafe { GetCurrentProcessId() }).is_some());
        assert_eq!(process_elevated(0), None);
    }

    #[test]
    fn terminal_shortcuts_route() {
        let (mods, key) = paste_shortcut_for("ConsoleWindowClass conhost.exe");
        assert_eq!(mods, vec![VK_SHIFT.0]);
        assert_eq!(key, VK_INSERT.0);
        let (mods, key) = paste_shortcut_for("Chrome_WidgetWin_1 chrome.exe");
        assert_eq!(mods, vec![VK_CONTROL.0]);
        assert_eq!(key, VK_V.0);
    }
}
