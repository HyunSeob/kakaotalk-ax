//! Opening a 1:1 chat with a friend from the macOS Friends list (`open_friend_chat`).
//!
//! The flow is written once against [`FriendChatUi`] so the live AX driver and synthetic trees in
//! tests run the same decisions. Observed on KakaoTalk Mac 26.x:
//! - The Friends pane lists friends in one `AXOutline`. While its header search field holds a
//!   query, the outline shows a single section: a level-0 header row and one level-1 row per
//!   matching friend (favorites are not repeated), each with a single `AXCell` whose name is the
//!   `AXStaticText` with `AXIdentifier == "Display Name"`.
//! - A friend cell supports `AXShowMenu`; its menu holds "채팅하기" (next to "숨김", "삭제",
//!   "차단", so only that exact title is ever pressed). Pressing it opens (or focuses) the 1:1
//!   chat window titled with the friend's name, also for a friend without a chat room yet.
//! - Double clicks and Return on the row do not open the chat through AX, and no key events are
//!   needed: the search text is set with `AXSelectedText` on the field itself, so nothing typed
//!   can end up in another window's composer.

use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::error::{KaxError, Result};

/// `AXIdentifier` of the friend name label in a Friends list cell.
pub const FRIEND_DISPLAY_NAME_ID: &str = "Display Name";
/// Titles of the friend context-menu item that opens the 1:1 chat ("Chat" for the English UI is
/// assumed, not observed).
pub const FRIEND_CHAT_MENU_TITLES: &[&str] = &["채팅하기", "Chat"];
/// Rows read from the Friends list at most (a search result is small; this bounds a bad query).
pub const MAX_FRIEND_ROWS: usize = 1000;

const LIST_SETTLE_MIN: Duration = Duration::from_millis(650);
const LIST_SETTLE_QUIET: Duration = Duration::from_millis(300);
const LIST_SETTLE_MAX: Duration = Duration::from_millis(3000);
const MENU_WAIT: Duration = Duration::from_millis(1000);
const WINDOW_WAIT: Duration = Duration::from_millis(4000);

/// Main-window panes (the sidebar tabs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Friends,
    Chats,
    More,
}

impl Pane {
    pub fn labels(self) -> &'static [&'static str] {
        match self {
            Pane::Friends => &["친구", "Friends"],
            Pane::Chats => &["채팅", "Chats"],
            Pane::More => &["더보기", "More"],
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Pane::Friends => "friends",
            Pane::Chats => "chats",
            Pane::More => "more",
        }
    }
}

/// What the flow needs from the app. Element lookups that fail read as empty; actions return an
/// error only when the step cannot be attempted.
pub trait FriendChatUi {
    type El: Clone;

    /// The application's windows (main and chat windows).
    fn windows(&mut self) -> Result<Vec<Self::El>>;
    fn is_main(&mut self, window: &Self::El) -> bool;
    fn title(&mut self, window: &Self::El) -> String;
    fn same(&self, a: &Self::El, b: &Self::El) -> bool;

    /// The main window's selected pane, if recognised.
    fn current_pane(&mut self) -> Option<Pane>;
    fn switch_pane(&mut self, pane: Pane) -> Result<()>;

    /// Text fields of the main window's current pane header (the search field when open).
    fn search_fields(&mut self) -> Result<Vec<Self::El>>;
    fn field_value(&mut self, field: &Self::El) -> String;
    /// Opens the pane's search field (header search toggle) and returns it.
    fn open_search(&mut self) -> Result<Self::El>;
    /// Replaces the search text (no key events) and confirms it.
    fn set_search(&mut self, field: &Self::El, value: &str) -> Result<()>;
    /// Closes the pane's search field with its header toggle (also clears the query).
    fn close_search(&mut self) -> Result<()>;

    /// All rows of the Friends list outline.
    fn friend_rows(&mut self) -> Result<Vec<Self::El>>;
    fn row_level(&mut self, row: &Self::El) -> Option<i64>;
    fn cells(&mut self, row: &Self::El) -> Vec<Self::El>;
    /// Values of the cell's `Display Name` labels.
    fn display_names(&mut self, cell: &Self::El) -> Vec<String>;
    fn actions(&mut self, el: &Self::El) -> Vec<String>;
    /// Context menus currently shown on `cell`.
    fn menus(&mut self, cell: &Self::El) -> Vec<Self::El>;
    /// `(item, title, enabled)` for each menu item.
    fn menu_items(&mut self, menu: &Self::El) -> Vec<(Self::El, String, bool)>;
    fn perform(&mut self, el: &Self::El, action: &str) -> Result<()>;

