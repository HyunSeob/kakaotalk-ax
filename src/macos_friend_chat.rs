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
const FOCUS_BACK_WAIT: Duration = Duration::from_millis(1000);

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

/// What the flow needs from the app. Lookups that can fail in a way that would change a decision
/// return `Result`; the rest read a failed lookup as empty, which the flow treats as unreadable.
pub trait FriendChatUi {
    type El: Clone;

    /// The application's windows (main and chat windows).
    fn windows(&mut self) -> Result<Vec<Self::El>>;
    fn is_main(&mut self, window: &Self::El) -> bool;
    /// The window's title (`""` for a window without one; a failed read is an error, so an
    /// unread title never hides a window with the same name).
    fn title(&mut self, window: &Self::El) -> Result<String>;
    fn same(&self, a: &Self::El, b: &Self::El) -> bool;

    /// The main window's selected pane, if recognised.
    fn current_pane(&mut self) -> Option<Pane>;
    fn switch_pane(&mut self, pane: Pane) -> Result<()>;

    /// Text fields of the main window's current pane header (the search field when open).
    fn search_fields(&mut self) -> Result<Vec<Self::El>>;
    /// The field's text (`""` only for a really empty field; a failed read is an error).
    fn field_value(&mut self, field: &Self::El) -> Result<String>;
    /// Opens the pane's search field (header search toggle) and returns it, with `true` when
    /// this call opened it (`false`: the field turned out to be open already).
    fn open_search(&mut self) -> Result<(Self::El, bool)>;
    /// Replaces the search text (no key events) and confirms it.
    fn set_search(&mut self, field: &Self::El, value: &str) -> Result<()>;
    /// Closes the pane's search field with its header toggle (also clears the query).
    fn close_search(&mut self) -> Result<()>;

    /// All rows of the Friends list outline (an error when they cannot be read completely).
    fn friend_rows(&mut self) -> Result<Vec<Self::El>>;
    /// The list's row count and its first `n` rows (any list size; an error when unreadable).
    fn friend_row_sample(&mut self, n: usize) -> Result<(usize, Vec<Self::El>)>;
    /// A row's level and name labels as one string, every part read successfully (an error
    /// otherwise, so a failed read never looks like a different list).
    fn row_signature(&mut self, row: &Self::El) -> Result<String>;
    fn row_level(&mut self, row: &Self::El) -> Option<i64>;
    fn cells(&mut self, row: &Self::El) -> Vec<Self::El>;
    /// Non-empty values of the cell's `Display Name` labels (a failed read is left out).
    fn display_names(&mut self, cell: &Self::El) -> Vec<String>;
    fn actions(&mut self, el: &Self::El) -> Vec<String>;
    /// Context menus currently shown on `cell`.
    fn menus(&mut self, cell: &Self::El) -> Vec<Self::El>;
    /// Whether a menu found earlier is still shown (its element is still alive).
    fn menu_shown(&mut self, menu: &Self::El) -> bool;
    /// `(item, title, enabled)` for each menu item.
    fn menu_items(&mut self, menu: &Self::El) -> Vec<(Self::El, String, bool)>;
    /// Performs `action`; an error when the app refused it.
    fn perform(&mut self, el: &Self::El, action: &str) -> Result<()>;

    /// Makes the main window the focused window (so a focus change afterwards is observable).
    fn focus_main(&mut self) -> Result<()>;
    /// The focused window (`None` when it cannot be read; never the main window instead).
    fn focused_window(&mut self) -> Option<Self::El>;
    /// Whether `window` is a chat window with a composer (`false`: no composer yet / one-way);
    /// `Err(Blocked)` for a window that is not a usable chat (sheet, several composers, …).
    fn has_composer(&mut self, window: &Self::El) -> Result<bool>;

