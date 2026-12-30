//! Select once per public operation (including the entire send/read-many).
use crate::ax_core::KakaoBackend;
use crate::error::{KaxError, Result};
use crate::macos_ax_logic::{MAX_MEMBER_LIMIT, MAX_ROOM_SCROLL_LIMIT};
use crate::state::{load_private_json, sha256_hex};
use crate::validation::{
    validate_integer, validate_operation_id, validate_query_text, validate_send_text,
    validate_title, validate_wait_seconds, validate_win_text,
};
use crate::win32_api::{OcrBackend, Win32Api};
use crate::win32_clipboard::ClipboardBackend;
use crate::win32_engine::{self, blocked_response, OCR_SOURCE, WIN32_SOURCE};
use crate::win32_qt_engine::{WindowsQtAx, UIA_SOURCE};
use crate::win32_uia::UiaApi;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct WindowsDispatchBackend<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> {
    pub qt: WindowsQtAx<A, C, O, U>,
}

impl<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi>
    WindowsDispatchBackend<A, C, O, U>
{
    pub fn new(api: Arc<A>, clipboard: Arc<C>, ocr: Arc<O>, uia: Arc<U>) -> Self {
        Self {
            qt: WindowsQtAx::new(api, clipboard, ocr, uia),
        }
    }

    pub fn selected(&self) -> Result<&dyn KakaoBackend> {
        let legacy = &self.qt.win;
        let _dpi = legacy.api.dpi_aware();
        let mut best = 0;
        let mut selected = None;
        let mut ambiguous = false;
        let old = legacy.candidates()?;
        let mut modern = self.qt.candidates()?;
        if !old.is_empty() {
            for app in &mut modern {
                self.qt.ready_candidate(app)?;
            }
        }
        for (qt, candidates) in [(false, old), (true, modern)] {
            for app in candidates {
                let visible =
                    legacy.api.is_window_visible(app.hwnd) || legacy.api.is_iconic(app.hwnd);
                let rank = match (app.online.is_some() && !app.locked, visible, app.locked) {
                    (true, true, _) => 6,
                    (true, false, _) => 5,
                    (_, true, true) => 4,
                    (_, false, true) => 3,
                    (_, true, _) => 2,
                    _ => 1,
                };
                if rank > best {
                    best = rank;
                    selected = Some(qt);
                    ambiguous = false;
                } else if rank == best {
                    ambiguous = true;
                }
            }
        }
        if ambiguous {
            return Err(KaxError::blocked(match best {
                1 | 2 => "not_logged_in",
                3 | 4 => "lock_mode_active",
                _ => "app_window_ambiguous",
            }));
        }
        match selected {
            Some(true) => Ok(&self.qt),
            Some(false) => Ok(legacy),
            None => {
                // The logged-out legacy client can leave only an EVA_Window
                // (no Dblclk controls). Do not mistake it for a usable main.
                let api = &legacy.api;
                let login = api.handles(None).into_iter().any(|h| {
                    api.class_name(h) == "EVA_Window"
                        && matches!(api.title(h).as_deref(), Ok("카카오톡" | "KakaoTalk"))
                        && api.process(api.pid(h)).0 == "kakaotalk.exe"
                });
                Err(KaxError::blocked(if login {
                    "not_logged_in"
                } else {
                    "app_not_running"
                }))
            }
        }
    }

    fn run(&self, f: impl FnOnce(&dyn KakaoBackend) -> Result<Value>) -> Result<Value> {
        match self.selected() {
            Ok(driver) => f(driver),
            Err(KaxError::Blocked(reason)) => Ok(blocked_response(WIN32_SOURCE, &reason)),
            Err(e) => Err(e),
        }
    }
}

// Preserve validation errors even in a service session with no desktop.
macro_rules! route {
    ($($method:ident($($arg:ident:  $ty:ty),*) $(=> $validate:block)?;)*) => {$(
        fn $method(&self, $($arg: $ty),*) -> Result<Value> {
            $($validate)?
            self.run(|driver| driver.$method($($arg),*))
        }
    )*}
}

