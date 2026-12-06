//! Synthetic-app tests for `open_friend_chat` (macOS Friends list → 1:1 chat window).

use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::macos_friend_chat::{
    open_friend_chat_flow, resolve_friend_chat_window, FriendChatUi, Pane,
};

const MENU: &[(&str, bool)] = &[
    ("채팅하기", true),
    ("", false),
    ("보이스톡", true),
    ("페이스톡", true),
    ("", false),
    ("프로필 보기", true),
    ("숨김", true),
    ("삭제", true),
    ("차단", true),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum El {
    Window(usize),
    Field,
    HeaderRow,
    HeaderCell,
    Row(usize),
    Cell(usize),
    Menu(usize),
    Item(usize, usize),
}

struct Win {
    title: String,
    main: bool,
    /// The friend whose 1:1 chat this window is (`None`: another room).
    friend: Option<String>,
}

struct FakeApp {
    pane: Pane,
    /// `None`: the Friends search field is closed.
    search: Option<String>,
    friends: Vec<String>,
    menu: Vec<(String, bool)>,
    open_menu: Option<usize>,
    windows: Vec<Win>,
    focused: usize,
    /// Title the app gives a newly opened 1:1 window (default: the friend's name).
    opened_title: Option<String>,
    /// Friend rows show no `Display Name` label (unknown layout).
    unlabelled: bool,
    pressed: Vec<String>,
    ticks: u64,
    base: Instant,
    /// Positions (in the shown list) whose name label cannot be read.
    unreadable_rows: Vec<usize>,
    /// The next N pane reads fail.
    pane_read_failures: usize,
    /// The next N search text reads fail.
    field_read_failures: usize,
    /// A new query shows its results only this many polls after it was set.
    search_delay_ticks: u64,
    search_set_at: Option<u64>,
    /// The query whose results the list shows while a newer one is still pending.
    displayed: Option<String>,
    /// A window with this title (another room) appears when the search changes.
    window_on_search: Option<String>,
    /// Pressing "채팅하기" does nothing.
    press_noop: bool,
    /// A new chat window does not take the focus.
    no_focus_on_open: bool,
    /// The shown order flips when the main window is focused / when the menu opens.
    swap_on_focus: bool,
    swap_on_menu: bool,
    /// Pressing a menu item fails (menu stays open).
    fail_press: bool,
    /// Rows the call may still scan before its budget is spent.
    budget_left: Option<usize>,
    /// A group room with this title opens and takes the focus when the context menu is shown.
    window_on_menu: Option<String>,
    /// Titles of these windows cannot be read.
    unreadable_titles: Vec<usize>,
    /// Closing the search (during the restore) closes the friend's window and opens a group room
    /// with the same title.
    swap_window_on_close_search: bool,
    /// The next N reads of the header's text fields fail.
    field_list_failures: usize,
    /// The next N reads of the friend list fail.
    list_read_failures: usize,
    /// Once a menu is shown, the cell lists it only this many times (then its children can no
    /// longer be read, while the menu stays open).
    menu_reads: Option<usize>,
    menu_reads_left: usize,
    /// The window list cannot be read once a context menu is shown.
    windows_fail_with_menu: bool,
    /// Closing the search (during the restore) opens a group room titled like the friend.
    room_on_close_search: bool,
    /// The next N looks for the search field miss an open one.
    field_misses: usize,
    /// After the restore, the friend's window gets the focus back only on the second look, and a
    /// group room titled like the friend opens at that moment.
    late_focus_with_room: bool,
    late_focus_looks: u32,
    restored: bool,
}

impl FakeApp {
    fn new(friends: &[&str]) -> Self {
        Self {
            pane: Pane::Chats,
            search: None,
            // A real Friends list always has more people than one search result, so the list
            // visibly changes when a query is set; one unrelated friend stands in for them.
            friends: friends
                .iter()
                .map(|s| s.to_string())
                .chain(std::iter::once("가나다".to_string()))
                .collect(),
            menu: MENU.iter().map(|(t, e)| (t.to_string(), *e)).collect(),
            open_menu: None,
            windows: vec![Win {
                title: "카카오톡".into(),
                main: true,
                friend: None,
            }],
            focused: 0,
            opened_title: None,
            unlabelled: false,
            pressed: Vec::new(),
            ticks: 0,
            base: Instant::now(),
            unreadable_rows: Vec::new(),
            pane_read_failures: 0,
            field_read_failures: 0,
            search_delay_ticks: 0,
            search_set_at: None,
            displayed: None,
            window_on_search: None,
            press_noop: false,
            no_focus_on_open: false,
            swap_on_focus: false,
            swap_on_menu: false,
            fail_press: false,
            budget_left: None,
            window_on_menu: None,
            unreadable_titles: Vec::new(),
            swap_window_on_close_search: false,
            field_list_failures: 0,
            list_read_failures: 0,
            menu_reads: None,
            menu_reads_left: usize::MAX,
            windows_fail_with_menu: false,
            room_on_close_search: false,
            field_misses: 0,
            late_focus_with_room: false,
            late_focus_looks: 0,
            restored: false,
        }
    }

    /// Friends shown by the outline: filtered by the search text when it is open.
    fn search_pending(&self) -> bool {
        self.search_set_at
            .is_some_and(|at| self.ticks - at < self.search_delay_ticks)
    }

    fn shown(&self) -> Vec<String> {
        let search = if self.search_pending() {
            &self.displayed
        } else {
            &self.search
        };
        match search {
            Some(q) if !q.is_empty() => self
                .friends
                .iter()
                .filter(|f| f.contains(q.as_str()))
                .cloned()
                .collect(),
            _ => self.friends.clone(),
        }
    }

    fn add_window(&mut self, title: &str, friend: Option<&str>) {
        self.windows.push(Win {
            title: title.into(),
            main: false,
            friend: friend.map(String::from),
        });
    }

    fn chat_titles(&self) -> Vec<&str> {
        self.windows
            .iter()
            .filter(|w| !w.main)
            .map(|w| w.title.as_str())
            .collect()
    }
}

impl FriendChatUi for FakeApp {
    type El = El;

    fn windows(&mut self) -> Result<Vec<El>> {
        if self.windows_fail_with_menu && self.open_menu.is_some() {
            return Err(KaxError::blocked("windows_unavailable"));
        }
        Ok((0..self.windows.len()).map(El::Window).collect())
    }
    fn is_main(&mut self, window: &El) -> bool {
        matches!(window, El::Window(i) if self.windows[*i].main)
    }
    fn title(&mut self, window: &El) -> Result<String> {
        match window {
            El::Window(i) if self.unreadable_titles.contains(i) => {
                Err(KaxError::blocked("window_title_unavailable"))
            }
            El::Window(i) => Ok(self.windows[*i].title.clone()),
            _ => Ok(String::new()),
        }
    }
    fn same(&self, a: &El, b: &El) -> bool {
        a == b
    }
    fn current_pane(&mut self) -> Option<Pane> {
        if self.pane_read_failures > 0 {
            self.pane_read_failures -= 1;
            return None;
        }
        Some(self.pane)
    }
    fn switch_pane(&mut self, pane: Pane) -> Result<()> {
        self.pane = pane;
        Ok(())
    }
    fn search_fields(&mut self) -> Result<Vec<El>> {
        if self.field_list_failures > 0 {
            self.field_list_failures -= 1;
            return Err(KaxError::blocked("search_field_state_unreadable"));
        }
        if self.field_misses > 0 {
            self.field_misses -= 1;
            return Ok(vec![]);
        }
        Ok(if self.pane == Pane::Friends && self.search.is_some() {
            vec![El::Field]
        } else {
            vec![]
        })
    }
    fn field_value(&mut self, _field: &El) -> Result<String> {
        if self.field_read_failures > 0 {
            self.field_read_failures -= 1;
            return Err(KaxError::blocked("search_value_unavailable"));
        }
        Ok(self.search.clone().unwrap_or_default())
    }
    fn open_search(&mut self) -> Result<(El, bool)> {
        let opened = self.search.is_none();
        self.search.get_or_insert_with(String::new);
        Ok((El::Field, opened))
    }
    fn set_search(&mut self, _field: &El, value: &str) -> Result<()> {
        if self.search.is_none() {
            return Err(KaxError::blocked("search_text_edit_failed"));
        }
        // Until the new query applies, the list keeps showing what it showed (a query replaced
        // before it applied never shows at all).
        if !self.search_pending() {
            self.displayed = self.search.clone();
        }
        self.search = Some(value.to_string());
        self.search_set_at = Some(self.ticks);
        if let Some(t) = self.window_on_search.take() {
            self.add_window(&t, None);
        }
        Ok(())
    }
    fn close_search(&mut self) -> Result<()> {
        self.search = None;
        self.restored = true;
        if self.room_on_close_search {
            self.room_on_close_search = false;
            if let Some(w) = self.windows.iter().find(|w| w.friend.is_some()) {
                let title = w.title.clone();
                self.add_window(&title, None);
            }
        }
        if self.swap_window_on_close_search {
            self.swap_window_on_close_search = false;
            if let Some(pos) = self.windows.iter().position(|w| w.friend.is_some()) {
                // Window indices are the identities: the friend's slot gets another room and the
                // same-named group room is a different (new) window.
                let title = std::mem::replace(&mut self.windows[pos].title, "다른 방".into());
                self.windows[pos].friend = None;
                self.add_window(&title, None);
                self.focused = self.windows.len() - 1;
            }
        }
        Ok(())
    }
    fn friend_rows(&mut self) -> Result<Vec<El>> {
        if self.list_read_failures > 0 {
            self.list_read_failures -= 1;
            return Err(KaxError::blocked("friend_rows_unavailable"));
        }
        let mut rows = vec![El::HeaderRow];
        rows.extend((0..self.shown().len()).map(El::Row));
        if rows.len() > kakaotalk_ax::macos_friend_chat::MAX_FRIEND_ROWS {
            return Err(KaxError::blocked("friend_list_limit"));
        }
        Ok(rows)
    }
    fn friend_row_sample(&mut self, n: usize) -> Result<(usize, Vec<El>)> {
        if self.list_read_failures > 0 {
            self.list_read_failures -= 1;
            return Err(KaxError::blocked("friend_rows_unavailable"));
        }
        let count = self.shown().len() + 1;
        let mut rows = vec![El::HeaderRow];
        rows.extend((0..self.shown().len()).map(El::Row));
        rows.truncate(n);
        Ok((count, rows))
    }
    fn row_signature(&mut self, row: &El) -> Result<String> {
        match row {
            El::HeaderRow => Ok("0:".into()),
            // A label without a value reads fine as an empty name.
            El::Row(i) if self.unreadable_rows.contains(i) => Ok("1:".into()),
            El::Row(i) => Ok(format!("1:{}", self.shown()[*i])),
            _ => Err(KaxError::blocked("friend_rows_unavailable")),
        }
    }
    fn row_level(&mut self, row: &El) -> Option<i64> {
        match row {
            El::HeaderRow => Some(0),
            El::Row(_) => Some(1),
            _ => None,
        }
    }
    fn cells(&mut self, row: &El) -> Vec<El> {
        match row {
            El::HeaderRow => vec![El::HeaderCell],
            El::Row(i) => vec![El::Cell(*i)],
            _ => vec![],
        }
    }
    fn display_names(&mut self, cell: &El) -> Vec<String> {
        match cell {
            El::Cell(i) if !self.unlabelled && !self.unreadable_rows.contains(i) => {
                vec![self.shown()[*i].clone()]
            }
            _ => vec![],
        }
    }
    fn actions(&mut self, el: &El) -> Vec<String> {
        match el {
            El::Cell(_) => vec!["AXShowMenu".into()],
            _ => vec![],
        }
    }
    fn menu_shown(&mut self, menu: &El) -> bool {
        matches!(menu, El::Menu(i) if self.open_menu == Some(*i))
    }
    fn menus(&mut self, cell: &El) -> Vec<El> {
        match (cell, self.open_menu) {
            (El::Cell(i), Some(open)) if *i == open && self.menu_reads_left > 0 => {
                self.menu_reads_left -= 1;
                vec![El::Menu(open)]
            }
            _ => vec![],
        }
    }
    fn menu_items(&mut self, menu: &El) -> Vec<(El, String, bool)> {
        let El::Menu(cell) = menu else { return vec![] };
        self.menu
            .iter()
            .enumerate()
            .map(|(i, (t, e))| (El::Item(*cell, i), t.clone(), *e))
            .collect()
    }
    fn perform(&mut self, el: &El, action: &str) -> Result<()> {
        match (el, action) {
            (El::Cell(i), "AXShowMenu") => {
                self.open_menu = Some(*i);
                self.menu_reads_left = self.menu_reads.unwrap_or(usize::MAX);
                if let Some(t) = self.window_on_menu.take() {
                    self.add_window(&t, None);
                    self.focused = self.windows.len() - 1;
                }
                if self.swap_on_menu {
                    self.friends.reverse();
                }
            }
            (El::Item(..), "AXPress") if self.fail_press => {
                return Err(KaxError::blocked("ax_action_failed"));
            }
            (El::Menu(_), "AXCancel") => self.open_menu = None,
            (El::Item(cell, i), "AXPress") => {
                let title = self.menu[*i].0.clone();
                self.pressed.push(title.clone());
                self.open_menu = None;
                if title == "채팅하기" && !self.press_noop {
                    let friend = self.shown()[*cell].clone();
                    if let Some(pos) = self
                        .windows
                        .iter()
                        .position(|w| w.friend.as_deref() == Some(friend.as_str()))
                    {
                        self.focused = pos;
                    } else {
                        let t = self.opened_title.clone().unwrap_or_else(|| friend.clone());
                        self.add_window(&t, Some(&friend));
                        if !self.no_focus_on_open {
                            self.focused = self.windows.len() - 1;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn focus_main(&mut self) -> Result<()> {
        self.focused = 0;
        if self.swap_on_focus {
            self.friends.reverse();
        }
        Ok(())
    }
    fn focused_window(&mut self) -> Option<El> {
        if self.late_focus_with_room && self.restored {
            self.late_focus_looks += 1;
            match self.late_focus_looks {
                1 => return Some(El::Window(0)),
                2 => {
                    let title = self.windows[self.focused].title.clone();
                    self.add_window(&title, None);
                    self.late_focus_with_room = false;
                    return Some(El::Window(self.focused));
                }
                _ => {}
            }
        }
        Some(El::Window(self.focused))
    }
    fn has_composer(&mut self, _window: &El) -> Result<bool> {
        Ok(true)
    }
    fn budget(&mut self) -> Result<()> {
        match self.budget_left.as_mut() {
            Some(0) => Err(KaxError::blocked("accessibility_control_limit")),
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }
    fn begin_cleanup(&mut self) {
        self.budget_left = None;
    }
    fn now(&self) -> Instant {
        self.base + Duration::from_millis(50 * self.ticks)
    }
    fn pause(&mut self) {
        self.ticks += 1;
    }
}

fn run(app: &mut FakeApp, name: &str) -> Map<String, Value> {
    open_friend_chat_flow(app, name).expect("flow result")
}

#[test]
fn exactly_one_friend_opens_the_chat_and_restores_pane_and_closed_search() {
    let mut app = FakeApp::new(&["이동학", "이동은", "김철수"]);
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(out["windowTitle"], "이동학");
    assert_eq!(out["alreadyOpen"], false);
    assert_eq!(out["verifiedVia"], "friends_chat_menu");
    assert_eq!(out["friendName"], "이동학");
    assert_eq!(app.chat_titles(), vec!["이동학"]);
    // Only the chat item was ever pressed (never 숨김/삭제/차단).
    assert_eq!(app.pressed, vec!["채팅하기"]);
    // Restored: the Chats pane and a closed Friends search.
    assert_eq!(app.pane, Pane::Chats);
    assert_eq!(app.search, None);
    assert_eq!(out["friendSearchWasOpen"], false);
    assert_eq!(out["friendSearchRestored"], true);
    assert_eq!(out["startedPane"], "chats");
    assert_eq!(out["paneRestored"], true);
}

#[test]
fn homonym_friends_are_ambiguous_and_nothing_is_opened() {
    let mut app = FakeApp::new(&["이동학", "이동학", "김철수"]);
    app.pane = Pane::Friends;
    app.search = Some("이민섭".into());
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_name_ambiguous");
    assert!(app.pressed.is_empty());
    assert_eq!(app.open_menu, None);
    assert!(app.chat_titles().is_empty());
    // The previous query is put back; the pane was not switched.
    assert_eq!(app.search.as_deref(), Some("이민섭"));
    assert_eq!(out["friendSearchWasOpen"], true);
    assert_eq!(out["friendSearchRestored"], true);
    assert!(out.get("paneRestored").is_none());
}

#[test]
fn missing_friend_and_partial_names_are_not_found() {
    let mut app = FakeApp::new(&["이동학", "김철수"]);
    let out = run(&mut app, "박영희");
    assert_eq!(out["reason"], "friend_not_found");
    // Only an exact name counts: "이동" matches "이동학" in the app's search, not here.
    let out = run(&mut app, "이동");
    assert_eq!(out["reason"], "friend_not_found");
    assert!(app.pressed.is_empty() && app.chat_titles().is_empty());
    assert_eq!(app.pane, Pane::Chats);
    assert_eq!(app.search, None);
    assert_eq!(out["friendSearchRestored"], true);
    assert_eq!(out["paneRestored"], true);
}

#[test]
fn unknown_list_layout_is_not_reported_as_a_missing_friend() {
    let mut app = FakeApp::new(&["이동학", "김철수"]);
    app.unlabelled = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "friend_list_layout_unknown");
    assert!(app.pressed.is_empty());
}

#[test]
fn open_search_with_a_query_and_the_friends_pane_are_left_as_they_were() {
    let mut app = FakeApp::new(&["이동학", "이민섭"]);
    app.pane = Pane::Friends;
    app.search = Some("이민섭".into());
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok");
    assert_eq!(app.pane, Pane::Friends);
    assert_eq!(app.search.as_deref(), Some("이민섭"));
    assert_eq!(out["friendSearchWasOpen"], true);
    assert_eq!(out["friendSearchRestored"], true);
    assert!(out.get("paneRestored").is_none());
}

#[test]
fn search_already_holding_the_name_is_not_rewritten() {
    let mut app = FakeApp::new(&["이동학"]);
    app.pane = Pane::More;
    app.search = Some("이동학".into());
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok");
    assert_eq!(app.search.as_deref(), Some("이동학"));
    assert_eq!(app.pane, Pane::More);
    assert_eq!(out["startedPane"], "more");
}

#[test]
fn an_already_open_friend_window_is_reported_as_already_open() {
    let mut app = FakeApp::new(&["이동학"]);
    app.add_window("이동학", Some("이동학"));
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok");
    assert_eq!(out["alreadyOpen"], true);
    assert_eq!(app.chat_titles(), vec!["이동학"]);
}

#[test]
fn a_window_with_another_title_is_not_accepted() {
    let mut app = FakeApp::new(&["이동학"]);
    app.opened_title = Some("동학이와의 대화".into());
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_chat_title_mismatch");
    assert_eq!(out["openedWindowTitle"], "동학이와의 대화");
    assert_eq!(out["windowOpened"], true);
    // State is restored even on this path.
    assert_eq!(app.pane, Pane::Chats);
    assert_eq!(app.search, None);
    assert_eq!(out["friendSearchRestored"], true);
}

#[test]
fn a_same_titled_room_window_makes_the_new_window_ambiguous() {
    let mut app = FakeApp::new(&["이동학"]);
    // A group room someone named after the friend, already open.
    app.add_window("이동학", None);
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "target_room_window_ambiguous");
}

#[test]
fn a_menu_without_the_chat_item_is_cancelled_and_nothing_pressed() {
    let mut app = FakeApp::new(&["이동학"]);
    app.menu = vec![("프로필 보기".into(), true), ("차단".into(), true)];
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "friend_chat_menu_item_not_unique");
    assert_eq!(app.open_menu, None, "menu left open");
    assert!(app.pressed.is_empty());
    assert_eq!(app.search, None);

    // A disabled chat item does not count either.
    let mut app = FakeApp::new(&["이동학"]);
    app.menu[0].1 = false;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "friend_chat_menu_item_not_unique");
}

#[test]
fn empty_name_is_rejected_before_touching_the_ui() {
    let mut app = FakeApp::new(&["이동학"]);
    let out = run(&mut app, "");
    assert_eq!(out["reason"], "exact_friend_name_required");
    assert_eq!(app.pane, Pane::Chats);
    assert!(out.get("paneRestored").is_none());
}

#[test]
fn resolving_the_opened_window() {
    let same = |a: &u32, b: &u32| a == b;
    // One new window: accepted once it has the focus, not before.
    assert_eq!(
        resolve_friend_chat_window(&[1], &[1, 2], Some(&2), same).unwrap(),
        Some((2, false))
    );
    assert_eq!(
        resolve_friend_chat_window(&[1], &[1, 2], Some(&0), same).unwrap(),
        None
    );
    // No new window, focus moved to an existing chat: already open.
    assert_eq!(
        resolve_friend_chat_window(&[1], &[1], Some(&1), same).unwrap(),
        Some((1, true))
    );
    // Focus still on the main window: keep waiting.
    assert_eq!(
        resolve_friend_chat_window(&[1], &[1], Some(&0), same).unwrap(),
        None
    );
    // Two new windows: ambiguous.
    let err = resolve_friend_chat_window(&[], &[1, 2], None, same).unwrap_err();
    assert!(matches!(err, KaxError::Blocked(ref r) if r == "target_room_window_ambiguous"));
}

// --- Regression tests for the review findings ---------------------------------------------

#[test]
fn an_unreadable_row_blocks_instead_of_hiding_a_homonym() {
    let mut app = FakeApp::new(&["이동학", "이동학"]);
    app.unreadable_rows = vec![1];
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "friend_row_unreadable");
    assert!(app.pressed.is_empty() && app.chat_titles().is_empty());
    assert_eq!(app.search, None);
    assert_eq!(app.pane, Pane::Chats);
}

#[test]
fn a_window_that_appeared_before_the_press_is_never_taken_for_the_friend() {
    let mut app = FakeApp::new(&["이동학"]);
    // A group room named like the friend opens while the search runs; the menu press does nothing.
    app.window_on_search = Some("이동학".into());
    app.press_noop = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "opened_window_not_observed");
    assert!(out.get("verifiedVia").is_none());
}

#[test]
fn a_new_window_that_never_takes_the_focus_is_reported_not_accepted() {
    let mut app = FakeApp::new(&["이동학"]);
    app.no_focus_on_open = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "opened_window_not_focused");
    assert_eq!(out["openedWindowTitle"], "이동학");
    assert_eq!(out["windowOpened"], true);
}

#[test]
fn the_friend_is_chosen_after_focusing_so_a_reorder_on_focus_does_not_misdirect() {
    let mut app = FakeApp::new(&["이동", "이동학"]);
    app.swap_on_focus = true;
    let out = run(&mut app, "이동");
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(app.windows.last().unwrap().friend.as_deref(), Some("이동"));
}

#[test]
fn a_list_change_between_menu_and_press_presses_nothing_and_closes_the_menu() {
    let mut app = FakeApp::new(&["이동", "이동학"]);
    app.swap_on_menu = true;
    let out = run(&mut app, "이동");
    assert_eq!(out["reason"], "friend_list_changed");
    assert!(app.pressed.is_empty() && app.chat_titles().is_empty());
    assert_eq!(app.open_menu, None);
    assert_eq!(out["menuClosed"], true);
    assert_eq!(app.search, None);
}

#[test]
fn an_unreadable_query_is_not_overwritten() {
    let mut app = FakeApp::new(&["이동학"]);
    app.pane = Pane::Friends;
    app.search = Some("김철수".into());
    app.field_read_failures = 1;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "search_value_unavailable");
    assert_eq!(app.search.as_deref(), Some("김철수"));
    assert!(out.get("friendSearchRestored").is_none());
}

