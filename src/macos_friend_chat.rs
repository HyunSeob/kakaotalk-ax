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
/// `AXIdentifier` of the status message label in a Friends list cell.
pub const FRIEND_STATUS_MESSAGE_ID: &str = "Status Message";
/// Titles of the friend context-menu item that opens the 1:1 chat ("Chat" for the English UI is
/// assumed, not observed).
pub const FRIEND_CHAT_MENU_TITLES: &[&str] = &["채팅하기", "Chat"];
/// Rows read from the Friends list at most (a search result is small; this bounds a bad query).
pub const MAX_FRIEND_ROWS: usize = 1000;
/// Rows the friend listing reads at most (the whole unfiltered list of a large account).
pub const MAX_LISTED_ROWS: usize = 5000;
/// Friends one listing returns at most.
pub const MAX_FRIEND_LIST_LIMIT: usize = 1000;
/// Names offered with `friend_not_found` at most.
pub const MAX_FRIEND_CANDIDATES: usize = 20;
/// Section titles of the user's own profile rows at the top of the unfiltered list.
pub const SELF_SECTION_TITLES: &[&str] = &["내 기본프로필", "내 프로필", "My Profile"];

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

    /// What the friend listing needs from one row (see [`FriendRowFacts`]). The default builds it
    /// from the lookups above (no section titles or status messages).
    fn row_facts(&mut self, row: &Self::El) -> FriendRowFacts {
        let level = self.row_level(row);
        let cells = self.cells(row);
        let mut facts = FriendRowFacts {
            level,
            cells: cells.len(),
            ..FriendRowFacts::default()
        };
        if let [cell] = cells.as_slice() {
            facts.names = self.display_names(cell);
            facts.name_labels = facts.names.len();
            facts.has_menu = self.actions(cell).iter().any(|a| a == "AXShowMenu");
        }
        facts
    }
    /// The Friends list's vertical scroll position (`None`: no scroll bar, or unreadable).
    fn list_scroll(&mut self) -> Option<f64> {
        None
    }
    /// Puts the Friends list's vertical scroll position back to `value`.
    fn set_list_scroll(&mut self, _value: f64) -> Result<()> {
        Ok(())
    }
    /// The friend's profile thumbnail in `cell` as shown in the list: a map with `imageBase64`
    /// (PNG) and its size. Never opens the profile.
    fn capture_friend_avatar(&mut self, _cell: &Self::El) -> Result<Map<String, Value>> {
        Err(KaxError::blocked("friend_avatar_unsupported"))
    }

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

/// Rows whose facts make up [`loose_signature`] at the head of the list.
const LOOSE_SIGNATURE_ROWS: usize = 20;

/// The list's row count and the facts of its first rows, also when a name cannot be read (the
/// row then reads as unreadable instead of failing the whole signature). `None` when the rows
/// themselves cannot be read.
fn loose_signature<U: FriendChatUi>(ui: &mut U) -> Option<(usize, Vec<FriendRowFacts>)> {
    let (count, rows) = ui.friend_row_sample(LOOSE_SIGNATURE_ROWS).ok()?;
    Some((count, rows.iter().map(|r| ui.row_facts(r)).collect()))
}

/// Waits until the list reads the same for [`LIST_SETTLE_QUIET`] (`false`: not within
/// [`LIST_SETTLE_MAX`]). Used when the search field is already empty: a query cleared a moment
/// ago may still be giving way to the whole list.
fn wait_list_stable<U: FriendChatUi>(ui: &mut U) -> bool {
    let started = ui.now();
    let mut current = loose_signature(ui);
    let mut since = ui.now();
    loop {
        let now = ui.now();
        if current.is_some() && now.duration_since(since) >= LIST_SETTLE_QUIET {
            return true;
        }
        if now.duration_since(started) >= LIST_SETTLE_MAX {
            return false;
        }
        ui.pause();
        let next = loose_signature(ui);
        if next != current {
            current = next;
            since = ui.now();
        }
    }
}

/// Replaces the search text with `query` and waits until the list shows its results. `false`
/// when that was not seen (the text is set either way), also when the list could not be read
/// before the change: without that comparison the previous query's results could pass for these.
///
/// The previous query's results can equal the new one's ("이동" and "이동학" may both list only
/// 이동학), so a list that never changes says nothing. With `via_empty`, the search then goes
/// through an empty query once: its full list differs, so the new results are seen arriving
/// after it.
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

