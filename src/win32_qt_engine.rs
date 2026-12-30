//! Qt Quick has a single HWND per window. UIA identifies QML controls,
//! while clipboard transcripts retain off-viewport rows and sender metadata.
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ax_core::{legacy_snapshot_id, KakaoBackend, SendDriver, SendEngine};
use crate::error::{KaxError, Result};
use crate::macos_ax_logic::MAX_ROOM_SCROLL_LIMIT;
use crate::state::sha256_hex;
use crate::validation::{validate_integer, validate_query_text, validate_title, validate_win_text};
use crate::win32_api::{
    until, until_bool, OcrBackend, Win32Api, VK_HOME, VK_PRIOR, VK_RETURN, WM_CLOSE,
};
use crate::win32_attachment::{photo_boxes, viewport_key};
use crate::win32_clipboard::{ClipboardBackend, ForegroundGuard};
use crate::win32_engine::{
    blocked_response, composer_text_normalized, is_self_alias, response, AppInfo, ChatInfo,
    WindowsAx, WindowsOperations, CLIPBOARD_SOURCE,
};
use crate::win32_image::Frame;
use crate::win32_rows::{blank_chat, transcript_rows};
use crate::win32_uia::*;

pub const UIA_SOURCE: &str = "windows_uia";

pub struct WindowsQtAx<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> {
    pub win: WindowsAx<A, C, O>,
    pub uia: Arc<U>,
    views: Mutex<HashSet<[u8; 32]>>,
}

fn answer(status: &str, extra: Value) -> Value {
    response(status, UIA_SOURCE, extra.as_object().unwrap().clone())
}
fn qt_class(cls: &str) -> bool {
    cls.starts_with("Qt6") && cls.contains("QWindow")
}
fn lock(n: &Node) -> bool {
    !n.offscreen
        && matches!(n.control, WINDOW | PANE | GROUP)
        && ["LockMode", "LockWindow", "LockScreen", "LockedWindow"]
            .iter()
            .any(|s| n.class.starts_with(s))
}
fn named(n: &Node, labels: &[&str]) -> bool {
    labels.iter().any(|s| n.name.eq_ignore_ascii_case(s))
}
fn single<'a>(nodes: &'a [Node], test: impl Fn(&Node) -> bool, reason: &str) -> Result<&'a Node> {
    let mut it = nodes.iter().filter(|n| test(n));
    let first = it.next().ok_or_else(|| KaxError::blocked(reason))?;
    if it.next().is_some() {
        return Err(KaxError::blocked(reason));
    }
    Ok(first)
}
fn composer(nodes: &[Node]) -> Result<&Node> {
    single(
        nodes,
        |n| n.is(EDIT, "TextObjectTextArea"),
        "composer_unavailable",
    )
}
fn send_button(nodes: &[Node]) -> Result<&Node> {
    single(
        nodes,
        |n| n.control == BUTTON && !n.offscreen && named(n, &["전송", "Send"]),
        "send_button_unavailable",
    )
}
fn self_chat(nodes: &[Node]) -> bool {
    let footer_top = nodes
        .iter()
        .find(|n| n.is(PANE, "ChatViewFooter") && !n.offscreen)
        .map(|n| n.rect.1);
    let Ok(profile) = single(
        nodes,
        |n| {
            n.is(BUTTON, "TalkProfile")
                && !n.offscreen
                && n.enabled
                && footer_top.is_none_or(|top| n.rect.3 <= top)
        },
        "self_chat_unverified",
    ) else {
        return false;
    };
    named(
        profile,
        &[
            "나와의 채팅, 채팅방 프로필",
            "Chat with Myself, Chatroom Profile",
            "Chat with Me, Chatroom Profile",
        ],
    )
}
fn field(n: &Node, main: bool) -> bool {
    n.is(EDIT, "TextField")
        && !n.offscreen
        && if main {
            named(
                n,
                &[
                    "채팅방, 참여자 검색",
                    "Search chatrooms, participants",
                    "Search chatrooms or participants",
                    "Search chats and participants",
                ],
            )
        } else {
            named(
                n,
                &[
                    "대화내용 검색",
                    "Search messages",
                    "Search chat",
                    "Search in chat",
                ],
            )
        }
}
fn search_value(nodes: &[Node], main: bool) -> Result<Option<String>> {
    if !nodes.iter().any(|n| field(n, main)) {
        return Ok(None);
    }
    single(nodes, |n| field(n, main), "search_query_changed")?
        .element
        .value()
        .map(Some)
}
fn close_bar(nodes: &[Node]) -> Result<()> {
    single(
        nodes,
        |n| {
            n.is(BUTTON, "GrayIconButton")
                && !n.offscreen
                && n.enabled
                && named(n, &["닫기", "Close"])
        },
        "search_close_not_observed",
    )?
    .element
    .invoke()
}
fn room_tab(n: &Node) -> bool {
    n.is(TAB_ITEM, "TabMenuButton") && named(n, &["채팅", "Chats", "Chat"]) && !n.offscreen
}
fn room_item(n: &Node) -> bool {
    n.is(LIST_ITEM, "ChatRoomItemDelegate") && !n.offscreen
}
fn room_parts(n: &Node) -> (&str, Option<&str>, bool) {
    let (name, rest) = n.name.split_once(", ").unwrap_or((&n.name, ""));
    let me =
        matches!(name, "나와의 채팅" | "Chat with Myself" | "Chat with Me") && !rest.is_empty();
    let (name, rest) = if me {
        rest.split_once(", ").unwrap_or((rest, ""))
    } else {
        (name, rest)
    };
    let preview = rest.rsplit_once(", ").map_or(rest, |p| p.0);
    (name, (!preview.is_empty()).then_some(preview), me)
}
fn room_output(nodes: &[Node], query: &str, filter: bool, limit: usize) -> Result<Value> {
    let search = search_value(nodes, true)?.unwrap_or_default();
    let needle = caseless::default_case_fold_str(query);
    let mut items = Vec::new();
    let mut total = 0;
    for n in nodes.iter().filter(|n| room_item(n)) {
        let (name, preview, me) = room_parts(n);
        let index = total;
        total += 1;
        if filter && !caseless::default_case_fold_str(name).contains(&needle) {
            continue;
        }
        if items.len() >= limit {
            continue;
        }
        // The display string has unescaped delimiters, so never claim exact text.
        items.push(json!({"name":name,"preview":preview,"rowIndex":index,"isSelf":me,
            "unread":n.name.split(", ").any(|p|p.starts_with("안 읽은 메시지 ")||p.starts_with("Unread messages ")),
            "textExact":false,"source":UIA_SOURCE}));
    }
    Ok(answer(
        "ok",
        json!({"query":query,"searchQuery":search,"textExact":false,"items":items,
        "total":items.len(),"totalExposed":total,"reportedRowCount":null,"scope":"currently_visible_room_list"}),
    ))
}