#[test]
fn search_results_that_never_show_up_are_not_reported_as_a_missing_friend() {
    let mut app = FakeApp::new(&["이동학", "이민섭"]);
    app.pane = Pane::Friends;
    app.search = Some("이민섭".into());
    // Results arrive after 3.5 s; the wait gives up at 3 s.
    app.search_delay_ticks = 70;
    let out = run(&mut app, "이동학");
    assert_eq!(
        out["reason"], "friend_search_not_observed",
        "{out:?} ticks={}",
        app.ticks
    );
    assert!(app.pressed.is_empty());
    assert_eq!(app.search.as_deref(), Some("이민섭"));
    assert_eq!(out["friendSearchRestored"], true);
}

#[test]
fn a_failed_press_leaves_no_menu_open() {
    let mut app = FakeApp::new(&["이동학"]);
    app.fail_press = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "ax_action_failed");
    assert_eq!(app.open_menu, None);
    assert_eq!(out["menuClosed"], true);
    assert!(app.chat_titles().is_empty());
    assert_eq!(app.search, None);
    assert_eq!(app.pane, Pane::Chats);
}

#[test]
fn an_unknown_starting_pane_changes_nothing() {
    let mut app = FakeApp::new(&["이동학"]);
    app.pane = Pane::More;
    app.pane_read_failures = 1;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "pane_unknown");
    assert_eq!(app.pane, Pane::More);
    assert_eq!(app.search, None);
    assert!(out.get("paneRestored").is_none());
}

