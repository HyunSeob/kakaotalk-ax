//! Synthetic-app tests for `friends` (macOS Friends list listing and search) and `friend_avatar`,
//! plus the `friend_not_found` candidates of `open_friend_chat`.

use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::macos_friend_chat::{
    friend_avatar_flow, list_friends_flow, open_friend_chat_flow, FriendChatUi, FriendListing,
    FriendRowFacts, Pane,
};

/// One row of the unfiltered Friends list.
#[derive(Debug, Clone)]
enum Entry {
    Header(&'static str, Option<&'static str>),
    /// A person row: name (`None`: the label cannot be read), status message, searchable.
    Person(Option<&'static str>, Option<&'static str>),
    /// A summary row without a menu ("채널 26").
    Summary(&'static str),
    /// The "updated friends" strip.
    Strip,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum El {
    Window(usize),
    Field,
    Row(usize),
    Cell(usize),
}

struct ListApp {
    pane: Pane,
    /// `None`: the Friends search field is closed.
    search: Option<String>,
    entries: Vec<Entry>,
    windows: usize,
    scroll: f64,
    ticks: u64,
    base: Instant,
    /// Every action performed (menus, presses): a listing performs none.
    performed: Vec<String>,
    /// The list gets one more friend after this many row reads.
    grow_after_reads: Option<usize>,
    reads: usize,
    captures: usize,
    /// The capture fails with this reason.
    capture_fails: Option<&'static str>,
    /// The list shows the results of this query (`None`: the whole list) whatever the search
    /// field holds: a list the app has not reloaded yet.
    frozen: Option<Option<String>>,
    /// Closing the search leaves its results on screen.
    freeze_on_close: bool,
    /// These two names swap places after this many row reads (same row count).
    swap_after_reads: Option<(usize, &'static str, &'static str)>,
    /// The search header shows this many more results than the rows listed.
    header_extra: usize,
    /// Rows (positions in the shown list) whose reads fail.
    unreliable: Vec<usize>,
    /// A friend with this name joins the list when the avatar is captured.
    homonym_on_capture: Option<&'static str>,
}

fn standard_entries() -> Vec<Entry> {
    vec![
        Entry::Header("내 기본프로필", None),
        Entry::Person(Some("이현섭"), Some("냉장고 채우기")),
        Entry::Header("업데이트한 친구", Some("3")),
        Entry::Strip,
        Entry::Header("생일인 친구", None),
        Entry::Summary("친구의 생일을 확인해 보세요. 3"),
        Entry::Header("즐겨찾기", Some("1")),
        Entry::Person(Some("이동학"), None),
        Entry::Header("채널", None),
        Entry::Summary("채널 26"),
        Entry::Header("친구", Some("4")),
        Entry::Person(Some("* mj *"), None),
        Entry::Person(Some("강수빈"), Some("🐭")),
        Entry::Person(Some("이동학"), None),
        Entry::Person(Some("MJ Kim"), Some("hello")),
    ]
}

impl ListApp {
    fn new(entries: Vec<Entry>) -> Self {
        Self {
            pane: Pane::Chats,
            search: None,
            entries,
            windows: 2,
            scroll: 0.0,
            ticks: 0,
            base: Instant::now(),
            performed: Vec::new(),
            grow_after_reads: None,
            reads: 0,
            captures: 0,
            capture_fails: None,
            frozen: None,
            freeze_on_close: false,
            swap_after_reads: None,
            header_extra: 0,
            unreliable: Vec::new(),
            homonym_on_capture: None,
        }
    }

    /// The rows the outline shows: a search shows one untitled header with the count and the
    /// matching people (case-insensitive, never the user's own profile or a favorite twice).
    fn shown(&self) -> Vec<Entry> {
        let query = match &self.frozen {
            Some(q) => q.clone(),
            None => self.search.clone(),
        };
        match query.as_deref() {
            Some(q) if !q.is_empty() => {
                let q = q.to_lowercase();
                let mut in_friends = false;
                let mut people = Vec::new();
                for e in &self.entries {
                    match e {
                        Entry::Header(t, _) => in_friends = *t == "친구",
                        Entry::Person(n, _) if in_friends => {
                            // An unreadable label still matches by the app's own name.
                            if n.is_none_or(|n| n.to_lowercase().contains(&q)) {
                                people.push(e.clone());
                            }
                        }
                        _ => {}
                    }
                }
                // A search without results shows its header without a count.
                if people.is_empty() {
                    return vec![Entry::Header("", None)];
                }
                let shown_count = people.len() + self.header_extra;
                let count: &'static str = Box::leak(shown_count.to_string().into_boxed_str());
                let mut rows = vec![Entry::Header("", Some(count))];
                rows.extend(people);
                rows
            }
            _ => self.entries.clone(),
        }
    }

    fn entry(&self, i: usize) -> Option<Entry> {
        self.shown().get(i).cloned()
    }
}

impl FriendChatUi for ListApp {
    type El = El;

    fn windows(&mut self) -> Result<Vec<El>> {
        Ok((0..self.windows).map(El::Window).collect())
    }
    fn is_main(&mut self, window: &El) -> bool {
        *window == El::Window(0)
    }
    fn title(&mut self, window: &El) -> Result<String> {
        Ok(if *window == El::Window(0) { "카카오톡".into() } else { "다른 방".into() })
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
        Ok(if self.pane == Pane::Friends && self.search.is_some() { vec![El::Field] } else { vec![] })
    }
    fn field_value(&mut self, _field: &El) -> Result<String> {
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
        if self.search.as_deref() != Some(value) {
            // A new query reloads the list from the top.
            self.scroll = 0.0;
        }
        self.search = Some(value.to_string());
        Ok(())
    }
    fn close_search(&mut self) -> Result<()> {
        if self.freeze_on_close {
            self.frozen = Some(self.search.clone());
        }
        if self.search.take().is_some_and(|q| !q.is_empty()) {
            self.scroll = 0.0;
        }
        Ok(())
    }
    fn friend_rows(&mut self) -> Result<Vec<El>> {
        Ok((0..self.shown().len()).map(El::Row).collect())
    }
    fn friend_row_sample(&mut self, n: usize) -> Result<(usize, Vec<El>)> {
        let count = self.shown().len();
        Ok((count, (0..count.min(n)).map(El::Row).collect()))
    }
    fn row_signature(&mut self, row: &El) -> Result<String> {
        let El::Row(i) = row else { return Err(KaxError::blocked("friend_rows_unavailable")) };
        // Like the live driver: a name label that reads empty fails the strict signature.
        match self.entry(*i) {
            Some(Entry::Person(None, _)) => Err(KaxError::blocked("friend_rows_unavailable")),
            e => Ok(format!("{e:?}")),
        }
    }
    fn row_level(&mut self, row: &El) -> Option<i64> {
        match row {
            El::Row(i) => match self.entry(*i)? {
                Entry::Header(..) => Some(0),
                _ => Some(1),
            },
            _ => None,
        }
    }
    fn cells(&mut self, row: &El) -> Vec<El> {
        match row {
            El::Row(i) => vec![El::Cell(*i)],
            _ => vec![],
        }
    }
    fn display_names(&mut self, cell: &El) -> Vec<String> {
        match cell {
            El::Cell(i) => match self.entry(*i) {
                Some(Entry::Person(Some(n), _)) => vec![n.to_string()],
                Some(Entry::Summary(t)) => vec![t.to_string()],
                _ => vec![],
            },
            _ => vec![],
        }
    }
    fn actions(&mut self, el: &El) -> Vec<String> {
        match el {
            El::Cell(i) => match self.entry(*i) {
                Some(Entry::Person(..)) | Some(Entry::Strip) => vec!["AXShowMenu".into()],
                _ => vec![],
            },
            _ => vec![],
        }
    }
    fn menus(&mut self, _cell: &El) -> Vec<El> {
        vec![]
    }
    fn menu_shown(&mut self, _menu: &El) -> bool {
        false
    }
    fn menu_items(&mut self, _menu: &El) -> Vec<(El, String, bool)> {
        vec![]
    }
    fn perform(&mut self, el: &El, action: &str) -> Result<()> {
        self.performed.push(format!("{el:?}:{action}"));
        Ok(())
    }
    fn focus_main(&mut self) -> Result<()> {
        self.performed.push("focus_main".into());
        Ok(())
    }
    fn focused_window(&mut self) -> Option<El> {
        Some(El::Window(0))
    }
    fn has_composer(&mut self, _window: &El) -> Result<bool> {
        Ok(true)
    }

    fn row_facts(&mut self, row: &El) -> FriendRowFacts {
        self.reads += 1;
        if self.grow_after_reads == Some(self.reads) {
            self.entries.push(Entry::Person(Some("새친구"), None));
        }
        if let Some((after, a, b)) = self.swap_after_reads {
            if after == self.reads {
                for e in &mut self.entries {
                    match e {
                        Entry::Person(n @ Some(_), _) if *n == Some(a) => *n = Some(b),
                        Entry::Person(n @ Some(_), _) if *n == Some(b) => *n = Some(a),
                        _ => {}
                    }
                }
            }
        }
        let El::Row(i) = row else { return FriendRowFacts::default() };
        if self.unreliable.contains(i) {
            // A failed read after the level: whatever else was read, the row is unreliable.
            let level = self.row_level(row);
            return FriendRowFacts { level, cells: 1, unreliable: true, ..FriendRowFacts::default() };
        }
        let Some(entry) = self.entry(*i) else { return FriendRowFacts::default() };
        let mut f = FriendRowFacts { cells: 1, ..FriendRowFacts::default() };
        match entry {
            Entry::Header(title, count) => {
                f.level = Some(0);
                f.texts = std::iter::once(title).chain(count).map(String::from).collect();
            }
            Entry::Person(name, status) => {
                f.level = Some(1);
                f.has_menu = true;
                f.name_labels = 1;
                f.names = name.map(String::from).into_iter().collect();
                f.status_message = status.map(String::from);
            }
            Entry::Summary(t) => {
                f.level = Some(1);
                f.name_labels = 1;
                f.names = vec![t.to_string()];
            }
            Entry::Strip => {
                f.level = Some(1);
                f.has_menu = true;
                f.has_nested_list = true;
            }
        }
        f
    }
    fn list_scroll(&mut self) -> Option<f64> {
        Some(self.scroll)
    }
    fn set_list_scroll(&mut self, value: f64) -> Result<()> {
        self.scroll = value;
        Ok(())
    }
    fn capture_friend_avatar(&mut self, cell: &El) -> Result<Map<String, Value>> {
        if let Some(reason) = self.capture_fails {
            return Err(KaxError::blocked(reason));
        }
        self.captures += 1;
        if let Some(name) = self.homonym_on_capture.take() {
            self.entries.push(Entry::Person(Some(name), None));
        }
        let El::Cell(i) = cell else { return Err(KaxError::blocked("friend_avatar_not_unique")) };
        let mut m = Map::new();
        m.insert("imageBase64".into(), json!(format!("png-of-row-{i}")));
        m.insert("width".into(), json!(80));
        Ok(m)
    }

    fn now(&self) -> Instant {
        self.base + Duration::from_millis(50 * self.ticks)
    }
    fn pause(&mut self) {
        self.ticks += 1;
    }
}

fn names(out: &Map<String, Value>) -> Vec<&str> {
    out["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap()).collect()
}

#[test]
fn a_search_returns_the_apps_partial_case_insensitive_matches_and_puts_everything_back() {
    let mut app = ListApp::new(standard_entries());
    app.scroll = 0.6;
    let out = list_friends_flow(&mut app, "mj", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(names(&out), vec!["* mj *", "MJ Kim"]);
    let first = &out["items"][0];
    assert_eq!(first["rowIndex"], 1);
    assert_eq!(first["isSelf"], false);
    assert_eq!(first["section"], Value::Null);
    assert_eq!(out["items"][1]["statusMessage"], "hello");
    assert_eq!(out["searchResultCount"], 2);
    assert_eq!(out["complete"], true);
    assert_eq!(out["query"], "mj");
    assert!(out.get("sections").is_none());
    // Read only: nothing performed, no window opened.
    assert!(app.performed.is_empty(), "{:?}", app.performed);
    assert_eq!(app.windows, 2);
    // Restored: pane, closed search and the list's scroll position.
    assert_eq!(app.pane, Pane::Chats);
    assert_eq!(app.search, None);
    assert_eq!(app.scroll, 0.6);
    assert_eq!(out["paneRestored"], true);
    assert_eq!(out["friendSearchWasOpen"], false);
    assert_eq!(out["friendSearchRestored"], true);
    assert_eq!(out["friendListScrollRestored"], true);

    // Upper case finds the same friends, as the app's search does.
    let out = list_friends_flow(&mut app, "MJ", 100).unwrap();
    assert_eq!(names(&out), vec!["* mj *", "MJ Kim"]);
}

#[test]
fn a_search_without_results_is_an_empty_complete_listing() {
    let mut app = ListApp::new(standard_entries());
    let out = list_friends_flow(&mut app, "장미자", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(out["total"], 0);
    assert_eq!(out["items"], json!([]));
    assert_eq!(out["listRowCount"], 1);
    assert_eq!(out["searchResultCount"], 0);
    assert_eq!(out["complete"], true);
    assert_eq!(app.search, None);
}

#[test]
fn the_whole_list_has_sections_the_users_profile_and_summary_rows_apart_from_friends() {
    let mut app = ListApp::new(standard_entries());
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    // The favorite is listed in both its sections.
    assert_eq!(names(&out), vec!["이현섭", "이동학", "* mj *", "강수빈", "이동학", "MJ Kim"]);
    let me = &out["items"][0];
    assert_eq!(me["isSelf"], true);
    assert_eq!(me["section"], "내 기본프로필");
    assert_eq!(me["statusMessage"], "냉장고 채우기");
    assert_eq!(out["items"][1]["section"], "즐겨찾기");
    assert_eq!(out["items"][2]["section"], "친구");
    assert_eq!(out["items"][2]["isSelf"], false);
    let titles: Vec<&Value> = out["sections"].as_array().unwrap().iter().map(|s| &s["title"]).collect();
    assert_eq!(titles, vec!["내 기본프로필", "업데이트한 친구", "생일인 친구", "즐겨찾기", "채널", "친구"]);
    assert_eq!(out["sections"][5]["count"], 4);
    let other = out["otherRows"].as_array().unwrap();
    assert_eq!(other.len(), 3);
    assert_eq!(other[0]["kind"], "nested_list");
    assert_eq!(other[1], json!({"rowIndex": 5, "section": "생일인 친구", "kind": "summary", "text": "친구의 생일을 확인해 보세요. 3"}));
    assert_eq!(other[2]["text"], "채널 26");
    assert_eq!(out["complete"], true);
    assert!(out.get("searchResultCount").is_none());
    // Nothing to change for an unfiltered list with the search closed.
    assert_eq!(out["friendSearchWasOpen"], false);
    assert!(out.get("friendListScrollRestored").is_none());
    assert!(app.performed.is_empty());
}

#[test]
fn an_unreadable_name_is_reported_and_never_listed_as_a_friend() {
    let mut entries = standard_entries();
    entries.push(Entry::Person(None, None));
    let mut app = ListApp::new(entries);
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(out["unreadableRows"], json!([15]));
    assert_eq!(out["complete"], false);
    assert!(!names(&out).contains(&""));

    // A search whose results show an unreadable name cannot be seen arriving (the list is
    // compared by its names): it stops instead of trusting what may be the previous list.
    let out = list_friends_flow(&mut app, "mj", 100).unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_search_not_observed");
    assert_eq!(app.search, None);
}

#[test]
fn a_list_whose_people_have_no_readable_names_is_an_unknown_layout() {
    let mut app = ListApp::new(vec![
        Entry::Header("친구", Some("2")),
        Entry::Person(None, None),
        Entry::Person(None, None),
    ]);
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_list_layout_unknown");
    assert_eq!(app.pane, Pane::Chats);
}

#[test]
fn the_limit_stops_reading_and_says_the_listing_is_truncated() {
    let mut app = ListApp::new(standard_entries());
    let out = list_friends_flow(&mut app, "", 3).unwrap();
    assert_eq!(names(&out), vec!["이현섭", "이동학", "* mj *"]);
    assert_eq!(out["truncated"], true);
    assert_eq!(out["complete"], false);
}

#[test]
fn an_open_search_and_the_friends_pane_are_left_as_they_were() {
    let mut app = ListApp::new(standard_entries());
    app.pane = Pane::Friends;
    app.search = Some("강".into());
    let out = list_friends_flow(&mut app, "mj", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(app.search.as_deref(), Some("강"));
    assert_eq!(app.pane, Pane::Friends);
    assert_eq!(out["friendSearchWasOpen"], true);
    assert_eq!(out["friendSearchRestored"], true);
    assert!(out.get("paneRestored").is_none());

    // The whole list is read by clearing the open query, which is put back afterwards.
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["total"], 6);
    assert_eq!(app.search.as_deref(), Some("강"));
}

#[test]
fn a_list_that_changes_while_it_is_read_is_not_reported_and_the_ui_is_still_restored() {
    let mut app = ListApp::new(standard_entries());
    app.grow_after_reads = Some(4);
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_list_changed_during_read");
    assert!(out.get("items").is_none());
    assert_eq!(app.pane, Pane::Chats);
    assert_eq!(out["paneRestored"], true);
}

#[test]
fn the_avatar_of_the_one_exactly_named_friend_is_captured_without_pressing_anything() {
    let mut app = ListApp::new(standard_entries());
    app.scroll = 0.3;
    let out = friend_avatar_flow(&mut app, "* mj *").unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    // The search for "* mj *" lists one friend, at row 1.
    assert_eq!(out["imageBase64"], "png-of-row-1");
    assert_eq!(out["friendName"], "* mj *");
    assert_eq!(app.captures, 1);
    assert!(app.performed.is_empty(), "{:?}", app.performed);
    assert_eq!(app.windows, 2);
    assert_eq!(app.search, None);
    assert_eq!(app.pane, Pane::Chats);
    assert_eq!(app.scroll, 0.3);
    assert_eq!(out["friendListScrollRestored"], true);
}

#[test]
fn an_avatar_for_a_missing_or_ambiguous_name_is_not_captured() {
    let mut app = ListApp::new(standard_entries());
    let out = friend_avatar_flow(&mut app, "mj").unwrap();
    assert_eq!(out["reason"], "friend_not_found");
    // The app's own results for the name are offered to pick an exact one from.
    assert_eq!(out["candidates"], json!(["* mj *", "MJ Kim"]));
    // A favorite is not repeated in a search; a real homonym is ambiguous.
    app.entries.push(Entry::Person(Some("이동학"), Some("동명이인")));
    let out = friend_avatar_flow(&mut app, "이동학").unwrap();
    assert_eq!(out["reason"], "friend_name_ambiguous");
    assert_eq!(app.captures, 0);
    assert_eq!(app.search, None);

    app.capture_fails = Some("friend_avatar_not_visible");
    let out = friend_avatar_flow(&mut app, "강수빈").unwrap();
    assert_eq!(out["reason"], "friend_avatar_not_visible");
    assert_eq!(out["friendSearchRestored"], true);
    assert_eq!(app.search, None);
}

#[test]
fn open_friend_chat_offers_the_apps_matches_when_the_exact_name_is_missing() {
    let mut app = ListApp::new(standard_entries());
    let out = open_friend_chat_flow(&mut app, "mj").unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_not_found");
    assert_eq!(out["candidates"], json!(["* mj *", "MJ Kim"]));
    assert!(out.get("candidatesTruncated").is_none());
    // Nothing was pressed (the call focused the main window only) and all is restored.
    assert_eq!(app.performed, vec!["focus_main"]);
    assert_eq!(app.search, None);
    assert_eq!(out["paneRestored"], true);

    // No match at all: an empty list of candidates.
    let out = open_friend_chat_flow(&mut app, "장미자").unwrap();
    assert_eq!(out["candidates"], json!([]));
}

#[test]
fn candidates_are_capped() {
    let many: Vec<Entry> = std::iter::once(Entry::Header("친구", Some("30")))
        .chain((0..30).map(|i| {
            let n: &'static str = Box::leak(format!("민지{i:02}").into_boxed_str());
            Entry::Person(Some(n), None)
        }))
        .collect();
    let mut app = ListApp::new(many);
    let out = open_friend_chat_flow(&mut app, "민지").unwrap();
    assert_eq!(out["candidates"].as_array().unwrap().len(), 20);
    assert_eq!(out["candidatesTruncated"], true);
}

#[test]
fn the_listing_classifies_rows_it_cannot_place() {
    let mut l = FriendListing::new(10);
    assert!(l.push(0, FriendRowFacts { level: Some(0), cells: 1, texts: vec!["".into(), "1,234".into()], ..Default::default() }));
    assert_eq!(l.search_count, Some(1234));
    // A row without a readable level is unreadable; a level-2 row is unknown.
    assert!(l.push(1, FriendRowFacts::default()));
    assert!(l.push(2, FriendRowFacts { level: Some(2), cells: 1, ..Default::default() }));
    // Two name labels in one person row: unreadable (it is not known which is the name).
    assert!(l.push(
        3,
        FriendRowFacts { level: Some(1), cells: 1, has_menu: true, name_labels: 2, names: vec!["a".into(), "b".into()], ..Default::default() }
    ));
    assert_eq!(l.unreadable_rows, vec![1, 3]);
    assert_eq!(l.other_rows.len(), 1);
    assert_eq!(l.other_rows[0]["kind"], "unknown");
    assert!(l.items.is_empty());
}

#[test]
fn an_unreadable_name_in_the_first_rows_still_gives_the_rest_of_the_whole_list() {
    // The strict signature used to observe a search change fails on this row; the listing of
    // an unchanged whole list must not depend on it.
    let mut entries = standard_entries();
    entries.insert(12, Entry::Person(None, None));
    let mut app = ListApp::new(entries);
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(out["unreadableRows"], json!([12]));
    assert_eq!(out["total"], 6);
    assert_eq!(out["complete"], false);
}

#[test]
fn a_failed_row_read_is_unreadable_not_a_summary_row() {
    let mut app = ListApp::new(standard_entries());
    app.unreliable = vec![12];
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "ok");
    assert_eq!(out["unreadableRows"], json!([12]));
    assert!(!names(&out).contains(&"강수빈"));
    assert_eq!(out["otherRows"].as_array().unwrap().len(), 3);
    assert_eq!(out["complete"], false);
}

#[test]
fn a_list_that_is_not_the_requested_search_is_never_reported() {
    // The field holds the query but the list still shows the whole list.
    let mut app = ListApp::new(standard_entries());
    app.pane = Pane::Friends;
    app.search = Some("mj".into());
    app.frozen = Some(None);
    let out = list_friends_flow(&mut app, "mj", 100).unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_search_not_observed");
    assert_eq!(app.search.as_deref(), Some("mj"));

    // The search was just closed but its results are still on screen.
    let mut app = ListApp::new(standard_entries());
    app.frozen = Some(Some("mj".into()));
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["reason"], "friend_search_not_observed");
}

#[test]
fn rows_that_swap_places_while_the_list_is_read_are_not_reported() {
    let mut app = ListApp::new(standard_entries());
    // Same row count: two friends trade places after 강수빈 (row 12) was read and before MJ Kim
    // (row 14) is, so the rows read would list 강수빈 twice and miss MJ Kim.
    app.swap_after_reads = Some((15, "강수빈", "MJ Kim"));
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "friend_list_changed_during_read");
}

#[test]
fn the_scroll_position_is_not_put_into_another_list() {
    let mut app = ListApp::new(standard_entries());
    app.scroll = 0.6;
    // Closing the search leaves its results on screen: the original list never comes back.
    app.freeze_on_close = true;
    let out = list_friends_flow(&mut app, "mj", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(out["friendSearchRestored"], true);
    assert_eq!(out["friendListScrollRestored"], false);
    assert_eq!(app.scroll, 0.0);
}

#[test]
fn an_avatar_is_not_captured_while_the_search_results_are_incomplete() {
    let mut app = ListApp::new(standard_entries());
    // The header counts a homonym whose row is not listed yet.
    app.header_extra = 1;
    let out = friend_avatar_flow(&mut app, "강수빈").unwrap();
    assert_eq!(out["status"], "blocked");
    assert_eq!(out["reason"], "friend_search_incomplete");
    assert_eq!(app.captures, 0);
    assert_eq!(app.search, None);
}

// --- Regression tests for the second review ------------------------------------------------

#[test]
fn a_previous_querys_results_under_the_requested_query_are_never_reported() {
    // The field already holds "강", but the list still shows the results for "mj".
    let mut app = ListApp::new(standard_entries());
    app.pane = Pane::Friends;
    app.search = Some("강".into());
    app.frozen = Some(Some("mj".into()));
    let out = list_friends_flow(&mut app, "강", 100).unwrap();
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "friend_search_not_observed");
    assert_eq!(app.search.as_deref(), Some("강"));

    // With the list showing "강"'s results, the same call lists them (seen arriving again).
    app.frozen = None;
    let out = list_friends_flow(&mut app, "강", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(names(&out), vec!["강수빈"]);
    assert_eq!(out["complete"], true);
    assert_eq!(app.search.as_deref(), Some("강"));
}

#[test]
fn rows_swapped_in_the_middle_of_a_long_list_are_not_reported() {
    let entries: Vec<Entry> = std::iter::once(Entry::Header("친구", Some("60")))
        .chain((1..=60).map(|i| {
            let n: &'static str = Box::leak(format!("f{i:02}").into_boxed_str());
            Entry::Person(Some(n), None)
        }))
        .collect();
    let mut app = ListApp::new(entries);
    // Right after f30 (row 30) was read, f30 and f31 trade places: f30 would be listed twice.
    app.swap_after_reads = Some((32, "f30", "f31"));
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "friend_list_changed_during_read");
}

#[test]
fn an_avatar_is_not_returned_when_a_homonym_shows_up_during_the_capture() {
    let mut app = ListApp::new(standard_entries());
    app.homonym_on_capture = Some("강수빈");
    let out = friend_avatar_flow(&mut app, "강수빈").unwrap();
    assert_eq!(out["status"], "blocked", "{out:?}");
    assert_eq!(out["reason"], "friend_list_changed");
    assert!(out.get("imageBase64").is_none());
}

#[test]
fn an_avatar_for_a_name_without_any_result_is_not_found_with_no_candidates() {
    let mut app = ListApp::new(standard_entries());
    let out = friend_avatar_flow(&mut app, "장미자").unwrap();
    assert_eq!(out["reason"], "friend_not_found", "{out:?}");
    assert_eq!(out["candidates"], json!([]));
    assert_eq!(app.captures, 0);
}

#[test]
fn friends_after_an_unreadable_header_have_no_section_and_no_self_flag() {
    let mut app = ListApp::new(vec![
        Entry::Header("내 기본프로필", None),
        Entry::Person(Some("이현섭"), None),
        Entry::Header("친구", Some("1")),
        Entry::Person(Some("강수빈"), None),
    ]);
    app.unreliable = vec![2];
    let out = list_friends_flow(&mut app, "", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(out["items"][0]["isSelf"], true);
    let friend = &out["items"][1];
    assert_eq!(friend["name"], "강수빈");
    assert_eq!(friend["section"], Value::Null);
    assert_eq!(friend["isSelf"], Value::Null);
    assert_eq!(out["unreadableRows"], json!([2]));
    assert_eq!(out["complete"], false);
}

#[test]
fn the_scroll_comes_back_when_both_queries_list_the_same_friends() {
    // "mj" and "MJ" list the same people: putting "mj" back changes nothing on screen unless it
    // goes through the whole list, and only then is the original list seen back.
    let mut app = ListApp::new(standard_entries());
    app.pane = Pane::Friends;
    app.search = Some("mj".into());
    app.scroll = 0.6;
    let out = list_friends_flow(&mut app, "MJ", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(app.search.as_deref(), Some("mj"));
    assert_eq!(out["friendListScrollRestored"], true);
    assert_eq!(app.scroll, 0.6);

    // The same query as the field's: its scroll position stays too.
    let out = list_friends_flow(&mut app, "mj", 100).unwrap();
    assert_eq!(out["status"], "ok", "{out:?}");
    assert_eq!(out["friendListScrollRestored"], true);
    assert_eq!(app.scroll, 0.6);
}