impl<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> WindowsQtAx<A, C, O, U> {
    pub fn new(api: Arc<A>, clipboard: Arc<C>, ocr: Arc<O>, uia: Arc<U>) -> Self {
        Self {
            win: WindowsAx::new(api, clipboard, ocr),
            uia,
            views: Mutex::new(HashSet::new()),
        }
    }

    pub(crate) fn candidates(&self) -> Result<Vec<AppInfo>> {
        let api = &self.win.api;
        let mut apps = Vec::new();
        for hwnd in api.handles(None) {
            if !qt_class(&api.class_name(hwnd))
                || !matches!(api.title(hwnd)?.as_str(), "카카오톡" | "KakaoTalk")
            {
                continue;
            }
            let pid = api.pid(hwnd);
            let (exe, created) = api.process(pid);
            if exe != "kakaotalkui.exe" {
                continue;
            }
            let root = self.uia.root(hwnd)?;
            let online = root.is(WINDOW, "MainWindow");
            let locked = lock(&root);
            if online || locked || root.is(WINDOW, "LoginWindow") {
                apps.push(AppInfo {
                    hwnd,
                    pid,
                    created,
                    online: online.then_some(hwnd),
                    locked,
                });
            }
        }
        Ok(apps)
    }
    pub(crate) fn ready_candidate(&self, app: &mut AppInfo) -> Result<()> {
        // A lock screen can replace the main pane without replacing its HWND.
        if app.online.is_some() {
            app.locked |= self.uia.descendants(app.hwnd)?.iter().any(lock);
        }
        Ok(())
    }

    fn app(&self) -> Result<AppInfo> {
        let apps = self.candidates()?;
        let primary: Vec<_> = apps
            .iter()
            .filter(|a| a.online.is_some() || a.locked)
            .cloned()
            .collect();
        let mut chosen = if primary.is_empty() { apps } else { primary };
        if chosen.len() > 1 {
            return Err(KaxError::blocked("app_window_ambiguous"));
        }
        chosen
            .pop()
            .ok_or_else(|| KaxError::blocked("app_not_running"))
    }
    fn chats(&self, app: &AppInfo) -> Result<Vec<ChatInfo>> {
        self.chats_with_unverified(app).map(|(chats, _)| chats)
    }