#[test]
fn a_spent_budget_still_puts_the_ui_back() {
    let mut app = FakeApp::new(&["이동학", "김철수"]);
    app.pane = Pane::Chats;
    app.budget_left = Some(1);
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "accessibility_control_limit");
    assert_eq!(app.pane, Pane::Chats);
    assert_eq!(app.search, None);
    assert_eq!(out["friendSearchRestored"], true);
    assert_eq!(out["paneRestored"], true);
}

#[test]
fn back_to_back_calls_with_a_slow_search_both_work() {
    let mut app = FakeApp::new(&["이동학", "이민섭"]);
    app.pane = Pane::Friends;
    app.search = Some("이민섭".into());
    // Each query shows its results one second after it is set.
    app.search_delay_ticks = 20;
    let first = run(&mut app, "이동학");
    assert_eq!(first["status"], "ok", "{first:?}");
    assert_eq!(first["friendSearchRestored"], true);
    // Right away again: the restored query's results must already be shown.
    let second = run(&mut app, "이동학");
    assert_eq!(second["status"], "ok", "{second:?}");
    assert_eq!(second["alreadyOpen"], true);
    assert_eq!(app.search.as_deref(), Some("이민섭"));
}

// --- Regression tests for the second review -----------------------------------------------

#[test]
fn a_same_named_room_opening_while_the_menu_is_up_blocks_the_press() {
    let mut app = FakeApp::new(&["이동학"]);
    app.window_on_menu = Some("이동학".into());
    app.press_noop = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "windows_changed_before_press");
    assert!(app.pressed.is_empty());
    assert_eq!(app.open_menu, None);
    assert_eq!(app.search, None);
}