/// Shows `query`'s results again when the field already holds `query`: what the list shows then
/// cannot be told apart from a previous query's results the app has not replaced, so the text
/// goes through an empty query (the whole list) and back, and the results are seen arriving.
/// `false` when that was not seen (the text is `query` again either way).
fn reapply_search<U: FriendChatUi>(ui: &mut U, field: &U::El, query: &str) -> Result<bool> {
    let before = readable_signature(ui);
    ui.set_search(field, "")?;
    // `Unchanged`: the whole list was shown already (the query had not been applied).
    let cleared = before.is_some() && wait_list_settled(ui, &before) != Settle::Unsettled;
    let full = list_signature(ui);
    ui.set_search(field, query)?;
    Ok(cleared && full.is_some() && wait_list_settled(ui, &full) == Settle::Settled)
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

/// What one Friends list row shows, read without acting on it. Observed on KakaoTalk Mac 26.x
/// (unfiltered list): level-0 section headers ("내 기본프로필", "업데이트한 친구 3", "생일인 친구",
/// "채널", "즐겨찾기", "친구 297"; a search shows one header with an empty title and the result
/// count), and level-1 rows: people (cell with `AXShowMenu`, a `Display Name` and maybe a
/// `Status Message`), summary rows without a menu ("채널 26", "친구의 생일을 확인해 보세요. 3",
/// also labelled `Display Name`) and the "updated friends" strip (a nested list, no name).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FriendRowFacts {
    pub level: Option<i64>,
    pub cells: usize,
    /// Non-empty `Display Name` values of the row's single cell.
    pub names: Vec<String>,
    /// `Display Name` labels found, also ones whose value could not be read.
    pub name_labels: usize,
    pub status_message: Option<String>,
    /// The cell's other labels in order (a section header's title and count).
    pub texts: Vec<String>,
    /// The cell offers a context menu: a person's row (friend, channel or the user).
    pub has_menu: bool,
    /// The cell holds a nested list (the "updated friends" strip).
    pub has_nested_list: bool,
    /// A read of the row failed (its children, actions or a label): what it is cannot be told,
    /// so it is reported unreadable instead of being taken for a summary or an empty row.
    pub unreliable: bool,
}

fn is_count(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == ',')
}

fn parse_count(text: &str) -> Option<i64> {
    text.replace(',', "").parse().ok()
}

/// The friend listing built row by row (see [`FriendRowFacts`] for what the rows are).
#[derive(Debug, Default)]
pub struct FriendListing {
    /// `{rowIndex, name, statusMessage, section, isSelf}` per person row whose name was read.
    pub items: Vec<Value>,
    /// `{rowIndex, title, count}` per section header (a search's header has no title).
    pub sections: Vec<Value>,
    /// Rows that are not people: `{rowIndex, section, kind, text}` (`kind`: `summary`,
    /// `nested_list` or `unknown`).
    pub other_rows: Vec<Value>,
    /// Person rows (or rows without a readable level) whose name could not be read.
    pub unreadable_rows: Vec<usize>,
    /// The result count a search's header shows (`None` without such a header).
    pub search_count: Option<i64>,
    /// Person rows seen (read or not).
    pub person_rows: usize,
    /// Reading stopped at `limit` friends.
    pub truncated: bool,
    /// Section headers with a title (whole list) and without one (a search's results).
    pub titled_headers: usize,
    pub untitled_headers: usize,
    section: Option<String>,
    /// A row that may have been a section header could not be read: the rows after it belong to
    /// a section not known (`section` and `isSelf` are `null` until the next header).
    section_unknown: bool,
    limit: usize,
}