    fn chats_with_unverified(&self, app: &AppInfo) -> Result<(Vec<ChatInfo>, HashSet<String>)> {
        if app.locked {
            return Err(KaxError::blocked("lock_mode_active"));
        }
        if app.online.is_none() {
            return Err(KaxError::blocked("not_logged_in"));
        }
        let api = &self.win.api;
        let mut chats = Vec::new();
        let mut unverified_titles = HashSet::new();
        for h in api.handles(None) {
            if h == app.hwnd
                || api.pid(h) != app.pid
                || !(api.is_window_visible(h) || api.is_iconic(h))
            {
                continue;
            }
            let owner = api.get_owner(h);
            let cls = api.class_name(h);
            if matches!(cls.as_str(), "tooltips_class32" | "SysShadow") {
                continue;
            }
            if qt_class(&cls) {
                if owner == app.hwnd
                    && api.title(h)? == "KakaoTalkUI"
                    && api.no_activate(h)
                    && api
                        .handles(Some(h))
                        .iter()
                        .any(|&c| api.class_name(c) == "Chrome_WidgetWin_0")
                {
                    continue;
                }
                let root = self.uia.root(h)?;
                if root.is(WINDOW, "ToolTipWindow") && api.no_activate(h) {
                    continue;
                }
                if lock(&root) {
                    return Err(KaxError::blocked("lock_mode_active"));
                }
                if root.control == WINDOW && root.class.contains("ChatWindow_QMLTYPE_") {
                    if !api.is_window_enabled(h) {
                        return Err(KaxError::blocked("modal_dialog_present"));
                    }
                    let name = api.title(h)?;
                    if !name.is_empty() && name == root.name {
                        chats.push(ChatInfo {
                            hwnd: h,
                            name,
                            pid: app.pid,
                            created: app.created,
                            composer: h,
                            history: h,
                            search: None,
                        });
                        continue;
                    }
                    return Err(KaxError::blocked("target_room_window_changed"));
                }
                if root.is(WINDOW, "TalkMsgBox") || root.is(WINDOW, "Win32MigrationWindow") {
                    return Err(KaxError::blocked("modal_dialog_present"));
                }
                let title = api.title(h)?;
                if !title.is_empty() {
                    unverified_titles.insert(title);
                }
            }
            if owner != 0 || cls == "#32770" || !api.is_window_enabled(h) {
                return Err(KaxError::blocked("modal_dialog_present"));
            }
        }
        if !api.is_window_enabled(app.hwnd) {
            return Err(KaxError::blocked("modal_dialog_present"));
        }
        let main = self.uia.descendants(app.hwnd)?;
        if main.iter().any(lock) {
            return Err(KaxError::blocked("lock_mode_active"));
        }
        if main.iter().any(|n| {
            !n.offscreen && (n.is(WINDOW, "TalkMsgBox") || n.is(WINDOW, "Win32MigrationWindow"))
        }) {
            return Err(KaxError::blocked("modal_dialog_present"));
        }
        Ok((chats, unverified_titles))
    }
    fn exact(&self, name: &str) -> Result<Option<ChatInfo>> {
        let (chats, unverified) = self.chats_with_unverified(&self.app()?)?;
        if unverified.contains(name) {
            return Err(KaxError::blocked("target_room_window_ambiguous"));
        }
        let mut it = chats.into_iter().filter(|c| c.name == name);
        let first = it.next();
        if it.next().is_some() {
            return Err(KaxError::blocked("target_room_window_ambiguous"));
        }
        Ok(first)
    }
    fn check(&self, chat: &ChatInfo) -> Result<()> {
        if self.current(&chat.name)?.identity() != chat.identity() {
            return Err(KaxError::blocked("target_room_window_changed"));
        }
        Ok(())
    }
    fn wait_tree(
        &self,
        h: usize,
        predicate: impl Fn(&[Node]) -> bool,
        reason: &str,
    ) -> Result<Vec<Node>> {
        until(
            || self.uia.descendants(h).ok().filter(|t| predicate(t)),
            1.2,
            0.05,
        )
        .ok_or_else(|| KaxError::blocked(reason))
    }
    fn room_tree(&self, h: usize, g: &ForegroundGuard<'_, A>) -> Result<Vec<Node>> {
        let nodes = self.uia.descendants(h)?;
        let tab = single(&nodes, room_tab, "room_tab_unavailable")?;
        if !tab.element.toggled()? {
            g.check()?;
            tab.element.invoke()?;
        }
        self.wait_tree(
            h,
            |t| {
                t.iter()
                    .any(|n| room_tab(n) && n.element.toggled().unwrap_or(false))
                    && t.iter().any(|n| n.is(LIST, "ChatRoomList") && !n.offscreen)
            },
            "room_list_not_visible",
        )
    }
    fn room_query(
        &self,
        h: usize,
        query: Option<&str>,
        g: &ForegroundGuard<'_, A>,
    ) -> Result<Vec<Node>> {
        let mut nodes = self.uia.descendants(h)?;
        g.check()?;
        if let Some(q) = query {
            if search_value(&nodes, true)?.is_none() {
                single(
                    &nodes,
                    |n| {
                        n.control == BUTTON
                            && !n.offscreen
                            && named(
                                n,
                                &[
                                    "통합검색 Ctrl+F",
                                    "Search Ctrl+F",
                                    "Integrated Search Ctrl+F",
                                    "Global Search Ctrl+F",
                                ],
                            )
                    },
                    "room_search_unavailable",
                )?
                .element
                .invoke()?;
                nodes = self.wait_tree(
                    h,
                    |t| t.iter().any(|n| field(n, true)),
                    "room_search_unavailable",
                )?;
            }
            let edit = single(&nodes, |n| field(n, true), "room_search_unavailable")?;
            g.check()?;
            edit.element.set_value(q)?;
            // QML filters the list on a debounce after the edit changes.
            std::thread::sleep(Duration::from_millis(450));
        } else if search_value(&nodes, true)?.is_some() {
            close_bar(&nodes)?;
        }
        g.check()?;
        self.wait_tree(
            h,
            |t| {
                search_value(t, true).is_ok_and(|s| s.as_deref() == query)
                    && t.iter().any(|n| n.is(LIST, "ChatRoomList") && !n.offscreen)
            },
            "search_query_changed",
        )
    }