#[test]
fn an_unreadable_title_of_another_window_blocks_instead_of_hiding_a_duplicate() {
    let mut app = FakeApp::new(&["이동학"]);
    // A group room with the friend's name whose title cannot be read.
    app.add_window("이동학", None);
    app.unreadable_titles = vec![1];
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "window_title_unavailable");
}

#[test]
fn a_window_swapped_while_restoring_is_not_reported_as_the_friend() {
    let mut app = FakeApp::new(&["이동학"]);
    app.swap_window_on_close_search = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "opened_window_changed");
    assert_eq!(out["windowOpened"], true);
    assert!(out.get("verifiedVia").is_none());
    assert_eq!(app.search, None);
}

#[test]
fn an_unreadable_search_state_changes_nothing() {
    let mut app = FakeApp::new(&["이동학"]);
    app.pane = Pane::Friends;
    app.search = Some("김철수".into());
    app.field_list_failures = 1;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "search_field_state_unreadable");
    assert_eq!(app.search.as_deref(), Some("김철수"));
    assert!(out.get("friendSearchRestored").is_none());
}

#[test]
fn a_list_unreadable_before_the_search_blocks_instead_of_trusting_old_results() {
    let mut app = FakeApp::new(&["이동학", "이민섭"]);
    app.pane = Pane::Friends;
    app.search = Some("이민섭".into());
    app.list_read_failures = 30;
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "friend_search_not_observed", "{out:?}");
    assert!(app.pressed.is_empty());
    assert_eq!(app.search.as_deref(), Some("이민섭"));

    // A list that is unreadable only for a moment is waited for.
    let mut app = FakeApp::new(&["이동학", "이민섭"]);
    app.list_read_failures = 5;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok", "{out:?}");
}