impl<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> KakaoBackend
    for WindowsDispatchBackend<A, C, O, U>
{
    fn build(&self, kind: &str) -> Result<Value> {
        if !matches!(kind, "send" | "read" | "control") {
            return Err(KaxError::validation("Unknown native bridge kind"));
        }
        match self.selected() {
            Err(KaxError::Blocked(reason)) => Err(KaxError::validation(reason)),
            driver => driver?.build(kind),
        }
    }
    fn windows(&self) -> Result<Value> {
        let mut result = self.run(|driver| driver.windows())?;
        if result.get("items").is_none() {
            result["items"] = json!([]);
        }
        Ok(result)
    }
    fn rooms(&self, query: &str, scroll: bool, limit: i64, folder: Option<&str>) -> Result<Value> {
        validate_win_text(validate_query_text(query, true)?)?;
        validate_integer(limit, "limit", 1, MAX_ROOM_SCROLL_LIMIT)?;
        if folder.is_some() {
            return self.folders();
        }
        if scroll {
            return match self.selected() {
                Ok(driver) => driver.rooms(query, scroll, limit, folder),
                Err(_) => Ok(blocked_response(OCR_SOURCE, "room_list_scroll_unsupported")),
            };
        }
        self.run(|driver| driver.rooms(query, scroll, limit, folder))
    }
    fn folders(&self) -> Result<Value> {
        match self.selected() {
            Ok(driver) => driver.folders(),
            Err(_) => Ok(blocked_response(OCR_SOURCE, "folder_unsupported")),
        }
    }
    fn members(&self, title: &str, limit: i64) -> Result<Value> {
        validate_win_text(validate_title(title)?)?;
        validate_integer(limit, "limit", 1, MAX_MEMBER_LIMIT)?;
        match self.selected() {
            Ok(driver) => driver.members(title, limit),
            Err(_) => Ok(blocked_response(WIN32_SOURCE, "member_list_unsupported")),
        }
    }
    route! {
        search_rooms(query: &str) => { validate_win_text(validate_query_text(query, true)?)?; };
        open_room(title: &str, require_self: bool) => { validate_win_text(validate_title(title)?)?; };
        close_room(title: &str) => { validate_win_text(validate_title(title)?)?; };
        read_messages(title: &str, limit: i64, offset: i64, snapshot: &str) => {
            win32_engine::validate_read_messages(title, limit, offset, snapshot)?;
        };
        read_attachment(title: &str, index: i64, snapshot: &str, path: Option<&str>, ocr: bool) => {
            win32_engine::validate_read_attachment(title, index, snapshot, path)?;
        };
        read_many(titles: &[String], limit: i64, open: bool, close: bool, workers: i64) => {
            win32_engine::validate_read_many(titles, limit, workers)?;
        };
        load_more(title: &str, pages: i64) => { win32_engine::validate_load_more(title, pages)?; };
        search_messages(title: &str, query: &str, limit: i64, pages: i64, sensitive: bool, app: bool, steps: i64, context: i64) => {
            win32_engine::validate_search_messages(title, query, limit, pages, steps, context)?;
        };
        close_search(title: &str) => { validate_win_text(validate_title(title)?)?; };
        send_message(title: &str, text: &str, id: &str, wait: f64, require_self: bool) => {
            validate_win_text(validate_title(title)?)?;
            validate_win_text(validate_send_text(text)?)?;
            validate_wait_seconds(wait)?;
            validate_operation_id(id)?;
        };
    }
    fn send_result(&self, id: &str, wait: f64) -> Result<Value> {
        validate_operation_id(id)?;
        validate_wait_seconds(wait)?;
        // Route by the journal's originating backend when available so terminal
        // records remain readable even if the client exits or both apps run.
        let path = self
            .qt
            .win
            .state_root
            .join(format!("{}.json", sha256_hex(id)));
        if let Ok(Some(Value::Object(record))) = load_private_json(&path) {
            let phase = record.get("phase").and_then(Value::as_str).unwrap_or("");
            let backend = record.get("backend").and_then(Value::as_str);
            if matches!(phase, "observed_in_ax" | "blocked") {
                return if backend == Some(UIA_SOURCE) {
                    self.qt.send_result(id, wait)
                } else {
                    self.qt.win.send_result(id, wait)
                };
            }
            if backend == Some(UIA_SOURCE) {
                return self.qt.send_result(id, wait);
            }
            if backend.is_some() {
                return self.qt.win.send_result(id, wait);
            }
        }
        match self.selected() {
            Ok(driver) => driver.send_result(id, wait),
            Err(KaxError::Blocked(reason))
                if matches!(reason.as_str(), "app_not_running" | "not_logged_in") =>
            {
                self.qt.win.send_result(id, wait)
            }
            Err(KaxError::Blocked(reason)) => Ok(blocked_response(WIN32_SOURCE, &reason)),
            Err(e) => Err(e),
        }
    }
}