    /// Brings `window` to the front again after the main window was used for restoring.
    fn raise(&mut self, _window: &Self::El) -> Result<()> {
        Ok(())
    }
    /// Charges one unit of the call's work budget (per scanned row); an error once it is spent.
    fn budget(&mut self) -> Result<()> {
        Ok(())
    }
    /// Gives the clean-up (menu, search, pane) a fresh budget of its own, so a call that ran out
    /// of time still puts the UI back.
    fn begin_cleanup(&mut self) {}

    fn now(&self) -> Instant;
    /// Waits a polling interval.
    fn pause(&mut self);
}

/// Rows whose names make up [`list_signature`] (the whole unfiltered list would be slow to read
/// on every poll).
const SIGNATURE_ROWS: usize = 20;

/// The friend list's row count and first rows (levels and names), used to see the list reload
/// after a search change. `None` when any of it cannot be read.
fn list_signature<U: FriendChatUi>(ui: &mut U) -> Option<Vec<String>> {
    let (count, rows) = ui.friend_row_sample(SIGNATURE_ROWS).ok()?;
    let mut out = vec![count.to_string()];
    for row in &rows {
        out.push(ui.row_signature(row).ok()?);
    }
    Some(out)
}

#[derive(Debug, PartialEq)]
enum Settle {
    /// The list changed and then stayed the same.
    Settled,
    /// The list still reads exactly as before (a new query may have the same results).
    Unchanged,
    /// The list did not settle into a new readable state.
    Unsettled,
}

/// Waits for the friend list to show the results of a changed search: at least
/// [`LIST_SETTLE_MIN`], then until it reads, differs from `before` and stayed the same for
/// [`LIST_SETTLE_QUIET`]. Anything else within [`LIST_SETTLE_MAX`] is not settled: the list
/// may still show the previous query's results, so nothing may be decided from it.
///
/// A list from another query that slips through can only make the friend look missing
/// (`friend_not_found`); it can never offer another person under the name or hide one of two
/// homonyms, because homonyms share the name string: any query lists all of them or none.
fn wait_list_settled<U: FriendChatUi>(ui: &mut U, before: &Option<Vec<String>>) -> Settle {
    let started = ui.now();
    let mut current = list_signature(ui);
    let mut stable_since = ui.now();
    loop {
        let now = ui.now();
        if now.duration_since(started) >= LIST_SETTLE_MIN
            && current.is_some()
            && current != *before
            && now.duration_since(stable_since) >= LIST_SETTLE_QUIET
        {
            return Settle::Settled;
        }
        if now.duration_since(started) >= LIST_SETTLE_MAX {
            return if current.is_some() && current == *before {
                Settle::Unchanged
            } else {
                Settle::Unsettled
            };
        }
        ui.pause();
        let next = list_signature(ui);
        if next != current {
            current = next;
            stable_since = ui.now();
        }
    }
}

/// The list signature, read again for up to a second while the list cannot be read (it may be
/// reloading right after a pane switch).
fn readable_signature<U: FriendChatUi>(ui: &mut U) -> Option<Vec<String>> {
    for _ in 0..20 {
        if let Some(sig) = list_signature(ui) {
            return Some(sig);
        }
        ui.pause();
    }
    list_signature(ui)
}

/// Replaces the search text with `query` and waits until the list shows its results. `false`
/// when that was not seen (the text is set either way), also when the list could not be read
/// before the change: without that comparison the previous query's results could pass for these.
///
/// The previous query's results can equal the new one's ("이동" and "이동학" may both list only
/// 이동학), so a list that never changes says nothing. With `via_empty`, the search then goes
/// through an empty query once: its full list differs, so the new results are seen arriving
/// after it. (Restoring does not: the original text stays put, unobserved if need be.)
fn apply_search<U: FriendChatUi>(
    ui: &mut U,
    field: &U::El,
    query: &str,
    via_empty: bool,
) -> Result<bool> {
    let before = readable_signature(ui);
    ui.set_search(field, query)?;
    if before.is_none() {
        return Ok(false);
    }
    match wait_list_settled(ui, &before) {
        Settle::Settled => Ok(true),
        Settle::Unsettled => Ok(false),
        Settle::Unchanged if query.is_empty() || !via_empty => Ok(false),
        Settle::Unchanged => {
            ui.set_search(field, "")?;
            let cleared = wait_list_settled(ui, &before) == Settle::Settled;
            let full = list_signature(ui);
            // The text goes back to `query` whatever happened: it is what the caller asked for.
            ui.set_search(field, query)?;
            Ok(cleared && full.is_some() && wait_list_settled(ui, &full) == Settle::Settled)
        }
    }
}

