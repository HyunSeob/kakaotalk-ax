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
}

impl FakeApp {
    fn new(friends: &[&str]) -> Self {
        Self {
            pane: Pane::Chats,
            search: None,
            friends: friends.iter().map(|s| s.to_string()).collect(),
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
        }
    }

    /// Friends shown by the outline: filtered by the search text when it is open.
    fn shown(&self) -> Vec<String> {
        match &self.search {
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
        Ok((0..self.windows.len()).map(El::Window).collect())
    }
    fn is_main(&mut self, window: &El) -> bool {
        matches!(window, El::Window(i) if self.windows[*i].main)
    }
    fn title(&mut self, window: &El) -> String {
        match window {
            El::Window(i) => self.windows[*i].title.clone(),
            _ => String::new(),
        }
    }
    fn same(&self, a: &El, b: &El) -> bool {
        a == b
    }
    fn current_pane(&mut self) -> Option<Pane> {
        Some(self.pane)
    }
    fn switch_pane(&mut self, pane: Pane) -> Result<()> {
        self.pane = pane;
        Ok(())
    }
    fn search_fields(&mut self) -> Result<Vec<El>> {
        Ok(if self.pane == Pane::Friends && self.search.is_some() {
            vec![El::Field]
        } else {
            vec![]
        })
    }
    fn field_value(&mut self, _field: &El) -> String {
        self.search.clone().unwrap_or_default()
    }
    fn open_search(&mut self) -> Result<El> {
        self.search.get_or_insert_with(String::new);
        Ok(El::Field)
    }
    fn set_search(&mut self, _field: &El, value: &str) -> Result<()> {
        if self.search.is_none() {
            return Err(KaxError::blocked("search_text_edit_failed"));
        }
        self.search = Some(value.to_string());
        Ok(())
    }
    fn close_search(&mut self) -> Result<()> {
        self.search = None;
        Ok(())
    }
    fn friend_rows(&mut self) -> Result<Vec<El>> {
        let mut rows = vec![El::HeaderRow];
        rows.extend((0..self.shown().len()).map(El::Row));
        Ok(rows)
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
            El::Cell(i) if !self.unlabelled => vec![self.shown()[*i].clone()],
            _ => vec![],
        }
    }
    fn actions(&mut self, el: &El) -> Vec<String> {
        match el {
            El::Cell(_) => vec!["AXShowMenu".into()],
            _ => vec![],
        }
    }
    fn menus(&mut self, cell: &El) -> Vec<El> {
        match (cell, self.open_menu) {
            (El::Cell(i), Some(open)) if *i == open => vec![El::Menu(open)],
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
            (El::Cell(i), "AXShowMenu") => self.open_menu = Some(*i),
            (El::Menu(_), "AXCancel") => self.open_menu = None,
            (El::Item(cell, i), "AXPress") => {
                let title = self.menu[*i].0.clone();
                self.pressed.push(title.clone());
                self.open_menu = None;
                if title == "채팅하기" {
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
                        self.focused = self.windows.len() - 1;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn focus_main(&mut self) -> Result<()> {
        self.focused = 0;
        Ok(())
    }
    fn focused_window(&mut self) -> Option<El> {
        Some(El::Window(self.focused))
    }
    fn has_composer(&mut self, _window: &El) -> Result<bool> {
        Ok(true)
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
    let mut app = FakeApp::new(&["이동학"]);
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
    // One new window: accepted even before it is focused.
    assert_eq!(
        resolve_friend_chat_window(&[1], &[1, 2], Some(&0), same).unwrap(),
        Some((2, false))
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