impl FriendListing {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }

    /// Adds one row. `false` once `limit` friends were collected and this row was another one
    /// (stop reading; [`FriendListing::truncated`] is set).
    pub fn push(&mut self, row_index: usize, facts: FriendRowFacts) -> bool {
        if facts.unreliable {
            if facts.level == Some(1) {
                self.person_rows += 1;
            } else {
                // A header (or a row whose level is unknown) was missed.
                self.section_unknown = true;
            }
            self.unreadable_rows.push(row_index);
            return true;
        }
        match facts.level {
            Some(0) => {
                let title = facts.texts.iter().find(|t| !t.is_empty() && !is_count(t)).cloned();
                let count = facts.texts.iter().find(|t| is_count(t)).and_then(|t| parse_count(t));
                if title.is_none() {
                    self.untitled_headers += 1;
                    if self.search_count.is_none() {
                        self.search_count = count;
                    }
                } else {
                    self.titled_headers += 1;
                }
                self.section = title.clone();
                self.section_unknown = false;
                self.sections.push(json!({"rowIndex": row_index, "title": title, "count": count}));
            }
            Some(1) if facts.cells == 1 && facts.has_menu => {
                if facts.names.len() == 1 && facts.name_labels == 1 {
                    if self.items.len() >= self.limit {
                        self.truncated = true;
                        return false;
                    }
                    self.person_rows += 1;
                    let is_self = if self.section_unknown {
                        Value::Null
                    } else {
                        json!(self
                            .section
                            .as_deref()
                            .is_some_and(|s| SELF_SECTION_TITLES.contains(&s)))
                    };
                    self.items.push(json!({
                        "rowIndex": row_index,
                        "name": facts.names[0],
                        "statusMessage": facts.status_message,
                        "section": self.section_value(),
                        "isSelf": is_self,
                    }));
                } else if facts.name_labels == 0 && facts.has_nested_list {
                    self.other_rows.push(json!({
                        "rowIndex": row_index,
                        "section": self.section_value(),
                        "kind": "nested_list",
                        "text": Value::Null,
                    }));
                } else {
                    self.person_rows += 1;
                    self.unreadable_rows.push(row_index);
                }
            }
            Some(1) if facts.cells == 1 && facts.names.len() == 1 => {
                self.other_rows.push(json!({
                    "rowIndex": row_index,
                    "section": self.section_value(),
                    "kind": "summary",
                    "text": facts.names[0],
                }));
            }
            Some(_) => {
                self.other_rows.push(json!({
                    "rowIndex": row_index,
                    "section": self.section_value(),
                    "kind": "unknown",
                    "text": facts.names.first().or(facts.texts.first()),
                }));
            }
            None => {
                self.section_unknown = true;
                self.unreadable_rows.push(row_index);
            }
        }
        true
    }

    fn section_value(&self) -> Value {
        if self.section_unknown {
            Value::Null
        } else {
            json!(self.section)
        }
    }

    /// The number of results a search's rows show: its header's count, or 0 for the app's
    /// "no results" list (KakaoTalk Mac 26.x: a single header without title or count, nothing
    /// else). `None` when neither was read.
    pub fn result_count(&self) -> Option<i64> {
        if self.search_count.is_none()
            && self.untitled_headers == 1
            && self.titled_headers == 0
            && self.person_rows == 0
            && self.other_rows.is_empty()
            && self.unreadable_rows.is_empty()
        {
            Some(0)
        } else {
            self.search_count
        }
    }

    /// The rows are one search's complete results: a single untitled header whose count is the
    /// number of person rows (none: the "no results" header), all of them named, nothing else
    /// (no section of the whole list).
    pub fn is_complete_search(&self) -> bool {
        self.untitled_headers == 1
            && self.titled_headers == 0
            && self.other_rows.is_empty()
            && self.unreadable_rows.is_empty()
            && !self.truncated
            && self.result_count() == Some(self.person_rows as i64)
    }
}

/// Names of the friend rows the list shows (the app's search results for a missed exact name),
/// at most [`MAX_FRIEND_CANDIDATES`]; `true` when there were more.
fn friend_candidates<U: FriendChatUi>(ui: &mut U, rows: &[U::El]) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    for row in rows {
        if ui.row_level(row) != Some(1) {
            continue;
        }
        let cells = ui.cells(row);
        let [cell] = cells.as_slice() else { continue };
        if let [name] = ui.display_names(cell).as_slice() {
            if out.len() == MAX_FRIEND_CANDIDATES {
                return (out, true);
            }
            out.push(name.clone());
        }
    }
    (out, false)
}