    fn open(&self, name: &str, require_self: bool) -> Result<Value> {
        let app = self.app()?;
        let (chats, unverified) = self.chats_with_unverified(&app)?;
        if unverified.contains(name) {
            return Err(KaxError::blocked("target_room_window_ambiguous"));
        }
        let alias = require_self && is_self_alias(name);
        let mut matches = Vec::new();
        for c in &chats {
            if c.name == name || (alias && self_chat(&self.uia.descendants(c.hwnd)?)) {
                matches.push(c)
            }
        }
        if matches.len() > 1 {
            return Err(KaxError::blocked("target_room_window_ambiguous"));
        }
        if let Some(c) = matches.first() {
            if require_self && !self_chat(&self.uia.descendants(c.hwnd)?) {
                return Err(KaxError::blocked("self_chat_unverified"));
            }
            let mut v = answer("ok", json!({"windowTitle":c.name,"alreadyOpen":true}));
            if require_self {
                v["isSelf"] = json!(true)
            }
            return Ok(v);
        }
        let h = app.hwnd;
        let api = self.win.api.as_ref();
        ForegroundGuard::with_activated(api, h, |g| {
            let prior = search_value(&self.room_tree(h, g)?, true)?;
            let target = (!alias).then_some(name);
            let mut result = (|| {
                let list = self.room_query(h, target, g)?;
                let find = |nodes: &[Node]| -> Result<Rect> {
                    let mut rows = nodes.iter().filter(|n| {
                        room_item(n) && {
                            let (title, _, me) = room_parts(n);
                            (!require_self || me) && (alias || title == name)
                        }
                    });
                    let n = rows
                        .next()
                        .ok_or_else(|| KaxError::blocked("room_not_in_exposed_list"))?;
                    if rows.next().is_some() {
                        return Err(KaxError::blocked("target_room_ambiguous"));
                    }
                    if !n.enabled {
                        return Err(KaxError::blocked("room_list_changed"));
                    }
                    Ok(n.rect)
                };
                let (l, t, r, b) = find(&list)?;
                self.chats(&app)?;
                let verified = self.uia.descendants(h)?;
                if find(&verified)? != (l, t, r, b)
                    || search_value(&verified, true)?.as_deref() != target
                    || r <= l
                    || b <= t
                {
                    return Err(KaxError::blocked("room_list_changed"));
                }
                let (x, y) = api.point(h, l + (r - l) / 2, t + (b - t) / 2, false)?;
                g.double_click(h, x, y)?;
                let opened = until(
                    || {
                        let new: Vec<_> = self
                            .chats(&app)
                            .ok()?
                            .into_iter()
                            .filter(|c| !chats.iter().any(|old| old.hwnd == c.hwnd))
                            .collect();
                        (new.len() == 1).then(|| new.into_iter().next().unwrap())
                    },
                    1.6,
                    0.05,
                )
                .ok_or_else(|| KaxError::blocked("room_open_not_observed"))?;
                g.check()?;
                if !alias && opened.name != name {
                    let _ = self.close_bound(&opened);
                    return Err(KaxError::blocked("target_room_title_mismatch"));
                }
                if require_self && !self_chat(&self.uia.descendants(opened.hwnd)?) {
                    let _ = self.close_bound(&opened);
                    return Err(KaxError::blocked("self_chat_unverified"));
                }
                self.check(&opened)?;
                if api.get_foreground_window() == opened.hwnd {
                    api.activate_foreground(h, Some(&mut g.allowed_ticks), 0.5);
                }
                let mut out = answer(
                    "ok",
                    json!({"windowTitle":opened.name,"alreadyOpen":false,"roomSearchUsed":target.is_some(),"roomSearchRestored":true}),
                );
                if require_self {
                    out["isSelf"] = json!(true)
                }
                Ok(out)
            })();
            if prior.as_deref() != target {
                let restored = (|| -> Result<bool> {
                    g.check()?;
                    let actual = search_value(&self.uia.descendants(h)?, true)?;
                    if actual.as_deref() == target {
                        self.room_query(h, prior.as_deref(), g)?;
                        Ok(true)
                    } else {
                        Ok(actual == prior)
                    }
                })()
                .unwrap_or(false);
                if let Ok(ref mut out) = result {
                    out["roomSearchRestored"] = json!(restored);
                }
            }
            result
        })
    }
    // Stay in the history gutter, away from links, bubbles and the
    // "View past chats" button (a cloud subscription popover).
    fn history(&self, h: usize, nodes: &[Node]) -> Result<Rect> {
        let footer = single(
            nodes,
            |n| n.is(PANE, "ChatViewFooter") && !n.offscreen,
            "history_unavailable",
        )?;
        let (l, _, r, _) = footer.rect;
        let b = footer.rect.1;
        let top = nodes
            .iter()
            .filter(|n| n.is(BUTTON, "TalkProfile") || field(n, false))
            .map(|n| n.rect.3)
            .max()
            .ok_or_else(|| KaxError::blocked("history_unavailable"))?;
        let t = top + (self.win.api.get_dpi_for_window(h) as i32 * 20 / 96);
        if r - l < 60 || b - t < 48 {
            return Err(KaxError::blocked("history_unavailable"));
        }
        Ok((l, t, r, b))
    }
    fn gutter(&self, h: usize, nodes: &[Node], g: &mut ForegroundGuard<'_, A>) -> Result<()> {
        let (l, t, _, b) = self.history(h, nodes)?;
        let x = l + (14 * self.win.api.get_dpi_for_window(h) as i32 / 96).max(12);
        let y = [2, 3, 1]
            .into_iter()
            .map(|i| t + (b - t) * i / 4)
            .find(|y| {
                !nodes.iter().any(|n| {
                    let (left, top, right, bottom) = n.rect;
                    !n.offscreen
                        && matches!(n.control, BUTTON | EDIT)
                        && left <= x
                        && x < right
                        && top <= *y
                        && *y < bottom
                })
            })
            .ok_or_else(|| KaxError::blocked("history_unavailable"))?;
        let (x, y) = self.win.api.point(h, x, y, false)?;
        g.click(h, x, y)?;
        g.focus(h)
    }
    fn frame(&self, h: usize, nodes: &[Node]) -> Result<Frame> {
        let (l, t, r, b) = self.history(h, nodes)?;
        let (x, y, _, _) = self.win.api.rect(h, false)?;
        let frame = self.win.api.capture(h)?;
        if l < x || t < y || r - x > frame.width as i32 || b - y > frame.height as i32 {
            return Err(KaxError::blocked("capture_geometry_invalid"));
        }
        frame.crop(
            (l - x) as usize,
            (t - y) as usize,
            (r - x) as usize,
            (b - y) as usize,
        )
    }
    // GetLastInputInfo can cross a coarse system tick during a SendInput
    // batch. Start just after a tick, then recheck input and focus in keys().
    // Never accept a range of timestamps as our own input.
    fn align_keys(&self) {
        let start = self.win.api.tick();
        until_bool(|| self.win.api.tick() != start, 0.02, 0.001);
    }