#[test]
fn a_restore_whose_results_never_show_says_so() {
    let mut app = FakeApp::new(&["이동학", "이민섭"]);
    app.pane = Pane::Friends;
    app.search = Some("이민섭".into());
    let out = run(&mut app, "이동학");
    assert!(out.get("friendListRefreshObserved").is_none(), "{out:?}");

    let mut app = FakeApp::new(&["이동학", "이민섭"]);
    app.pane = Pane::Friends;
    app.search = Some("이민섭".into());
    app.search_delay_ticks = 70;
    let out = run(&mut app, "이동학");
    assert_eq!(out["friendSearchRestored"], true);
    assert_eq!(out["friendListRefreshObserved"], false, "{out:?}");
}

#[test]
fn a_menu_the_cell_no_longer_lists_is_still_closed() {
    let mut app = FakeApp::new(&["이동학"]);
    app.fail_press = true;
    app.menu_reads = Some(1);
    let out = run(&mut app, "이동학");
    assert_eq!(out["reason"], "ax_action_failed");
    assert_eq!(app.open_menu, None, "menu left open");
    assert_eq!(out["menuClosed"], true);
}

#[test]
fn a_previous_query_with_the_same_results_still_finds_the_friend() {
    // "이동" lists only 이동학, exactly what "이동학" lists.
    let mut app = FakeApp::new(&["이동학"]);
    app.pane = Pane::Friends;
    app.search = Some("이동".into());
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(app.search.as_deref(), Some("이동"));
    assert_eq!(out["friendSearchRestored"], true);
    // Putting "이동" back does not go through an empty query: the list never changes, so that
    // is reported as not observed (the text itself is back).
    assert_eq!(out["friendListRefreshObserved"], false);
    // And right away again.
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(out["alreadyOpen"], true);
}