/// The unique friend cell named exactly `name`. Every row must be understood before deciding:
///
/// - level-0 rows are section headers; any other level-1 row must be one cell with exactly one
///   readable `Display Name`, else `friend_row_unreadable` (an unread row could be a homonym);
///   a row without a readable level is `friend_row_unreadable` too;
/// - friend rows without any name label: `friend_list_layout_unknown`;
/// - none named `name`: `friend_not_found`; several: `friend_name_ambiguous`;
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
        ui.budget()?;
        match ui.row_level(row) {
            Some(0) => continue,
            Some(1) => {}
            _ => return Err(KaxError::blocked("friend_row_unreadable")),
        }
        friend_rows += 1;
        let cells = ui.cells(row);
        if cells.len() != 1 {
            continue;
        }
        let names = ui.display_names(&cells[0]);
        if names.len() != 1 {
            continue;
        }
        labelled_rows += 1;
        if names[0] == name {
            matches.push(cells[0].clone());
        }
    }
    if friend_rows > 0 && labelled_rows == 0 {
        return Err(KaxError::blocked("friend_list_layout_unknown"));
    }
    if labelled_rows != friend_rows {
        return Err(KaxError::blocked("friend_row_unreadable"));
    }
    match matches.len() {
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

/// After pressing "채팅하기" (with the main window focused and `before` read right before the
/// press): the chat window the app opened or focused. Only a focus change made by the app counts:
///
/// - exactly one new non-main window that has the focus: that window (`already_open = false`);
/// - several new windows: `target_room_window_ambiguous`;
/// - no new window, focus moved to an existing chat window: that window (`already_open = true`);
/// - otherwise `None` (keep waiting; a new window that never takes the focus is not accepted).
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
        1 => Ok(focused_after
            .filter(|f| same(f, new[0]))
            .map(|_| (new[0].clone(), false))),
        _ => Err(KaxError::blocked("target_room_window_ambiguous")),
    }
}

/// The steps' report and, when a chat window was opened or focused, that window.
type StepsOutcome<E> = (Map<String, Value>, Option<E>);

/// What the flow changed and has to put back.
struct Touched<E> {
    started_pane: Option<Pane>,
    pane_switched: bool,
    /// `(was_open, query)` of the Friends search before the flow changed it.
    search_before: Option<(bool, String)>,
    search_changed: bool,
    /// The cell this call showed a context menu on.
    menu_cell: Option<E>,
    /// The menus seen on it (closed by these handles even if the cell can no longer be read).
    menus: Vec<E>,
}

impl<E> Default for Touched<E> {
    fn default() -> Self {
        Self {
            started_pane: None,
            pane_switched: false,
            search_before: None,
            search_changed: false,
            menu_cell: None,
            menus: Vec::new(),
        }
    }
}

fn blocked_map(reason: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("status".to_string(), json!("blocked"));
    m.insert("reason".to_string(), json!(reason));
    m
}