    fn copy(&self, chat: &ChatInfo, g: &mut ForegroundGuard<'_, A>) -> Result<String> {
        let h = chat.hwnd;
        self.check(chat)?;
        let nodes = self.uia.descendants(h)?;
        self.gutter(h, &nodes, g)?;
        if composer(&nodes)?.element.focused()?
            || nodes
                .iter()
                .any(|n| field(n, false) && n.element.focused().unwrap_or(true))
        {
            return Err(KaxError::blocked("history_focus_not_observed"));
        }
        let result = self.win.clipboard.copy_chat(
            chat.pid,
            // One SendInput batch keeps both shortcuts on the same focused HWND.
            &mut |guard| {
                self.align_keys();
                guard.keys(h, &[65, 67], true)
            },
            g,
            // Do not call the Qt UIA provider while holding the clipboard open.
            &mut || {
                let api = &self.win.api;
                if api.pid(h) != chat.pid
                    || api.title(h)? != chat.name
                    || api.process(chat.pid) != ("kakaotalkui.exe".into(), chat.created)
                {
                    return Err(KaxError::blocked("target_room_window_changed"));
                }
                Ok(())
            },
        );
        g.check()?;
        self.check(chat)?;
        let now = self.uia.descendants(h)?;
        self.gutter(h, &now, g)?;
        match result {
            Err(KaxError::Blocked(r))
                if r == "clipboard_copy_not_observed"
                    && !now.iter().any(|n| n.is(TEXT, "CommonChatItemDelegate"))
                    && blank_chat(&self.frame(h, &now)?) =>
            {
                self.check(chat)?;
                Ok(String::new())
            }
            other => other,
        }
    }

    fn search_step(
        &self,
        chat: &ChatInfo,
        g: &mut ForegroundGuard<'_, A>,
        action: &str,
        query: &str,
    ) -> Result<Value> {
        let h = chat.hwnd;
        let mut nodes = self.uia.descendants(h)?;
        let previous = |n: &Node| {
            n.is(BUTTON, "GrayIconButton")
                && !n.offscreen
                && named(n, &["위로", "Up", "Previous", "Previous result"])
        };
        let first = action == "search_query";
        let before = if first {
            self.views.lock().unwrap().clear();
            if search_value(&nodes, false)?.is_none() {
                let search = single(
                    &nodes,
                    |n| n.is(BUTTON, "IconButton") && n.enabled && named(n, &["검색", "Search"]),
                    "message_search_bar_unavailable",
                )?;
                g.check()?;
                search.element.invoke()?;
                nodes = self.wait_tree(
                    h,
                    |t| t.iter().any(|n| field(n, false)),
                    "message_search_bar_unavailable",
                )?;
            }
            if !composer(&nodes)?.element.value()?.is_empty() || send_button(&nodes)?.enabled {
                return Err(KaxError::blocked("existing_draft_preserved"));
            }
            let edit = single(
                &nodes,
                |n| field(n, false),
                "message_search_bar_unavailable",
            )?;
            g.check()?;
            edit.element.set_value(query)?;
            edit.element.focus()?;
            self.align_keys();
            let current_nodes = self.uia.descendants(h)?;
            if !composer(&current_nodes)?.element.value()?.is_empty()
                || send_button(&current_nodes)?.enabled
            {
                return Err(KaxError::blocked("existing_draft_preserved"));
            }
            let current_edit = single(
                &current_nodes,
                |n| field(n, false),
                "search_query_changed",
            )?;
            if current_edit.element.value()? != query
                || !current_edit.element.focused()?
                || composer(&current_nodes)?.element.focused()?
            {
                return Err(KaxError::blocked("search_query_changed"));
            }
            g.keys(h, &[VK_RETURN], false)?;
            None
        } else {
            if search_value(&nodes, false)?.as_deref() != Some(query) {
                return Err(KaxError::blocked("search_query_changed"));
            }
            let up = single(&nodes, previous, "search_navigation_unavailable")?;
            if !up.enabled {
                return Ok(answer(
                    "ok",
                    json!({"searchOutcome":"navigation_exhausted","searchVerified":true}),
                ));
            }
            let before = viewport_key(&self.frame(h, &nodes)?)?;
            g.check()?;
            up.element.invoke()?;
            Some(before)
        };
        std::thread::sleep(Duration::from_millis(300));
        let now = self.uia.descendants(h)?;
        g.check()?;
        if search_value(&now, false)?.as_deref() != Some(query) {
            return Err(KaxError::blocked("search_query_changed"));
        }
        let Some(up) = now.iter().find(|n| previous(n)) else {
            return Ok(answer(
                "partial",
                json!({"windowTitle":chat.name,"reason":"search_result_not_observed","searchVerified":false}),
            ));
        };
        let key = viewport_key(&self.frame(h, &now)?)?;
        if before == Some(key) || !self.views.lock().unwrap().insert(key) {
            return Ok(answer(
                "ok",
                json!({"windowTitle":chat.name,"searchOutcome":"navigation_exhausted","searchVerified":true,"searchState":{"previousEnabled":false}}),
            ));
        }
        Ok(answer(
            "ok",
            json!({"windowTitle":chat.name,"searchVerified":true,"searchState":{"previousEnabled":up.enabled}}),
        ))
    }
}