// --- Regression tests for the third review ------------------------------------------------

#[test]
fn an_unreadable_window_list_right_before_the_press_blocks_it() {
    let mut app = FakeApp::new(&["이동학"]);
    app.windows_fail_with_menu = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "windows_unavailable");
    assert!(app.pressed.is_empty());
}

#[test]
fn a_same_named_room_opening_after_the_restore_is_not_reported_as_success() {
    let mut app = FakeApp::new(&["이동학"]);
    app.room_on_close_search = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "opened_window_changed");

    // The room appears only together with the focus coming back (a title check done once
    // before waiting for the focus would miss it).
    let mut app = FakeApp::new(&["이동학"]);
    app.late_focus_with_room = true;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "opened_window_changed");
}

#[test]
fn a_huge_unfiltered_list_still_lets_the_search_be_observed() {
    let mut names: Vec<String> = (0..1100).map(|i| format!("친구{i}")).collect();
    names.push("이동학".into());
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut app = FakeApp::new(&refs);
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(app.search, None);
}

// --- Regression tests for the fourth review -----------------------------------------------

#[test]
fn a_search_field_missed_by_the_first_look_keeps_its_query() {
    let mut app = FakeApp::new(&["이동학", "김철수"]);
    app.pane = Pane::Friends;
    app.search = Some("김철수".into());
    app.field_misses = 1;
    let out = run(&mut app, "이동학");
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(app.search.as_deref(), Some("김철수"));
    assert_eq!(out["friendSearchWasOpen"], true);
    assert_eq!(out["friendSearchRestored"], true);
}