/// `friend_not_found` with the names the app's search did list for the requested name
/// (`candidates`, partial or case-insensitive matches the caller can pick an exact name from).
fn not_found_with_candidates<U: FriendChatUi>(ui: &mut U, rows: &[U::El]) -> Map<String, Value> {
    let (names, more) = friend_candidates(ui, rows);
    let mut m = blocked_map("friend_not_found");
    m.insert("candidates".to_string(), json!(names));
    if more {
        m.insert("candidatesTruncated".to_string(), json!(true));
    }
    m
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
    /// The Friends list's scroll position before the search changed (a new query reloads the
    /// list from the top).
    scroll_before: Option<f64>,
    /// The list as it read before the search changed: the scroll position is put back only once
    /// that list shows again.
    list_before: Option<(usize, Vec<FriendRowFacts>)>,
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
            scroll_before: None,
            list_before: None,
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

/// Checks there is one main window, remembers its pane and shows the Friends pane.
fn enter_friends_pane<U: FriendChatUi>(ui: &mut U, touched: &mut Touched<U::El>) -> Result<()> {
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
    Ok(())
}

/// Makes the Friends list show the results of `query` (opening the search field when needed)
/// and returns the field. An empty `query` with the search closed changes nothing (`None`: the
/// whole list is shown). What changes is recorded in `touched` first, so it can be put back.
fn prepare_friend_search<U: FriendChatUi>(
    ui: &mut U,
    touched: &mut Touched<U::El>,
    query: &str,
) -> Result<Option<U::El>> {
    let fields = ui.search_fields()?;
    let field = match fields.len() {
        0 if query.is_empty() => {
            touched.search_before = Some((false, String::new()));
            return Ok(None);
        }
        0 => {
            touched.scroll_before = ui.list_scroll();
            touched.list_before = loose_signature(ui);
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
    let same_text = ui.field_value(&field)? == query;
    if same_text && query.is_empty() {
        // The whole list: callers check it shows titled sections only, nothing a search shows.
        if !wait_list_stable(ui) {
            return Err(KaxError::blocked("friend_search_not_observed"));
        }
        return Ok(Some(field));
    }
    if !touched.search_changed {
        touched.scroll_before = ui.list_scroll();
        touched.list_before = loose_signature(ui);
    }
    touched.search_changed = true;
    let seen = if same_text {
        reapply_search(ui, &field, query)?
    } else {
        apply_search(ui, &field, query, true)?
    };
    if !seen {
        return Err(KaxError::blocked("friend_search_not_observed"));
    }
    Ok(Some(field))
}

fn open_friend_chat_steps<U: FriendChatUi>(
    ui: &mut U,
    name: &str,
    touched: &mut Touched<U::El>,
) -> Result<StepsOutcome<U::El>> {
    if name.is_empty() {
        return Err(KaxError::blocked("exact_friend_name_required"));
    }
    enter_friends_pane(ui, touched)?;
    let field = prepare_friend_search(ui, touched, name)?
        .ok_or_else(|| KaxError::blocked("search_field_not_unique"))?;

    // Focus first: raising the main window must not happen between choosing the friend and
    // acting on that choice.
    ui.focus_main()?;
    let rows = ui.friend_rows()?;
    if rows.len() > MAX_FRIEND_ROWS {
        return Err(KaxError::blocked("friend_list_limit"));
    }
    let cell = match select_friend_cell(ui, &rows, name) {
        Err(KaxError::Blocked(reason)) if reason == "friend_not_found" => {
            return Ok((not_found_with_candidates(ui, &rows), None));
        }
        other => other?,
    };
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
        if let (true, Some(value)) = (touched.search_changed, touched.scroll_before) {
            // The restored query reloads the list from the top: scroll it back where it was, but
            // only into the same list (a position in another list would be a different place).
            let back = restored
                && observed
                && touched.list_before.is_some()
                && wait_list_back(ui, touched.list_before.as_ref())
                && match ui.list_scroll() {
                    Some(now) if (now - value).abs() < 0.001 => true,
                    Some(_) => {
                        ui.set_list_scroll(value).is_ok()
                            && ui.list_scroll().is_some_and(|now| (now - value).abs() < 0.001)
                    }
                    None => false,
                };
            out.push(("friendListScrollRestored".to_string(), json!(back)));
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

/// Waits up to [`LIST_SETTLE_MAX`] for the list to read as `before` again.
fn wait_list_back<U: FriendChatUi>(ui: &mut U, before: Option<&(usize, Vec<FriendRowFacts>)>) -> bool {
    let Some(before) = before else { return false };
    let started = ui.now();
    loop {
        if loose_signature(ui).as_ref() == Some(before) {
            return true;
        }
        if ui.now().duration_since(started) >= LIST_SETTLE_MAX {
            return false;
        }
        ui.pause();
    }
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
    // Through an empty query when the original results read like this call's (the same people
    // found by both queries), so the original list is seen back before its scroll is restored.
    let observed = ui.field_value(&field)? == query || apply_search(ui, &field, query, true)?;
    let fields = ui.search_fields()?;
    Ok((fields.len() == 1 && ui.field_value(&fields[0])? == query, observed))
}

/// Runs `steps`, then puts back the menu, the Friends search, the list's scroll position and the
/// pane, and adds what was restored to the report (`query`/`friendName` are added by callers).
fn with_restore<U: FriendChatUi>(
    ui: &mut U,
    steps: impl FnOnce(&mut U, &mut Touched<U::El>) -> Result<Map<String, Value>>,
) -> Result<Map<String, Value>> {
    let mut touched = Touched::default();
    let outcome = steps(ui, &mut touched);
    ui.begin_cleanup();
    let restore = restore_friend_ui(ui, &touched);
    let mut out = match outcome {
        Ok(m) => m,
        Err(KaxError::Blocked(reason)) => blocked_map(&reason),
        Err(e) => return Err(e),
    };
    for (k, v) in restore {
        out.insert(k, v);
    }
    Ok(out)
}

/// Lists the Friends list (macOS `friends`): with a `query`, the app's own friend search results
/// (partial, case-insensitive matches as the app finds them; the user's own profile is not
/// searched), without one, the whole list with its sections and the user's own profile rows.
/// Read only: rows are read through AX without scrolling, nothing is pressed, and the pane,
/// search field, query and scroll position are put back.
pub fn list_friends_flow<U: FriendChatUi>(
    ui: &mut U,
    query: &str,
    limit: usize,
) -> Result<Map<String, Value>> {
    let mut out = with_restore(ui, |ui, touched| list_friends_steps(ui, touched, query, limit))?;
    out.insert("query".to_string(), json!(query));
    Ok(out)
}

fn list_friends_steps<U: FriendChatUi>(
    ui: &mut U,
    touched: &mut Touched<U::El>,
    query: &str,
    limit: usize,
) -> Result<Map<String, Value>> {
    enter_friends_pane(ui, touched)?;
    let field = prepare_friend_search(ui, touched, query)?;

    let (count, rows) = ui.friend_row_sample(MAX_LISTED_ROWS)?;
    let mut listing = FriendListing::new(limit);
    let mut seen = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        ui.budget()?;
        let facts = ui.row_facts(row);
        seen.push(facts.clone());
        if !listing.push(i, facts) {
            seen.pop();
            break;
        }
    }
    if listing.person_rows > 0 && listing.items.is_empty() {
        return Err(KaxError::blocked("friend_list_layout_unknown"));
    }
    // The list must be the one asked for: a search shows one untitled header (also with no
    // results), the whole list only titled sections. Anything else is another list still on
    // screen (the whole list before a query applied, or a list still loading).
    let shows_search = listing.titled_headers == 0 && listing.untitled_headers == 1;
    let right_list = if query.is_empty() { listing.untitled_headers == 0 } else { shows_search };
    if !right_list {
        return Err(KaxError::blocked("friend_search_not_observed"));
    }
    // And it must still be that list: same query, same rows (count, row elements, and the facts
    // of every row read).
    let query_now = match &field {
        Some(f) => ui.field_value(f).ok(),
        None => ui.search_fields()?.is_empty().then(String::new),
    };
    if query_now.as_deref() != Some(query) || !same_rows(ui, count, &rows, &seen)? {
        return Err(KaxError::blocked("friend_list_changed_during_read"));
    }
    let search_count = listing.result_count();

    let truncated = listing.truncated || count > rows.len();
    let mut m = Map::new();
    m.insert("status".to_string(), json!("ok"));
    m.insert("total".to_string(), json!(listing.items.len()));
    m.insert("listRowCount".to_string(), json!(count));
    m.insert("truncated".to_string(), json!(truncated));
    m.insert("unreadableRows".to_string(), json!(listing.unreadable_rows));
    if query.is_empty() {
        m.insert("sections".to_string(), json!(listing.sections));
        m.insert("otherRows".to_string(), json!(listing.other_rows));
    } else {
        m.insert("searchResultCount".to_string(), json!(search_count));
    }
    // Complete: every row read, each person row named, and a search's own count agrees.
    let complete = !truncated
        && listing.unreadable_rows.is_empty()
        && (query.is_empty() || search_count == Some(listing.person_rows as i64));
    m.insert("complete".to_string(), json!(complete));
    m.insert("items".to_string(), Value::Array(listing.items));
    Ok(m)
}

/// The list still has `count` rows, the same row elements at the same places, and every row read
/// (`seen`) reads the same again (a row element can stay while its content is replaced).
fn same_rows<U: FriendChatUi>(
    ui: &mut U,
    count: usize,
    rows: &[U::El],
    seen: &[FriendRowFacts],
) -> Result<bool> {
    let (count_now, rows_now) = ui.friend_row_sample(rows.len())?;
    if count_now != count
        || rows_now.len() != rows.len()
        || rows.iter().zip(&rows_now).any(|(a, b)| !ui.same(a, b))
    {
        return Ok(false);
    }
    for i in 0..seen.len() {
        ui.budget()?;
        if ui.row_facts(&rows_now[i]) != seen[i] {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The listing of `rows` when they are a search's complete results (see
/// [`FriendListing::is_complete_search`]), `None` otherwise.
fn complete_search<U: FriendChatUi>(ui: &mut U, rows: &[U::El]) -> Result<Option<FriendListing>> {
    let mut listing = FriendListing::new(MAX_FRIEND_ROWS);
    for (i, row) in rows.iter().enumerate() {
        ui.budget()?;
        let facts = ui.row_facts(row);
        listing.push(i, facts);
    }
    Ok(listing.is_complete_search().then_some(listing))
}

/// The profile thumbnail of the friend named exactly `name`, as the Friends list shows it (macOS
/// `friend_avatar`): searches the name like `open_friend_chat`, requires exactly one friend row
/// with that name, crops its thumbnail from a capture of the main window and checks the row is
/// still that friend afterwards. Nothing is pressed (no profile popover); the pane, search and
/// scroll position are put back.
pub fn friend_avatar_flow<U: FriendChatUi>(ui: &mut U, name: &str) -> Result<Map<String, Value>> {
    let mut out = with_restore(ui, |ui, touched| friend_avatar_steps(ui, touched, name))?;
    out.insert("friendName".to_string(), json!(name));
    Ok(out)
}

fn friend_avatar_steps<U: FriendChatUi>(
    ui: &mut U,
    touched: &mut Touched<U::El>,
    name: &str,
) -> Result<Map<String, Value>> {
    if name.is_empty() {
        return Err(KaxError::blocked("exact_friend_name_required"));
    }
    enter_friends_pane(ui, touched)?;
    let field = prepare_friend_search(ui, touched, name)?
        .ok_or_else(|| KaxError::blocked("search_field_not_unique"))?;
    let rows = ui.friend_rows()?;
    if rows.len() > MAX_FRIEND_ROWS {
        return Err(KaxError::blocked("friend_list_limit"));
    }
    // All results must be there (the header's count of people, every one named): a homonym
    // still loading must not leave one friend looking unique.
    if complete_search(ui, &rows)?.is_none() {
        return Err(KaxError::blocked("friend_search_incomplete"));
    }
    let cell = match select_friend_cell(ui, &rows, name) {
        Err(KaxError::Blocked(reason)) if reason == "friend_not_found" => {
            return Ok(not_found_with_candidates(ui, &rows));
        }
        other => other?,
    };
    let mut m = ui.capture_friend_avatar(&cell)?;
    // The picture must be the one of the row chosen. Decided from one reading of the list taken
    // after the capture: same query, still the complete results, exactly one friend named
    // `name` in them, and that friend's row holds the same cell.
    let changed = || KaxError::blocked("friend_list_changed");
    if ui.field_value(&field)? != name {
        return Err(changed());
    }
    let rows_now = ui.friend_rows()?;
    let listing = complete_search(ui, &rows_now)?.ok_or_else(changed)?;
    let named: Vec<usize> = listing
        .items
        .iter()
        .filter(|item| item["name"] == name)
        .filter_map(|item| item["rowIndex"].as_u64())
        .map(|i| i as usize)
        .collect();
    let [index] = named.as_slice() else {
        return Err(changed());
    };
    let cells = ui.cells(&rows_now[*index]);
    if !matches!(cells.as_slice(), [c] if ui.same(c, &cell))
        || ui.display_names(&cell) != [name.to_string()]
    {
        return Err(changed());
    }
    m.insert("status".to_string(), json!("ok"));
    Ok(m)
}