    /// Makes the main window the focused window (so a focus change afterwards is observable).
    fn focus_main(&mut self) -> Result<()>;
    /// The focused (else main) window.
    fn focused_window(&mut self) -> Option<Self::El>;
    /// Whether `window` is a chat window with a composer (`false`: no composer yet / one-way);
    /// `Err(Blocked)` for a window that is not a usable chat (sheet, several composers, …).
    fn has_composer(&mut self, window: &Self::El) -> Result<bool>;

    /// Brings `window` to the front again after the main window was used for restoring.
    fn raise(&mut self, _window: &Self::El) -> Result<()> {
        Ok(())
    }

    fn now(&self) -> Instant;
    /// Waits a polling interval.
    fn pause(&mut self);
}

/// Rows whose names make up [`list_signature`] (the whole unfiltered list would be slow to read
/// on every poll).
const SIGNATURE_ROWS: usize = 20;

/// The friend list's row count and first rows' display names, used to see the list reload after
/// a search change.
fn list_signature<U: FriendChatUi>(ui: &mut U) -> Result<Vec<String>> {
    let rows = ui.friend_rows()?;
    let mut out = vec![rows.len().to_string()];
    for row in rows.iter().take(SIGNATURE_ROWS) {
        for cell in ui.cells(row) {
            out.extend(ui.display_names(&cell));
        }
    }
    Ok(out)
}

/// Waits for the friend list to show the results of a changed search: at least
/// [`LIST_SETTLE_MIN`], then until it differs from `before` and stayed the same for
/// [`LIST_SETTLE_QUIET`]; at most [`LIST_SETTLE_MAX`] (identical results are possible).
fn wait_list_settled<U: FriendChatUi>(ui: &mut U, before: &[String]) {
    let started = ui.now();
    let mut current = list_signature(ui).unwrap_or_default();
    let mut stable_since = ui.now();
    loop {
        let now = ui.now();
        if now.duration_since(started) >= LIST_SETTLE_MAX {
            return;
        }
        if now.duration_since(started) >= LIST_SETTLE_MIN
            && current.as_slice() != before
            && now.duration_since(stable_since) >= LIST_SETTLE_QUIET
        {
            return;
        }
        ui.pause();
        let next = list_signature(ui).unwrap_or_default();
        if next != current {
            current = next;
            stable_since = ui.now();
        }
    }
}

/// The unique friend cell named exactly `name` among level-1 rows.
///
/// - none: `friend_not_found` (`friend_list_layout_unknown` when friend rows exist but none has a
///   `Display Name` label, i.e. the list is not the layout this was built for);
/// - several: `friend_name_ambiguous` (homonyms cannot be told apart by name);
/// - one whose cell has no `AXShowMenu`: `friend_menu_unavailable`.
pub fn select_friend_cell<U: FriendChatUi>(
    ui: &mut U,
    rows: &[U::El],
    name: &str,
) -> Result<U::El> {
    let mut matches = Vec::new();
    let mut friend_rows = 0usize;
    let mut labelled_rows = 0usize;
    for row in rows {
        if ui.row_level(row) != Some(1) {
            continue;
        }
        friend_rows += 1;
        let cells = ui.cells(row);
        if cells.len() != 1 {
            continue;
        }
        let names = ui.display_names(&cells[0]);
        if !names.is_empty() {
            labelled_rows += 1;
        }
        if names.len() == 1 && names[0] == name {
            matches.push(cells[0].clone());
        }
    }
    match matches.len() {
        0 if friend_rows > 0 && labelled_rows == 0 => {
            Err(KaxError::blocked("friend_list_layout_unknown"))
        }
        0 => Err(KaxError::blocked("friend_not_found")),
        1 => {
            let cell = matches.remove(0);
            if !ui.actions(&cell).iter().any(|a| a == "AXShowMenu") {
                return Err(KaxError::blocked("friend_menu_unavailable"));
            }
            Ok(cell)
        }
        _ => Err(KaxError::blocked("friend_name_ambiguous")),
    }
}