impl<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> WindowsOperations
    for WindowsQtAx<A, C, O, U>
{
    type Api = A;
    type Clipboard = C;
    type Ocr = O;
    const SOURCE: &'static str = UIA_SOURCE;
    fn win(&self) -> &WindowsAx<A, C, O> {
        &self.win
    }
    fn current(&self, name: &str) -> Result<ChatInfo> {
        self.exact(name)?
            .ok_or_else(|| KaxError::blocked("target_room_window_not_open"))
    }
    fn close_bound(&self, chat: &ChatInfo) -> Result<()> {
        let api = &self.win.api;
        let tick = api.idle(400)?;
        self.check(chat)?;
        let nodes = self.uia.descendants(chat.hwnd)?;
        if !composer(&nodes)?.element.value()?.is_empty() || send_button(&nodes)?.enabled {
            return Err(KaxError::blocked("existing_draft_preserved"));
        }
        if api.last_input()? != tick {
            return Err(KaxError::blocked("user_input_active"));
        }
        api.post(chat.hwnd, WM_CLOSE, 0, 0)?;
        if !until_bool(
            || !api.is_window(chat.hwnd) || !api.is_window_visible(chat.hwnd),
            1.,
            0.025,
        ) {
            return Err(KaxError::blocked("room_close_not_observed"));
        }
        Ok(())
    }
    fn step(&self, action: &str, title: &str, query: &str) -> Result<Value> {
        self.win.run_desktop(UIA_SOURCE, || {
            let chat = self.current(title)?;
            let h = chat.hwnd;
            ForegroundGuard::with_activated(self.win.api.as_ref(), h, |g| {
                self.check(&chat)?;
                if action == "load_older" {
                    self.gutter(h, &self.uia.descendants(h)?, g)?;
                    self.align_keys();
                    g.keys(h, &[VK_HOME, VK_PRIOR], false)?;
                    g.check()?;
                    self.win.api.wheel(h, 360)?;
                    std::thread::sleep(Duration::from_millis(300));
                    g.check()?;
                    return Ok(answer(
                        "ok",
                        json!({"windowTitle":title,"scrollRequested":true}),
                    ));
                }
                self.search_step(&chat, g, action, query)
            })
        })
    }
    fn copy_snapshot(
        &self,
        chat: &ChatInfo,
        guard: Option<&mut ForegroundGuard<'_, A>>,
    ) -> Result<(String, Vec<Value>, f64)> {
        let start = Instant::now();
        let text = if let Some(g) = guard {
            self.copy(chat, g)?
        } else {
            ForegroundGuard::with_activated(self.win.api.as_ref(), chat.hwnd, |g| {
                self.copy(chat, g)
            })?
        };
        let id = legacy_snapshot_id(&json!([chat.name, chat.identity(), text]));
        Ok((
            id,
            transcript_rows(&text),
            start.elapsed().as_secs_f64() * 1000.,
        ))
    }
    fn locate(
        &self,
        chat: &ChatInfo,
        g: &mut ForegroundGuard<'_, A>,
        rows: &[Value],
        index: usize,
    ) -> Result<(Frame, bool)> {
        // A virtualized delegate index is not a transcript index. Require
        // unique marker evidence in both views and exactly one rendered box.
        let err = || KaxError::blocked("attachment_position_not_verified");
        let marker = rows[index]["text"].as_str().ok_or_else(err)?;
        if rows.iter().filter(|r| r["text"] == marker).count() != 1 {
            return Err(err());
        }
        let nodes = self.uia.descendants(chat.hwnd)?;
        let item = single(
            &nodes,
            |n| {
                n.is(TEXT, "CommonChatItemDelegate")
                    && !n.offscreen
                    && n.name.split(", ").any(|p| p == marker)
            },
            "attachment_position_not_verified",
        )?;
        let (left, top, _, bottom) = self.history(chat.hwnd, &nodes)?;
        if item.rect.1 < top || item.rect.3 > bottom {
            return Err(err());
        }
        g.check()?;
        let frame = self.frame(chat.hwnd, &nodes)?;
        let boxes = photo_boxes(&frame, self.win.api.get_dpi_for_window(chat.hwnd));
        let mut found = boxes.iter().filter(|(x, y, r, b)| {
            *x as i32 + left >= item.rect.0
                && *r as i32 + left <= item.rect.2
                && *y as i32 + top >= item.rect.1
                && *b as i32 + top <= item.rect.3
        });
        let &(x, y, r, b) = found.next().ok_or_else(err)?;
        if found.next().is_some() {
            return Err(err());
        }
        Ok((frame.crop(x, y, r, b)?, true))
    }
}