/// Opens the 1:1 chat window of the friend named exactly `name` from the Friends list and puts
/// the menu, the Friends search and the selected pane back. Blocked outcomes are returned as maps
/// with `status: "blocked"` and a `reason`.
pub fn open_friend_chat_flow<U: FriendChatUi>(
    ui: &mut U,
    name: &str,
) -> Result<Map<String, Value>> {
    let mut touched = Touched::default();
    let outcome = open_friend_chat_steps(ui, name, &mut touched);
    ui.begin_cleanup();
    let restore = restore_friend_ui(ui, &touched);
    let mut out = match outcome {
        Ok((m, Some(window))) => {
            let _ = ui.raise(&window);
            // Restoring used the main window for a while: the window must still be there, the
            // only one with the name, and have the focus again before it is reported.
            match verify_opened_window(ui, &window, name) {
                Ok(()) => m,
                Err(KaxError::Blocked(reason)) => {
                    let mut b = blocked_map(&reason);
                    b.insert("windowTitle".to_string(), json!(name));
                    let opened = m.get("alreadyOpen") == Some(&json!(false));
                    b.insert("windowOpened".to_string(), json!(opened));
                    b
                }
                Err(e) => return Err(e),
            }
        }
        Ok((m, None)) => m,
        Err(KaxError::Blocked(reason)) => blocked_map(&reason),
        Err(e) => return Err(e),
    };
    out.insert("friendName".to_string(), json!(name));
    for (k, v) in restore {
        out.insert(k, v);
    }
    Ok(out)
}

/// The search field still holds `name` and a fresh read of the list still has exactly one friend
/// `name`, in `cell` (the list did not reload or reorder under the flow).
fn still_the_same_friend<U: FriendChatUi>(
    ui: &mut U,
    field: &U::El,
    cell: &U::El,
    name: &str,
) -> Result<()> {
    let changed = || KaxError::blocked("friend_list_changed");
    if ui.field_value(field)? != name {
        return Err(changed());
    }
    let rows = ui.friend_rows()?;
    let fresh = select_friend_cell(ui, &rows, name).map_err(|_| changed())?;
    if !ui.same(&fresh, cell) || ui.display_names(cell) != [name.to_string()] {
        return Err(changed());
    }
    Ok(())
}

/// `window` is the only window titled `title` (every window's title read; none failed).
fn only_window_titled<U: FriendChatUi>(ui: &mut U, window: &U::El, title: &str) -> Result<bool> {
    let mut matching = Vec::new();
    for w in ui.windows()? {
        if ui.title(&w)? == title {
            matching.push(w);
        }
    }
    Ok(matching.len() == 1 && ui.same(&matching[0], window))
}

/// Right before reporting success: the opened window has the focus (given a moment after being
/// raised) and, read after that, is still the only window titled `name`.
fn verify_opened_window<U: FriendChatUi>(ui: &mut U, window: &U::El, name: &str) -> Result<()> {
    let until = ui.now() + FOCUS_BACK_WAIT;
    loop {
        let focused = ui.focused_window().is_some_and(|f| ui.same(&f, window));
        if !only_window_titled(ui, window, name)? {
            return Err(KaxError::blocked("opened_window_changed"));
        }
        if focused {
            return Ok(());
        }
        if ui.now() >= until {
            return Err(KaxError::blocked("opened_window_focus_not_observed"));
        }
        ui.pause();
    }
}

/// `(main windows, chat windows)`.
type SplitWindows<E> = (Vec<E>, Vec<E>);

fn chat_windows<U: FriendChatUi>(ui: &mut U) -> Result<SplitWindows<U::El>> {
    let mut mains = Vec::new();
    let mut chats = Vec::new();
    for w in ui.windows()? {
        if ui.is_main(&w) {
            mains.push(w);
        } else {
            chats.push(w);
        }
    }
    Ok((mains, chats))
}