/// The unique enabled "채팅하기" item of the shown menus.
pub fn select_friend_chat_menu_item<U: FriendChatUi>(ui: &mut U, menus: &[U::El]) -> Option<U::El> {
    let mut found = Vec::new();
    for menu in menus {
        for (item, title, enabled) in ui.menu_items(menu) {
            if enabled && FRIEND_CHAT_MENU_TITLES.contains(&title.as_str()) {
                found.push(item);
            }
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

/// After pressing "채팅하기": the chat window the app opened or focused.
///
/// - exactly one new non-main window: that window (`already_open = false`), focused or not;
/// - several new windows: `target_room_window_ambiguous`;
/// - no new window, focus moved from the main window to an existing chat window: that window
///   (`already_open = true`);
/// - otherwise `None` (keep waiting).
pub fn resolve_friend_chat_window<W: Clone>(
    before: &[W],
    now_chats: &[W],
    focused_after: Option<&W>,
    same: impl Fn(&W, &W) -> bool,
) -> Result<Option<(W, bool)>> {
    let new: Vec<&W> = now_chats
        .iter()
        .filter(|w| !before.iter().any(|b| same(b, w)))
        .collect();
    match new.len() {
        0 => Ok(focused_after
            .filter(|f| now_chats.iter().any(|c| same(c, f)))
            .map(|f| (f.clone(), true))),
        1 => Ok(Some((new[0].clone(), false))),
        _ => Err(KaxError::blocked("target_room_window_ambiguous")),
    }
}

/// The steps' report and, when a chat window was opened or focused, that window.
type StepsOutcome<E> = (Map<String, Value>, Option<E>);

/// What the flow changed and has to put back.
#[derive(Default)]
struct Touched {
    started_pane: Option<Pane>,
    pane_switched: bool,
    /// `(was_open, query)` of the Friends search before the flow changed it.
    search_before: Option<(bool, String)>,
    search_changed: bool,
}

/// Opens the 1:1 chat window of the friend named exactly `name` from the Friends list and puts
/// the Friends search and the selected pane back. Blocked outcomes are returned as maps with
/// `status: "blocked"` and a `reason`.
pub fn open_friend_chat_flow<U: FriendChatUi>(
    ui: &mut U,
    name: &str,
) -> Result<Map<String, Value>> {
    let mut touched = Touched::default();
    let outcome = open_friend_chat_steps(ui, name, &mut touched);
    let restore = restore_friend_ui(ui, &touched);
    let mut out = match outcome {
        Ok((m, opened)) => {
            if let Some(window) = opened {
                let _ = ui.raise(&window);
            }
            m
        }
        Err(KaxError::Blocked(reason)) => {
            let mut m = Map::new();
            m.insert("status".to_string(), json!("blocked"));
            m.insert("reason".to_string(), json!(reason));
            m
        }
        Err(e) => return Err(e),
    };
    out.insert("friendName".to_string(), json!(name));
    for (k, v) in restore {
        out.insert(k, v);
    }
    Ok(out)
}

fn open_friend_chat_steps<U: FriendChatUi>(
    ui: &mut U,
    name: &str,
    touched: &mut Touched,
) -> Result<StepsOutcome<U::El>> {
    if name.is_empty() {
        return Err(KaxError::blocked("exact_friend_name_required"));
    }
    let windows = ui.windows()?;
    let mut mains = 0usize;
    let mut before_chats = Vec::new();
    for w in windows {
        if ui.is_main(&w) {
            mains += 1;
        } else {
            before_chats.push(w);
        }
    }
    if mains != 1 {
        return Err(KaxError::blocked("main_window_not_unique"));
    }

    touched.started_pane = ui.current_pane();
    if touched.started_pane != Some(Pane::Friends) {
        touched.pane_switched = true;
        ui.switch_pane(Pane::Friends)?;
    }

    let fields = ui.search_fields()?;
    let field = match fields.len() {
        0 => {
            touched.search_before = Some((false, String::new()));
            touched.search_changed = true;
            ui.open_search()?
        }
        1 => {
            let f = fields.into_iter().next().unwrap();
            touched.search_before = Some((true, ui.field_value(&f)));
            f
        }
        _ => return Err(KaxError::blocked("search_field_not_unique")),
    };
    if ui.field_value(&field) != name {
        let before = list_signature(ui).unwrap_or_default();
        touched.search_changed = true;
        ui.set_search(&field, name)?;
        wait_list_settled(ui, &before);
    }

    let rows = ui.friend_rows()?;
    if rows.len() > MAX_FRIEND_ROWS {
        return Err(KaxError::blocked("friend_list_limit"));
    }
    let cell = select_friend_cell(ui, &rows, name)?;
    if !ui.menus(&cell).is_empty() {
        return Err(KaxError::blocked("existing_menu_preserved"));
    }

    ui.focus_main()?;
    ui.perform(&cell, "AXShowMenu")?;
    let menu_until = ui.now() + MENU_WAIT;
    let item = loop {
        let menus = ui.menus(&cell);
        if let Some(item) = select_friend_chat_menu_item(ui, &menus) {
            break item;
        }
        if ui.now() >= menu_until {
            // Leave no menu behind.
            for menu in menus {
                let _ = ui.perform(&menu, "AXCancel");
            }
            return Err(KaxError::blocked("friend_chat_menu_item_not_unique"));
        }
        ui.pause();
    };
    ui.perform(&item, "AXPress")?;

    let window_until = ui.now() + WINDOW_WAIT;
    let (candidate, already_open) = loop {
        let now_chats: Vec<U::El> = {
            let all = ui.windows()?;
            let mut chats = Vec::new();
            for w in all {
                if !ui.is_main(&w) {
                    chats.push(w);
                }
            }
            chats
        };
        let focused = ui.focused_window();
        let same = |a: &U::El, b: &U::El| ui.same(a, b);
        if let Some(found) =
            resolve_friend_chat_window(&before_chats, &now_chats, focused.as_ref(), same)?
        {
            // A new window may get its title a moment after it appears.
            if found.1 || !ui.title(&found.0).is_empty() || ui.now() >= window_until {
                break found;
            }
        }
        if ui.now() >= window_until {
            return Err(KaxError::blocked("opened_window_not_observed"));
        }
        ui.pause();
    };

    let actual_title = ui.title(&candidate);
    if actual_title != name {
        let mut m = Map::new();
        m.insert("status".to_string(), json!("blocked"));
        m.insert("reason".to_string(), json!("friend_chat_title_mismatch"));
        m.insert("openedWindowTitle".to_string(), json!(actual_title));
        m.insert("windowOpened".to_string(), json!(!already_open));
        return Ok((m, None));
    }
    let mut same_title = 0usize;
    for w in ui.windows()? {
        if ui.title(&w) == actual_title {
            same_title += 1;
        }
    }
    if same_title != 1 {
        return Err(KaxError::blocked("target_room_window_ambiguous"));
    }

    // A fresh chat window may show its transcript before its composer.
    let mut has_composer = false;
    loop {
        match ui.has_composer(&candidate) {
            Ok(true) => {
                has_composer = true;
                break;
            }
            Ok(false) => {}
            Err(KaxError::Blocked(reason)) if ui.now() >= window_until => {
                let mut m = Map::new();
                m.insert("status".to_string(), json!("blocked"));
                m.insert("reason".to_string(), json!(reason));
                m.insert("windowTitle".to_string(), json!(actual_title));
                m.insert("windowOpened".to_string(), json!(!already_open));
                return Ok((m, None));
            }
            Err(KaxError::Blocked(_)) => {}
            Err(e) => return Err(e),
        }
        if ui.now() >= window_until {
            break;
        }
        ui.pause();
    }

    let mut m = Map::new();
    m.insert("status".to_string(), json!("ok"));
    m.insert("windowTitle".to_string(), json!(actual_title));
    m.insert("alreadyOpen".to_string(), json!(already_open));
    m.insert("verifiedVia".to_string(), json!("friends_chat_menu"));
    if !has_composer {
        m.insert("hasComposer".to_string(), json!(false));
    }
    Ok((m, Some(candidate)))
}

/// Puts back the Friends search (open with the same query, or closed) and the pane the main
/// window showed. Only what the flow changed is touched. Returns the report fields.
fn restore_friend_ui<U: FriendChatUi>(ui: &mut U, touched: &Touched) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    if let Some((was_open, query)) = &touched.search_before {
        out.push(("friendSearchWasOpen".to_string(), json!(was_open)));
        let restored = if !touched.search_changed {
            true
        } else {
            restore_search(ui, *was_open, query).unwrap_or(false)
        };
        out.push(("friendSearchRestored".to_string(), json!(restored)));
    }
    if touched.pane_switched {
        let restored = match touched.started_pane {
            Some(pane) => ui.switch_pane(pane).is_ok() && ui.current_pane() == Some(pane),
            None => false,
        };
        out.push((
            "startedPane".to_string(),
            json!(touched.started_pane.map(Pane::as_str)),
        ));
        out.push(("paneRestored".to_string(), json!(restored)));
    }
    out
}

fn restore_search<U: FriendChatUi>(ui: &mut U, was_open: bool, query: &str) -> Result<bool> {
    // The search lives in the Friends pane: make sure it is the one shown.
    if ui.current_pane() != Some(Pane::Friends) {
        ui.switch_pane(Pane::Friends)?;
    }
    if !was_open {
        ui.close_search()?;
        return Ok(ui.search_fields()?.is_empty());
    }
    let fields = ui.search_fields()?;
    let field = match fields.len() {
        0 => ui.open_search()?,
        1 => fields.into_iter().next().unwrap(),
        _ => return Ok(false),
    };
    if ui.field_value(&field) != query {
        ui.set_search(&field, query)?;
    }
    let fields = ui.search_fields()?;
    Ok(fields.len() == 1 && ui.field_value(&fields[0]) == query)
}