impl<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> KakaoBackend
    for WindowsQtAx<A, C, O, U>
{
    fn build(&self, kind: &str) -> Result<Value> {
        if !matches!(kind, "send" | "control" | "read") {
            return Err(KaxError::validation("Unknown native bridge kind"));
        }
        let start = Instant::now();
        let _dpi = self.win.api.dpi_aware();
        self.app().map_err(|e| KaxError::validation(e.message()))?;
        Ok(json!({"status":"built","kind":kind,"elapsedMs":start.elapsed().as_secs_f64()*1000.}))
    }
    fn windows(&self) -> Result<Value> {
        let mut out = self.win.run_desktop(UIA_SOURCE, || {
            let app = self.app()?;
            let (chats, unverified) = self.chats_with_unverified(&app)?;
            let items: Vec<_> = chats
                .iter()
                .map(|c| {
                    json!({"windowTitle":c.name,"minimized":self.win.api.is_iconic(c.hwnd),
                "readable":!unverified.contains(&c.name) && chats.iter().filter(|other|other.name==c.name).count()==1})
                })
                .collect();
            Ok(answer("ok", json!({"processId":app.pid,"items":items})))
        })?;
        if out.get("items").is_none() {
            out["items"] = json!([])
        }
        Ok(out)
    }
    fn folders(&self) -> Result<Value> {
        Ok(blocked_response(UIA_SOURCE, "folder_unsupported"))
    }
    fn members(&self, name: &str, limit: i64) -> Result<Value> {
        let mut result = self.win.members(name, limit)?;
        result["source"] = json!(UIA_SOURCE);
        Ok(result)
    }
    fn rooms(&self, query: &str, scroll: bool, limit: i64, folder: Option<&str>) -> Result<Value> {
        validate_win_text(validate_query_text(query, true)?)?;
        validate_integer(limit, "limit", 1, MAX_ROOM_SCROLL_LIMIT)?;
        if folder.is_some() {
            return self.folders();
        }
        if scroll {
            return Ok(blocked_response(UIA_SOURCE, "room_list_scroll_unsupported"));
        }
        self.win.run_desktop(UIA_SOURCE, || {
            let app = self.app()?;
            self.chats(&app)?;
            ForegroundGuard::with_activated(self.win.api.as_ref(), app.hwnd, |g| {
                room_output(&self.room_tree(app.hwnd, g)?, query, true, limit as usize)
            })
        })
    }
    fn search_rooms(&self, query: &str) -> Result<Value> {
        validate_win_text(validate_query_text(query, true)?)?;
        self.win.run_desktop(UIA_SOURCE, || {
            let app = self.app()?;
            self.chats(&app)?;
            ForegroundGuard::with_activated(self.win.api.as_ref(), app.hwnd, |g| {
                self.room_tree(app.hwnd, g)?;
                room_output(
                    &self.room_query(app.hwnd, (!query.is_empty()).then_some(query), g)?,
                    query,
                    false,
                    usize::MAX,
                )
            })
        })
    }
    fn open_room(&self, name: &str, require_self: bool) -> Result<Value> {
        validate_win_text(validate_title(name)?)?;
        self.win
            .run_desktop(UIA_SOURCE, || self.open(name, require_self))
    }
    fn close_room(&self, name: &str) -> Result<Value> {
        validate_win_text(validate_title(name)?)?;
        self.win.run_desktop(UIA_SOURCE, || {
            let chat = self.exact(name)?;
            if let Some(c) = &chat {
                self.close_bound(c)?
            }
            Ok(answer(
                "ok",
                json!({"windowTitle":name,"alreadyClosed":chat.is_none()}),
            ))
        })
    }
    fn close_search(&self, name: &str) -> Result<Value> {
        validate_win_text(validate_title(name)?)?;
        self.win.run_desktop(UIA_SOURCE, || {
            let h = self.current(name)?.hwnd;
            ForegroundGuard::with_activated(self.win.api.as_ref(), h, |g| {
                let nodes = self.uia.descendants(h)?;
                let closed = search_value(&nodes, false)?.is_none();
                if !closed {
                    let draft = composer(&nodes)?.element.value()?;
                    g.check()?;
                    close_bar(&nodes)?;
                    let after = self.wait_tree(
                        h,
                        |t| !t.iter().any(|n| field(n, false)),
                        "search_close_not_observed",
                    )?;
                    if composer(&after)?.element.value()? != draft {
                        return Err(KaxError::blocked("composer_changed"));
                    }
                }
                Ok(answer(
                    "ok",
                    json!({"windowTitle":name,"alreadyClosed":closed}),
                ))
            })
        })
    }
    fn read_messages(
        &self,
        window_title: &str,
        limit: i64,
        offset: i64,
        snapshot_id: &str,
    ) -> Result<Value> {
        self.windows_read_messages(window_title, limit, offset, snapshot_id)
    }

    fn read_many(
        &self,
        window_titles: &[String],
        limit: i64,
        open_if_needed: bool,
        close_after: bool,
        max_workers: i64,
    ) -> Result<Value> {
        self.windows_read_many(
            window_titles,
            limit,
            open_if_needed,
            close_after,
            max_workers,
        )
    }

    fn load_more(&self, window_title: &str, pages: i64) -> Result<Value> {
        self.windows_load_more(window_title, pages)
    }

    fn search_messages(
        &self,
        window_title: &str,
        query: &str,
        limit: i64,
        load_pages: i64,
        case_sensitive: bool,
        use_app_search: bool,
        max_steps: i64,
        context_rows: i64,
    ) -> Result<Value> {
        self.windows_search_messages(
            window_title,
            query,
            limit,
            load_pages,
            case_sensitive,
            use_app_search,
            max_steps,
            context_rows,
        )
    }

    fn read_attachment(
        &self,
        window_title: &str,
        row_index: i64,
        snapshot_id: &str,
        output_path: Option<&str>,
        ocr: bool,
    ) -> Result<Value> {
        self.windows_read_attachment(window_title, row_index, snapshot_id, output_path, ocr)
    }

    fn send_message(
        &self,
        title: &str,
        text: &str,
        id: &str,
        wait: f64,
        require_self: bool,
    ) -> Result<Value> {
        validate_win_text(validate_title(title)?)?;
        validate_win_text(text)?;
        self.win.run_desktop(UIA_SOURCE, || {
            SendEngine::new(self).send(title, text, id, wait, require_self)
        })
    }
    fn send_result(&self, id: &str, wait: f64) -> Result<Value> {
        self.win
            .run_desktop(UIA_SOURCE, || SendEngine::new(self).result(id, wait))
    }
}