fn open_friend_chat_steps<U: FriendChatUi>(
    ui: &mut U,
    name: &str,
    touched: &mut Touched<U::El>,
) -> Result<StepsOutcome<U::El>> {
    if name.is_empty() {
        return Err(KaxError::blocked("exact_friend_name_required"));
    }
    if chat_windows(ui)?.0.len() != 1 {
        return Err(KaxError::blocked("main_window_not_unique"));
    }

    // Without knowing the pane shown now it could not be put back: change nothing.
    let Some(started) = ui.current_pane() else {
        return Err(KaxError::blocked("pane_unknown"));
    };
    touched.started_pane = Some(started);
    if started != Pane::Friends {
        touched.pane_switched = true;
        ui.switch_pane(Pane::Friends)?;
    }

    let fields = ui.search_fields()?;
    let field = match fields.len() {
        0 => {
            touched.search_before = Some((false, String::new()));
            touched.search_changed = true;
            let (f, opened) = ui.open_search()?;
            if !opened {
                // It was open after all (missed by the first look): keep its query, which must
                // be known before it is replaced.
                touched.search_changed = false;
                let query = ui.field_value(&f)?;
                touched.search_before = Some((true, query));
            }
            f
        }
        1 => {
            let f = fields.into_iter().next().unwrap();
            // The query must be known before it is replaced, or it could not be put back.
            let query = ui.field_value(&f)?;
            touched.search_before = Some((true, query));
            f
        }
        _ => return Err(KaxError::blocked("search_field_not_unique")),
    };
    if ui.field_value(&field)? != name {
        touched.search_changed = true;
        if !apply_search(ui, &field, name, true)? {
            return Err(KaxError::blocked("friend_search_not_observed"));
        }
    }

    // Focus first: raising the main window must not happen between choosing the friend and
    // acting on that choice.
    ui.focus_main()?;
    let rows = ui.friend_rows()?;
    if rows.len() > MAX_FRIEND_ROWS {
        return Err(KaxError::blocked("friend_list_limit"));
    }
    let cell = select_friend_cell(ui, &rows, name)?;
    if !ui.menus(&cell).is_empty() {
        return Err(KaxError::blocked("existing_menu_preserved"));
    }

    // Windows and focus right before acting, so a window that appeared earlier (e.g. a group room
    // named like the friend) is never taken for the one this press opens.
    let (mains, before_chats) = chat_windows(ui)?;
    let [main] = mains.as_slice() else {
        return Err(KaxError::blocked("main_window_not_unique"));
    };
    let main = main.clone();
    if !ui.focused_window().is_some_and(|f| ui.same(&f, &main)) {
        return Err(KaxError::blocked("main_window_focus_not_observed"));
    }

    touched.menu_cell = Some(cell.clone());
    ui.perform(&cell, "AXShowMenu")?;
    let menu_until = ui.now() + MENU_WAIT;
    let item = loop {
        let menus = ui.menus(&cell);
        if !menus.is_empty() {
            touched.menus = menus.clone();
        }
        if let Some(item) = select_friend_chat_menu_item(ui, &menus) {
            break item;
        }
        if ui.now() >= menu_until {
            return Err(KaxError::blocked("friend_chat_menu_item_not_unique"));
        }
        ui.pause();
    };
    still_the_same_friend(ui, &field, &cell, name)?;
    // Last look right before the press: a window that opened while the menu was up (a group room
    // named like the friend, say) must not be taken for the one this press opens.
    let (mains_now, chats_now) = chat_windows(ui)?;
    if !matches!(mains_now.as_slice(), [m] if ui.same(m, &main))
        || chats_now.len() != before_chats.len()
        || chats_now
            .iter()
            .any(|w| !before_chats.iter().any(|b| ui.same(b, w)))
    {
        return Err(KaxError::blocked("windows_changed_before_press"));
    }
    if !ui.focused_window().is_some_and(|f| ui.same(&f, &main)) {
        return Err(KaxError::blocked("main_window_focus_not_observed"));
    }
    ui.perform(&item, "AXPress")?;

    let window_until = ui.now() + WINDOW_WAIT;
    let (candidate, already_open) = loop {
        let (_, now_chats) = chat_windows(ui)?;
        let focused = ui.focused_window();
        let same = |a: &U::El, b: &U::El| ui.same(a, b);
        if let Some(found) =
            resolve_friend_chat_window(&before_chats, &now_chats, focused.as_ref(), same)?
        {
            // A new window may get its title a moment after it appears.
            if found.1 || !ui.title(&found.0).unwrap_or_default().is_empty() || ui.now() >= window_until {
                break found;
            }
        }
        if ui.now() >= window_until {
            // Say what opened, if anything, so the caller can close it.
            let new: Vec<U::El> = now_chats
                .into_iter()
                .filter(|w| !before_chats.iter().any(|b| ui.same(b, w)))
                .collect();
            if let [w] = new.as_slice() {
                let mut m = blocked_map("opened_window_not_focused");
                m.insert("openedWindowTitle".to_string(), json!(ui.title(w).unwrap_or_default()));
                m.insert("windowOpened".to_string(), json!(true));
                return Ok((m, None));
            }
            return Err(KaxError::blocked("opened_window_not_observed"));
        }
        ui.pause();
    };

    let actual_title = ui.title(&candidate)?;
    if actual_title != name {
        let mut m = blocked_map("friend_chat_title_mismatch");
        m.insert("openedWindowTitle".to_string(), json!(actual_title));
        m.insert("windowOpened".to_string(), json!(!already_open));
        return Ok((m, None));
    }
    if !only_window_titled(ui, &candidate, &actual_title)? {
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
                let mut m = blocked_map(&reason);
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

/// Puts back what the flow changed: a context menu it left open, the Friends search (open with
/// the same query, or closed) and the pane the main window showed. Returns the report fields.
fn restore_friend_ui<U: FriendChatUi>(
    ui: &mut U,
    touched: &Touched<U::El>,
) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    if let Some(cell) = &touched.menu_cell {
        // Menus the cell lists now, plus the ones seen earlier that may still be shown.
        let mut shown = ui.menus(cell);
        for m in &touched.menus {
            if !shown.iter().any(|k| ui.same(k, m)) && ui.menu_shown(m) {
                shown.push(m.clone());
            }
        }
        if !shown.is_empty() {
            for menu in &shown {
                let _ = ui.perform(menu, "AXCancel");
            }
            let mut closed = false;
            for _ in 0..10 {
                closed = ui.menus(cell).is_empty() && !shown.iter().any(|m| ui.menu_shown(m));
                if closed {
                    break;
                }
                ui.pause();
            }
            out.push(("menuClosed".to_string(), json!(closed)));
        }
    }
    if let Some((was_open, query)) = &touched.search_before {
        out.push(("friendSearchWasOpen".to_string(), json!(was_open)));
        let (restored, observed) = if !touched.search_changed {
            (true, true)
        } else {
            restore_search(ui, *was_open, query).unwrap_or((false, false))
        };
        out.push(("friendSearchRestored".to_string(), json!(restored)));
        if !observed {
            // The text is back, but the list was not seen showing its results yet.
            out.push(("friendListRefreshObserved".to_string(), json!(false)));
        }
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

/// `(search text and state restored, list seen showing the restored query)`.
fn restore_search<U: FriendChatUi>(ui: &mut U, was_open: bool, query: &str) -> Result<(bool, bool)> {
    // The search lives in the Friends pane: make sure it is the one shown.
    if ui.current_pane() != Some(Pane::Friends) {
        ui.switch_pane(Pane::Friends)?;
    }
    if !was_open {
        ui.close_search()?;
        return Ok((ui.search_fields()?.is_empty(), true));
    }
    let fields = ui.search_fields()?;
    let field = match fields.len() {
        0 => ui.open_search()?.0,
        1 => fields.into_iter().next().unwrap(),
        _ => return Ok((false, false)),
    };
    // Leave only once the list shows the restored query: the app applies a query after a delay,
    // and a call right after this one must not read this call's results as the list "before"
    // its own search.
    let observed = ui.field_value(&field)? == query || apply_search(ui, &field, query, false)?;
    let fields = ui.search_fields()?;
    Ok((fields.len() == 1 && ui.field_value(&fields[0])? == query, observed))
}