impl<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> WindowsQtAx<A, C, O, U> {
    fn bound(&self, record: &Map<String, Value>) -> Result<ChatInfo> {
        let title = record
            .get("windowTitle")
            .and_then(Value::as_str)
            .ok_or_else(|| KaxError::blocked("target_room_window_changed"))?;
        let chat = self.current(title)?;
        if record.get("windowIdentity") != Some(&json!(chat.identity())) {
            return Err(KaxError::blocked("target_room_window_changed"));
        }
        if record.get("requireSelf") == Some(&Value::Bool(true))
            && !self_chat(&self.uia.descendants(chat.hwnd)?)
        {
            return Err(KaxError::blocked("self_chat_unverified"));
        }
        Ok(chat)
    }
}

impl<A: Win32Api, C: ClipboardBackend<A>, O: OcrBackend, U: UiaApi> SendDriver
    for WindowsQtAx<A, C, O, U>
{
    fn source(&self) -> &'static str {
        UIA_SOURCE
    }
    fn confirmation_source(&self) -> &'static str {
        CLIPBOARD_SOURCE
    }
    fn unknown_reason(&self) -> &'static str {
        "windows_confirmation_not_established"
    }
    fn ui_root(&self) -> &Path {
        &self.win.ui_root
    }
    fn state_root(&self) -> &Path {
        &self.win.state_root
    }
    fn text_hash(&self, text: &str) -> String {
        sha256_hex(&composer_text_normalized(text))
    }
    fn body_hashes(&self, read: &Value) -> Vec<String> {
        read["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["kind"] == "text")
            .filter_map(|r| r["text"].as_str())
            .map(|s| self.text_hash(s))
            .collect()
    }
    fn prepare(&self, title: &str, require_self: bool) -> Result<(Value, Map<String, Value>)> {
        let result = (|| {
            let chat = self.current(title)?;
            let nodes = self.uia.descendants(chat.hwnd)?;
            if require_self && !self_chat(&nodes) {
                return Err(KaxError::blocked("self_chat_unverified"));
            }
            if !composer(&nodes)?.element.value()?.is_empty() || send_button(&nodes)?.enabled {
                return Err(KaxError::blocked("existing_draft_preserved"));
            }
            let mut target = Map::new();
            target.insert("windowIdentity".into(), json!(chat.identity()));
            target.insert("requireSelf".into(), json!(require_self));
            target.insert("backend".into(), json!(UIA_SOURCE));
            Ok((answer("ok", json!({"windowTitle":title})), target))
        })();
        match result {
            Err(KaxError::Blocked(reason)) => {
                Ok((blocked_response(UIA_SOURCE, &reason), Map::new()))
            }
            other => other,
        }
    }
    fn dispatch(&self, record: &Map<String, Value>, text: &str) -> Result<Value> {
        let mut attempted = false;
        let result = (|| {
            let chat = self.bound(record)?;
            let h = chat.hwnd;
            ForegroundGuard::with_activated(self.win.api.as_ref(), h, |g| {
                self.bound(record)?;
                let nodes = self.uia.descendants(h)?;
                let edit = composer(&nodes)?;
                if !edit.enabled
                    || !edit.element.value()?.is_empty()
                    || send_button(&nodes)?.enabled
                {
                    return Err(KaxError::blocked("existing_draft_preserved"));
                }
                let exact = || {
                    Ok::<_, KaxError>(
                        composer_text_normalized(&edit.element.value()?)
                            == composer_text_normalized(text),
                    )
                };
                g.check()?;
                let dispatch = (|| {
                    edit.element.set_value(text)?;
                    if !exact()? {
                        return Err(KaxError::blocked("composer_text_not_exact"));
                    }
                    self.wait_tree(
                        h,
                        |t| send_button(t).is_ok_and(|b| b.enabled),
                        "send_button_not_enabled",
                    )?;
                    self.bound(record)?;
                    let current = self.uia.descendants(h)?;
                    let send = send_button(&current)?;
                    if !send.enabled {
                        return Err(KaxError::blocked("send_button_not_enabled"));
                    }
                    if composer_text_normalized(&composer(&current)?.element.value()?)
                        != composer_text_normalized(text)
                    {
                        return Err(KaxError::blocked("composer_text_not_exact"));
                    }
                    g.check()?;
                    if self.win.api.get_foreground_window() != h {
                        return Err(KaxError::blocked("foreground_changed"));
                    }
                    attempted = true;
                    send.element.invoke()
                })();
                if !attempted
                    && self.bound(record).is_ok()
                    && exact().unwrap_or(false)
                    && g.check().is_ok()
                {
                    let _ = edit.element.set_value("");
                }
                dispatch
            })
        })();
        match result {
            Ok(()) => Ok(answer(
                "dispatch_requested",
                json!({"dispatchAttempted":true}),
            )),
            Err(KaxError::Blocked(r)) => Ok(answer(
                if attempted {
                    "dispatch_result_unknown"
                } else {
                    "blocked"
                },
                json!({"reason":r,"dispatchAttempted":attempted}),
            )),
            Err(e) => Err(e),
        }
    }
    fn read_for_confirmation(&self, record: &Map<String, Value>) -> Result<Value> {
        let chat = self.bound(record)?;
        let result = self.read_messages(&chat.name, 500, 0, "")?;
        self.bound(record)?;
        Ok(result)
    }
    fn inspect_for_confirmation(&self, record: &Map<String, Value>) -> Result<Value> {
        let nodes = self.uia.descendants(self.bound(record)?.hwnd)?;
        let empty = composer(&nodes)?.element.value()?.is_empty() && !send_button(&nodes)?.enabled;
        Ok(answer(if empty { "ready" } else { "blocked" }, json!({})))
    }
}
