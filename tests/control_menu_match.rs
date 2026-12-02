//! Synthetic AX tree decision tests corresponding to `tests/test_control_menu_match.py`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use kakaotalk_ax::error::Result;
use kakaotalk_ax::macos_ax_logic::{
    check_search_toolbar_geometry, decide_room_open, parse_read_timeout, room_entries,
    select_open_menu_item, validate_search_toolbar_buttons, AxFrame, AxTree, AxValue, RoomEntry,
    RoomLookupDecision,
};

#[derive(Default)]
struct SyntheticNode {
    attrs: HashMap<String, AxValue>,
}

struct SyntheticTree {
    nodes: Vec<SyntheticNode>,
    windows: Vec<usize>,
    actions: HashMap<usize, Vec<String>>,
    metadata_allowed: AtomicBool,
    metadata_reads: AtomicUsize,
    name_id: Option<usize>,
    table_id: Option<usize>,
    frames: HashMap<usize, AxFrame>,
}

impl SyntheticTree {
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            windows: Vec::new(),
            actions: HashMap::new(),
            metadata_allowed: AtomicBool::new(true),
            metadata_reads: AtomicUsize::new(0),
            name_id: None,
            table_id: None,
            frames: HashMap::new(),
        }
    }

    fn add(&mut self, role: &str) -> usize {
        let id = self.nodes.len();
        let mut attrs = HashMap::new();
        attrs.insert("AXRole".to_string(), AxValue::String(role.to_string()));
        self.nodes.push(SyntheticNode { attrs });
        id
    }

    fn set(&mut self, id: usize, key: &str, val: AxValue) {
        self.nodes[id].attrs.insert(key.to_string(), val);
    }
}

impl AxTree for SyntheticTree {
    fn app_windows(&self) -> Result<Vec<usize>> {
        Ok(self.windows.clone())
    }

    fn attr(&self, id: usize, name: &str) -> Result<Option<AxValue>> {
        if !self.metadata_allowed.load(Ordering::SeqCst) {
            let allowed_key = name == "AXRole"
                || name == "AXChildren"
                || (self.table_id == Some(id) && name == "AXVisibleRows")
                || (self.name_id == Some(id) && name == "AXValue");
            if !allowed_key {
                self.metadata_reads.fetch_add(1, Ordering::SeqCst);
                panic!("unexpected metadata attribute {name} on node {id}");
            }
        }
        Ok(self.nodes[id].attrs.get(name).cloned())
    }

    fn attr_count(&self, id: usize, name: &str) -> Result<Option<usize>> {
        if self.table_id == Some(id) && name == "AXRows" {
            if let Some(AxValue::Elements(v)) = self.nodes[id].attrs.get("AXRows") {
                return Ok(Some(v.len()));
            }
        }
        Ok(Some(self.elements_attr(id, name)?.len()))
    }

    fn action_names(&self, id: usize) -> Vec<String> {
        self.actions.get(&id).cloned().unwrap_or_default()
    }

    fn frame(&self, id: usize) -> Result<Option<AxFrame>> {
        Ok(self.frames.get(&id).copied())
    }
}

#[test]
fn menu_filter_and_uniqueness_guard() {
    let make_case = |items: &[(&str, &str, Option<AxValue>, &str)]| -> (SyntheticTree, Vec<usize>) {
        let mut tree = SyntheticTree::new();
        let menu = tree.add("AXMenu");
        let mut children = Vec::new();
        for &(title, ident, ref enabled, role) in items {
            let el = tree.add(role);
            tree.set(el, "AXTitle", AxValue::String(title.to_string()));
            tree.set(el, "AXIdentifier", AxValue::String(ident.to_string()));
            if let Some(en) = enabled {
                tree.set(el, "AXEnabled", en.clone());
            }
            children.push(el);
        }
        tree.set(menu, "AXChildren", AxValue::Elements(children));
        (tree, vec![menu])
    };

    // Valid localized / English / Korean / empty titles with openChatRoom: + AXEnabled=true
    for title in ["Localized alternative", "Open Chat", "채팅방 열기", ""] {
        let (tree, menus) = make_case(&[(title, "openChatRoom:", Some(AxValue::Bool(true)), "AXMenuItem")]);
        let selected = select_open_menu_item(&tree, &menus).unwrap();
        assert_eq!(tree.string_attr(selected, "AXTitle", true).unwrap(), title);
    }

    // Invalid cases must all block with open_menu_item_not_unique
    let invalid_cases: Vec<Vec<(&str, &str, Option<AxValue>, &str)>> = vec![
        vec![("Open Chat", "other:", Some(AxValue::Bool(true)), "AXMenuItem")],
        vec![("Open Chat", "openChatRoom:", Some(AxValue::Bool(false)), "AXMenuItem")],
        vec![("Open Chat", "openChatRoom:", Some(AxValue::Bool(true)), "AXButton")],
        vec![("Open Chat", "openChatRoom:", None, "AXMenuItem")],
        vec![("Open Chat", "openChatRoom:", Some(AxValue::String("true".into())), "AXMenuItem")],
        vec![
            ("One", "openChatRoom:", Some(AxValue::Bool(true)), "AXMenuItem"),
            ("Two", "openChatRoom:", Some(AxValue::Bool(true)), "AXMenuItem"),
        ],
        vec![],
    ];
    for case in invalid_cases {
        let (tree, menus) = make_case(&case);
        let err = select_open_menu_item(&tree, &menus).unwrap_err();
        assert_eq!(err.message(), "open_menu_item_not_unique");
    }

    // Empty menus list
    let empty_tree = SyntheticTree::new();
    assert_eq!(
        select_open_menu_item(&empty_tree, &[]).unwrap_err().message(),
        "open_menu_item_not_unique"
    );

    // Disabled + enabled -> picks the unique enabled one
    let (tree, menus) = make_case(&[
        ("Disabled", "openChatRoom:", Some(AxValue::Bool(false)), "AXMenuItem"),
        ("Open Chat", "openChatRoom:", Some(AxValue::Bool(true)), "AXMenuItem"),
    ]);
    let selected = select_open_menu_item(&tree, &menus).unwrap();
    assert_eq!(tree.string_attr(selected, "AXTitle", true).unwrap(), "Open Chat");
}

#[test]
fn room_lookup_preserves_metadata_and_require_self() {
    let mut tree = SyntheticTree::new();
    let name = tree.add("AXStaticText");
    tree.set(name, "AXValue", AxValue::String("Fixture group".into()));
    let time = tree.add("AXStaticText");
    tree.set(time, "AXValue", AxValue::String("12:34".into()));
    let preview = tree.add("AXTextArea");
    tree.set(preview, "AXValue", AxValue::String("Synthetic preview".into()));
    let badge = tree.add("AXImage");
    tree.set(badge, "AXDescription", AxValue::String("badge me".into()));
    let cell = tree.add("AXCell");
    tree.set(cell, "AXChildren", AxValue::Elements(vec![name, time, preview, badge]));
    let row = tree.add("AXRow");
    tree.set(row, "AXChildren", AxValue::Elements(vec![cell]));
    tree.set(row, "AXIndex", AxValue::Int(7));
    let table = tree.add("AXTable");
    tree.set(table, "AXVisibleRows", AxValue::Elements(vec![row]));
    tree.set(table, "AXRows", AxValue::Elements(vec![row]));
    let main = tree.add("AXWindow");
    tree.set(main, "AXChildren", AxValue::Elements(vec![table]));

    tree.name_id = Some(name);
    tree.table_id = Some(table);

    // Ordinary open (names_only = true) must not read preview, time, row index, or self badge.
    tree.metadata_allowed.store(false, Ordering::SeqCst);
    let (entries, _, _) = room_entries(&tree, main, true).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Fixture group");
    assert_eq!(entries[0].cell, cell);
    assert_eq!(tree.metadata_reads.load(Ordering::SeqCst), 0);

    // Empty name skipped
    tree.set(name, "AXValue", AxValue::String(String::new()));
    assert!(room_entries(&tree, main, true).unwrap().0.is_empty());

    // Missing label skipped
    tree.set(name, "AXValue", AxValue::String("Fixture group".into()));
    tree.set(cell, "AXChildren", AxValue::Elements(vec![preview]));
    assert!(room_entries(&tree, main, true).unwrap().0.is_empty());

    // Boundary 1000 rows OK, 1001 rows blocked with room_list_limit
    tree.set(cell, "AXChildren", AxValue::Elements(vec![name, time, preview, badge]));
    tree.set(table, "AXVisibleRows", AxValue::Elements(vec![]));
    assert!(room_entries(&tree, main, true).unwrap().0.is_empty());

    tree.set(table, "AXVisibleRows", AxValue::Elements(vec![row; 1000]));
    assert_eq!(room_entries(&tree, main, true).unwrap().0.len(), 1000);

    tree.set(table, "AXVisibleRows", AxValue::Elements(vec![row; 1001]));
    assert_eq!(
        room_entries(&tree, main, true).unwrap_err().message(),
        "room_list_limit"
    );

    // Full metadata read (rooms / search_rooms / require_self=true)
    tree.set(table, "AXVisibleRows", AxValue::Elements(vec![row]));
    tree.metadata_allowed.store(true, Ordering::SeqCst);
    let (full, reported, source) = room_entries(&tree, main, false).unwrap();
    assert_eq!(reported, 1);
    assert_eq!(source, "AXVisibleRows");
    assert_eq!(full[0].name, "Fixture group");
    assert!(full[0].is_self);
    assert_eq!(full[0].row_index, 7);
    assert_eq!(full[0].labels, vec!["Fixture group", "12:34"]);
    assert_eq!(full[0].preview.as_deref(), Some("Synthetic preview"));
    assert_eq!(
        decide_room_open(&tree, &full, "Fixture group", true).unwrap(),
        RoomLookupDecision::OpenCell(cell)
    );

    // Unverified self badge blocks
    tree.set(badge, "AXDescription", AxValue::String("other badge".into()));
    let (unverified, _, _) = room_entries(&tree, main, false).unwrap();
    assert_eq!(
        decide_room_open(&tree, &unverified, "Fixture group", true)
            .unwrap_err()
            .message(),
        "self_room_not_verified"
    );
}

#[test]
fn exact_room_guards_and_already_open_path() {
    let run = |names: &[&str], already_open: bool, require_self: bool, title: &str| {
        let mut tree = SyntheticTree::new();
        if already_open {
            let w = tree.add("AXWindow");
            tree.set(w, "AXTitle", AxValue::String("Exact fixture".into()));
            tree.windows.push(w);
        }
        let entries: Vec<RoomEntry> = names
            .iter()
            .enumerate()
            .map(|(i, n)| RoomEntry {
                cell: i,
                name: (*n).to_string(),
                is_self: false,
                row_index: i as i64,
                labels: vec![],
                preview: None,
            })
            .collect();
        decide_room_open(&tree, &entries, title, require_self)
    };

    assert!(matches!(run(&["Exact fixture"], false, false, "Exact fixture"), Ok(RoomLookupDecision::OpenCell(_))));
    assert_eq!(run(&["Exact fixture", "Exact fixture"], false, false, "Exact fixture").unwrap_err().message(), "target_room_name_ambiguous");
    assert_eq!(run(&[], false, false, "Exact fixture").unwrap_err().message(), "room_not_in_exposed_list");
    assert_eq!(run(&["Exact fixture suffix"], false, false, "Exact fixture").unwrap_err().message(), "room_not_in_exposed_list");
    assert_eq!(run(&["Other"], false, false, "Exact fixture").unwrap_err().message(), "room_not_in_exposed_list");
    assert_eq!(run(&[], true, false, "Exact fixture").unwrap(), RoomLookupDecision::AlreadyOpen);
    assert_eq!(run(&["Exact fixture", "Exact fixture"], true, false, "Exact fixture").unwrap_err().message(), "target_room_name_ambiguous");
    assert_eq!(run(&[], true, true, "Exact fixture").unwrap_err().message(), "room_not_in_exposed_list");
    assert_eq!(run(&["Exact fixture"], true, true, "Exact fixture").unwrap_err().message(), "self_room_not_verified");
    assert_eq!(run(&["Exact fixture"], false, false, "").unwrap_err().message(), "exact_window_title_required");
}

#[test]
fn room_type_prefix_is_ignored_when_matching_and_verifying() {
    // KakaoTalk Mac 26.10.0 list cells read "오픈채팅, <name>" / "팀채팅, <name>" while the chat
    // window title is just "<name>".
    let run = |names: &[&str], window: Option<&str>, title: &str| {
        let mut tree = SyntheticTree::new();
        if let Some(w_title) = window {
            let w = tree.add("AXWindow");
            tree.set(w, "AXTitle", AxValue::String(w_title.into()));
            tree.windows.push(w);
        }
        let entries: Vec<RoomEntry> = names
            .iter()
            .enumerate()
            .map(|(i, n)| RoomEntry {
                cell: i,
                name: (*n).to_string(),
                is_self: false,
                row_index: i as i64,
                labels: vec![],
                preview: None,
            })
            .collect();
        decide_room_open(&tree, &entries, title, false)
    };
    let open = "오픈채팅, 수학 스터디-기출 모음방";
    let base = "수학 스터디-기출 모음방";

    // Plain name and prefixed name both find the prefixed list cell.
    assert_eq!(run(&["다른 방", open], None, base).unwrap(), RoomLookupDecision::OpenCell(1));
    assert_eq!(run(&["다른 방", open], None, open).unwrap(), RoomLookupDecision::OpenCell(1));
    assert_eq!(run(&["팀채팅, 운영 조교방 _홍길동"], None, "운영 조교방 _홍길동").unwrap(), RoomLookupDecision::OpenCell(0));
    assert_eq!(run(&["Open Chat, Study"], None, "Study").unwrap(), RoomLookupDecision::OpenCell(0));
    // Already-open window is recognised by its prefix-free title, whichever form was passed.
    assert_eq!(run(&[open], Some(base), open).unwrap(), RoomLookupDecision::AlreadyOpen);
    assert_eq!(run(&[open], Some(base), base).unwrap(), RoomLookupDecision::AlreadyOpen);
    // Homonym guard survives prefix removal.
    assert_eq!(run(&[open, base], None, base).unwrap_err().message(), "target_room_name_ambiguous");
    assert_eq!(run(&[open, "팀채팅, 수학 스터디-기출 모음방"], None, open).unwrap_err().message(), "target_room_name_ambiguous");
    // Still exact after prefix removal; unknown labels and bare labels are not stripped.
    assert_eq!(run(&[open], None, "수학 스터디-기출").unwrap_err().message(), "room_not_in_exposed_list");
    assert_eq!(run(&["채널, Study"], None, "Study").unwrap_err().message(), "room_not_in_exposed_list");
    assert_eq!(run(&["오픈채팅, "], None, "").unwrap_err().message(), "exact_window_title_required");
}

#[test]
fn requested_room_type_must_match_the_list_entry() {
    use kakaotalk_ax::macos_ax_logic::match_room_name;
    let list = ["오픈채팅, 가상방", "일반방", "팀채팅, 팀방", "팀방"];
    // Untyped requests match by name regardless of type.
    let m = match_room_name("가상방", &list);
    assert_eq!((m.base, m.typed, m.matching.clone(), m.other_type), ("가상방", false, vec![0], 0));
    assert_eq!(match_room_name("팀방", &list).matching, vec![2, 3]);
    // Typed requests need the same type.
    let m = match_room_name("오픈채팅, 가상방", &list);
    assert_eq!((m.typed, m.matching.clone(), m.other_type), (true, vec![0], 0));
    let m = match_room_name("팀채팅, 가상방", &list);
    assert_eq!((m.base, m.matching.clone(), m.other_type), ("가상방", vec![], 1));
    let m = match_room_name("팀채팅, 일반방", &list);
    assert_eq!((m.matching.clone(), m.other_type), (vec![], 1));
    // A typed request with a same-named room of another type listed.
    let m = match_room_name("팀채팅, 팀방", &list);
    assert_eq!((m.matching.clone(), m.other_type), (vec![2], 1));
    assert_eq!(match_room_name("없는방", &list).matching, Vec::<usize>::new());
}

#[test]
fn split_room_type_prefix_labels() {
    use kakaotalk_ax::macos_ax_logic::{room_base_name, split_room_type_prefix};
    assert_eq!(split_room_type_prefix("오픈채팅, A, B"), (Some("open_chat"), "A, B"));
    assert_eq!(split_room_type_prefix("팀채팅, 운영 조교방"), (Some("team_chat"), "운영 조교방"));
    assert_eq!(split_room_type_prefix("Team Chat, X"), (Some("team_chat"), "X"));
    assert_eq!(split_room_type_prefix("오픈채팅,A"), (None, "오픈채팅,A"));
    assert_eq!(split_room_type_prefix("오픈채팅, "), (None, "오픈채팅, "));
    assert_eq!(split_room_type_prefix("홍길동"), (None, "홍길동"));
    assert_eq!(room_base_name("가, 나"), "가, 나");
}

fn frame(x: f64, y: f64, w: f64, h: f64) -> AxFrame {
    AxFrame { x, y, w, h }
}

/// Search field + 5 toolbar buttons as measured on KakaoTalk Mac 26.10.0
/// (field 221x22 at (1235,389); 28x28 buttons at x=1462,1490,1516,1542,1570, y=386).
fn kakaotalk_26_10_toolbar() -> (AxFrame, Vec<AxFrame>) {
    let field = frame(1235.0, 389.0, 221.0, 22.0);
    let buttons = [1462.0, 1490.0, 1516.0, 1542.0, 1570.0]
        .iter()
        .map(|&x| frame(x, 386.0, 28.0, 28.0))
        .collect();
    (field, buttons)
}

#[test]
fn search_toolbar_buttons_structural_guard() {
    // Accepted regardless of AXIdentifier: every auto-id set seen so far, plus none at all.
    for ids in [
        ["_NS:10", "_NS:30", "_NS:43", "_NS:56", "_NS:80"],
        ["_NS:10", "_NS:31", "_NS:45", "_NS:73", "_NS:85"],
        ["_NS:10", "_NS:31", "_NS:45", "_NS:59", "_NS:85"],
        ["", "", "", "", ""],
    ] {
        let (field_frame, button_frames) = kakaotalk_26_10_toolbar();
        let mut tree = SyntheticTree::new();
        let field = tree.add("AXTextField");
        tree.frames.insert(field, field_frame);
        // A header button before the field (another row, as in the real window).
        let header = tree.add("AXButton");
        tree.frames.insert(header, frame(1516.0, 340.0, 32.0, 32.0));
        let mut siblings = vec![header, field];
        for (id, f) in ids.iter().zip(button_frames) {
            let b = tree.add("AXButton");
            tree.set(b, "AXIdentifier", AxValue::String((*id).into()));
            tree.frames.insert(b, f);
            siblings.push(b);
        }
        let btns = validate_search_toolbar_buttons(&tree, field, &siblings).unwrap();
        assert_eq!(btns, siblings[2..7].to_vec());

        // A sixth toolbar-like button right after the five is rejected; a different one is not.
        let extra = tree.add("AXButton");
        tree.frames.insert(extra, frame(1596.0, 386.0, 28.0, 28.0));
        let mut with_sixth = siblings.clone();
        with_sixth.push(extra);
        assert_eq!(
            validate_search_toolbar_buttons(&tree, field, &with_sixth).unwrap_err().message(),
            "search_toolbar_layout_unknown"
        );
        tree.frames.insert(extra, frame(1612.0, 800.0, 42.0, 42.0));
        validate_search_toolbar_buttons(&tree, field, &with_sixth).unwrap();
        // Also when the extra button is not the next sibling (e.g. listed before the field).
        tree.frames.insert(extra, frame(1596.0, 386.0, 28.0, 28.0));
        let mut before_field = vec![extra];
        before_field.extend(siblings.iter().copied());
        assert_eq!(
            validate_search_toolbar_buttons(&tree, field, &before_field).unwrap_err().message(),
            "search_toolbar_layout_unknown"
        );

        // A non-button among the five is rejected.
        tree.set(siblings[4], "AXRole", AxValue::String("AXStaticText".into()));
        assert_eq!(
            validate_search_toolbar_buttons(&tree, field, &siblings).unwrap_err().message(),
            "search_toolbar_layout_unknown"
        );
    }

    // Fewer than five buttons after the field.
    let mut tree = SyntheticTree::new();
    let field = tree.add("AXTextField");
    let mut siblings = vec![field];
    for _ in 0..4 {
        siblings.push(tree.add("AXButton"));
    }
    assert_eq!(
        validate_search_toolbar_buttons(&tree, field, &siblings).unwrap_err().message(),
        "search_toolbar_layout_unknown"
    );
}

#[test]
fn search_toolbar_geometry_rules() {
    let unknown = |field: Option<AxFrame>, buttons: Vec<Option<AxFrame>>| {
        check_search_toolbar_geometry(field, &buttons, &[]).unwrap_err().message().to_string()
    };
    let (field, buttons) = kakaotalk_26_10_toolbar();
    let ok: Vec<Option<AxFrame>> = buttons.iter().copied().map(Some).collect();
    check_search_toolbar_geometry(Some(field), &ok, &[]).unwrap();

    let expect = "search_toolbar_layout_unknown";
    // Missing geometry fails closed.
    assert_eq!(unknown(None, ok.clone()), expect);
    let mut missing = ok.clone();
    missing[3] = None;
    assert_eq!(unknown(Some(field), missing), expect);
    // Wrong count.
    assert_eq!(unknown(Some(field), ok[..4].to_vec()), expect);
    // A button on another row (e.g. the room header toolbar above).
    let mut other_row = ok.clone();
    other_row[2] = Some(frame(1516.0, 340.0, 28.0, 28.0));
    assert_eq!(unknown(Some(field), other_row), expect);
    // A button left of the search field.
    let mut left = ok.clone();
    left[0] = Some(frame(1200.0, 386.0, 28.0, 28.0));
    assert_eq!(unknown(Some(field), left), expect);
    // Out of left-to-right order.
    let mut swapped = ok.clone();
    swapped.swap(0, 1);
    assert_eq!(unknown(Some(field), swapped), expect);
    // Different size.
    let mut big = ok.clone();
    big[4] = Some(frame(1570.0, 380.0, 40.0, 40.0));
    assert_eq!(unknown(Some(field), big), expect);
    // Overlapping buttons.
    let mut overlap = ok.clone();
    overlap[1] = Some(frame(1470.0, 386.0, 28.0, 28.0));
    assert_eq!(unknown(Some(field), overlap), expect);
    // A wide gap between neighbours (more than half a button width): not one toolbar.
    let mut gap = ok.clone();
    gap[4] = Some(frame(1570.0 + 15.0, 386.0, 28.0, 28.0));
    assert_eq!(unknown(Some(field), gap.clone()), expect);
    // A gap of half a button width is still accepted.
    gap[4] = Some(frame(1570.0 + 12.0, 386.0, 28.0, 28.0));
    check_search_toolbar_geometry(Some(field), &gap, &[]).unwrap();

    // A sixth toolbar-sized button in the toolbar row: attached after b5, overlapping b5, or
    // sitting inside the span, wherever it is in sibling order.
    let sixth = |x: f64, y: f64, w: f64| {
        check_search_toolbar_geometry(Some(field), &ok, &[Some(frame(x, y, w, w))])
    };
    for x in [1596.0, 1560.0, 1500.0, 1610.0] {
        assert_eq!(sixth(x, 386.0, 28.0).unwrap_err().message(), expect, "x={x}");
    }
    // Other buttons are fine: another row, another size, or well away from the toolbar.
    sixth(1596.0, 800.0, 28.0).unwrap();
    sixth(1596.0, 386.0, 42.0).unwrap();
    sixth(1700.0, 386.0, 28.0).unwrap();
    // A sibling button whose frame cannot be read fails closed.
    assert_eq!(
        check_search_toolbar_geometry(Some(field), &ok, &[None]).unwrap_err().message(),
        expect
    );
}

#[test]
fn search_toolbar_accepts_the_measured_26_10_window_layout() {
    // Frames measured in a team chat window with in-room search open (26.10.0): the field, its
    // five toolbar buttons, and every other AXButton child of the window.
    let field = frame(1350.0, 549.0, 221.0, 22.0);
    let buttons: Vec<Option<AxFrame>> = [1577.0, 1605.0, 1631.0, 1657.0, 1685.0]
        .iter()
        .map(|&x| Some(frame(x, 546.0, 28.0, 28.0)))
        .collect();
    let others: Vec<Option<AxFrame>> = [
        (1361.0, 588.0, 338.0, 26.0), // notice banner
        (1673.0, 588.0, 26.0, 26.0),  // banner close
        (1669.0, 924.0, 42.0, 42.0),  // scroll to bottom
        (1354.0, 493.0, 40.0, 40.0),  // profile
        (1593.0, 498.0, 32.0, 32.0),  // header: search
        (1623.0, 498.0, 32.0, 32.0),  // header: voice
        (1653.0, 498.0, 32.0, 32.0),  // header: face
        (1683.0, 498.0, 32.0, 32.0),  // header: menu
        (1405.0, 515.0, 26.0, 17.0),  // member count
        (1349.0, 1060.0, 26.0, 26.0), // composer row
        (1381.0, 1060.0, 26.0, 26.0),
        (1413.0, 1060.0, 26.0, 26.0),
        (1637.0, 1056.0, 51.0, 32.0), // send
        (1687.0, 1056.0, 26.0, 32.0),
        (1348.0, 463.0, 16.0, 16.0),  // traffic lights
        (1394.0, 463.0, 16.0, 16.0),
        (1371.0, 463.0, 16.0, 16.0),
    ]
    .iter()
    .map(|&(x, y, w, h)| Some(frame(x, y, w, h)))
    .collect();
    check_search_toolbar_geometry(Some(field), &buttons, &others).unwrap();
}

#[test]
fn call_timeout_env_parsing_and_nested_budgets() {
    use kakaotalk_ax::macos_ax_logic::{call_deadline, parse_call_timeout, CallBudget};
    use std::time::{Duration, Instant};
    assert_eq!(parse_call_timeout(None), Duration::from_secs(120));
    assert_eq!(parse_call_timeout(Some("45")), Duration::from_secs(45));
    assert_eq!(parse_call_timeout(Some("1")), Duration::from_secs(5));
    assert_eq!(parse_call_timeout(Some("9999")), Duration::from_secs(600));
    assert_eq!(parse_call_timeout(Some("x")), Duration::from_secs(120));

    // Nested calls share the outermost deadline; it is cleared when the outermost guard drops.
    let outer = CallBudget::begin_with(Duration::from_secs(30));
    let d1 = call_deadline().unwrap();
    assert!(d1 > Instant::now() + Duration::from_secs(25));
    {
        let _inner = CallBudget::begin_with(Duration::from_secs(1));
        assert_eq!(call_deadline(), Some(d1));
    }
    assert_eq!(call_deadline(), Some(d1));
    drop(outer);
    assert_eq!(call_deadline(), None);
}

#[test]
fn call_budgets_on_parallel_threads_do_not_interfere() {
    use kakaotalk_ax::macos_ax_logic::{call_deadline, CallBudget};
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    // Like read_many: two workers run tool calls at the same time, each with its own budget.
    let started = Arc::new(Barrier::new(2));
    let first_done = Arc::new(Barrier::new(2));
    let main_budget = CallBudget::begin_with(Duration::from_secs(60));
    let main_deadline = call_deadline().unwrap();
    let (s, f) = (Arc::clone(&started), Arc::clone(&first_done));
    let worker = std::thread::spawn(move || {
        // The other thread's budget is not visible here.
        assert_eq!(call_deadline(), None);
        let budget = CallBudget::begin_with(Duration::from_secs(5));
        let mine = call_deadline().unwrap();
        assert!(mine < Instant::now() + Duration::from_secs(10), "worker got its own budget");
        s.wait();
        drop(budget);
        assert_eq!(call_deadline(), None);
        f.wait();
    });
    started.wait();
    first_done.wait();
    // The worker finishing first must not clear this thread's deadline.
    assert_eq!(call_deadline(), Some(main_deadline));
    worker.join().unwrap();
    drop(main_budget);
    assert_eq!(call_deadline(), None);
}

#[test]
fn one_way_channel_windows_are_readable_and_closable_but_main_rules_stay() {
    use kakaotalk_ax::macos_ax_logic::{
        chat_window_check, close_allowed_composers, readable_transcript_check,
    };
    // Normal chat: one composer.
    assert_eq!(chat_window_check(1, 1), Ok(true));
    assert_eq!(chat_window_check(1, 0), Ok(true));
    // One-way channel window (알림톡): transcript but no composer.
    assert_eq!(chat_window_check(0, 1), Ok(false));
    assert_eq!(chat_window_check(0, 0), Err("channel_window_unreadable"));
    assert_eq!(chat_window_check(0, 2), Err("channel_window_unreadable"));
    assert_eq!(chat_window_check(2, 1), Err("chat_composer_not_unique"));

    assert_eq!(readable_transcript_check(1, 1), Ok(true));
    assert_eq!(readable_transcript_check(0, 1), Ok(false));
    assert_eq!(readable_transcript_check(1, 0), Err("chat_transcript_not_unique"));
    assert_eq!(readable_transcript_check(1, 2), Err("chat_transcript_not_unique"));
    assert_eq!(readable_transcript_check(2, 1), Err("chat_transcript_not_unique"));
    assert_eq!(readable_transcript_check(0, 0), Err("channel_window_unreadable"));

    assert!(close_allowed_composers(0));
    assert!(close_allowed_composers(1));
    assert!(!close_allowed_composers(2));
}

#[test]
fn member_button_badges_and_items() {
    use kakaotalk_ax::macos_ax_logic::{member_item, member_role, parse_member_button};
    use serde_json::json;

    assert_eq!(parse_member_button("대화상대 64명", "64"), Some(64));
    assert_eq!(parse_member_button("대화상대 7명", "7"), Some(7));
    // Other header buttons and mismatched shapes are not the member button.
    for (title, desc) in [("", "64"), ("대화상대 64명", ""), ("대화상대 64명", "63"),
                          ("대화상대 64", "64"), ("전송", ""), ("대화상대 6a명", "6a"), ("64명", "64")] {
        assert_eq!(parse_member_button(title, desc), None, "{title:?} {desc:?}");
    }

    let b = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(member_role(&b(&["badge openchat king"])), Some("owner"));
    assert_eq!(member_role(&b(&["badge openchat staff", "badge me"])), Some("staff"));
    assert_eq!(member_role(&b(&["badge openchat profile"])), None);
    assert_eq!(member_role(&[]), None);

    assert_eq!(
        member_item("가상 멤버", 3, &b(&["badge openchat staff", "badge me"])),
        json!({"name": "가상 멤버", "rowIndex": 3, "isSelf": true, "role": "staff",
               "badges": ["badge openchat staff", "badge me"]})
    );
    assert_eq!(member_item("다른 멤버", 0, &[])["isSelf"], false);
    // 65-row table = 64 members + spacer. Reaching the limit at the last member is complete;
    // earlier, or with more named rows than the button count, it is a limit stop.
    use kakaotalk_ax::macos_ax_logic::member_limit_stop;
    assert_eq!(member_limit_stop(63, 65), "complete");
    assert_eq!(member_limit_stop(64, 65), "complete");
    assert_eq!(member_limit_stop(2, 65), "limit");
    assert_eq!(member_limit_stop(62, 65), "limit");
    assert_eq!(member_item("다른 멤버", 0, &[])["role"], json!(null));
}

#[test]
fn room_scroll_steps_overlap_pages_and_stop_for_a_reason() {
    use kakaotalk_ax::macos_ax_logic::{room_scroll_step, room_scroll_stop};

    // 6 visible of 695: advance 4 rows of the 689 hidden ones per step.
    assert!((room_scroll_step(6, 695) - 4.0 / 689.0).abs() < 1e-12);
    // Everything fits: one page is the whole list.
    assert_eq!(room_scroll_step(10, 10), 1.0);
    assert_eq!(room_scroll_step(0, 0), 1.0);
    // Tiny viewports still move at least one row; the step never exceeds the whole range.
    assert!((room_scroll_step(1, 101) - 1.0 / 100.0).abs() < 1e-12);
    assert_eq!(room_scroll_step(30, 31), 1.0);

    assert_eq!(room_scroll_stop(695, 695, 300, false, 0), Some("limit"));
    assert_eq!(room_scroll_stop(300, 695, 300, false, 0), Some("limit"));
    assert_eq!(room_scroll_stop(695, 695, 1000, false, 0), Some("complete"));
    assert_eq!(room_scroll_stop(10, 10, 10, true, 0), Some("complete"));
    assert_eq!(room_scroll_stop(690, 695, 1000, true, 0), Some("end_of_list"));
    assert_eq!(room_scroll_stop(100, 695, 1000, false, 3), Some("no_new_rows"));
    assert_eq!(room_scroll_stop(100, 695, 1000, false, 2), None);
}

#[test]
fn room_row_scroll_value_centres_the_row() {
    use kakaotalk_ax::macos_ax_logic::room_row_scroll_value;

    // 7 visible of 34: row 7 sits at the top of 3.5 rows above it, 27 hidden rows.
    assert!((room_row_scroll_value(7, 7, 34) - 3.5 / 27.0).abs() < 1e-12);
    // Rows near either end clamp to the ends.
    assert_eq!(room_row_scroll_value(0, 7, 34), 0.0);
    assert_eq!(room_row_scroll_value(33, 7, 34), 1.0);
    // Everything fits: no scrolling.
    assert_eq!(room_row_scroll_value(3, 10, 10), 0.0);
    assert_eq!(room_row_scroll_value(0, 0, 0), 0.0);
}

#[test]
fn pick_room_in_results_needs_one_exact_name_in_a_complete_list() {
    use kakaotalk_ax::macos_ax_logic::pick_room_in_results;

    let rows = [("가나", Some(0)), ("가나, 다라마", Some(7)), ("가나, 다라", Some(9))];
    assert_eq!(pick_room_in_results("가나, 다라마", &rows, true), Ok((7, false)));
    // Exact names only: a member name or a longer name is not the room.
    assert_eq!(pick_room_in_results("다라마", &rows, true), Err(("room_not_in_exposed_list", false)));
    // A list not read to the end could hide a second room with the same name.
    assert_eq!(
        pick_room_in_results("가나, 다라마", &rows, false),
        Err(("room_search_results_incomplete", false))
    );
    let twice = [("가나, 다라마", Some(2)), ("가나, 다라마", Some(5))];
    assert_eq!(pick_room_in_results("가나, 다라마", &twice, true), Err(("target_room_name_ambiguous", false)));
    assert_eq!(pick_room_in_results("가나, 다라마", &twice, false), Err(("target_room_name_ambiguous", false)));
    // Type labels follow match_room_name: an untyped request matches a typed entry by base name,
    // a typed request needs the same type and reports another type as a mismatch.
    let typed = [("팀채팅, 가나, 다라마", Some(4))];
    assert_eq!(pick_room_in_results("가나, 다라마", &typed, true), Ok((4, false)));
    assert_eq!(pick_room_in_results("팀채팅, 가나, 다라마", &typed, true), Ok((4, false)));
    // Another type of the same name anywhere in the results is reported with the pick, so the
    // driver refuses an open window titled with the bare name even when that row is off screen.
    let both = [("오픈채팅, 가나", Some(2)), ("가나다", Some(3)), ("팀채팅, 가나", Some(15))];
    assert_eq!(pick_room_in_results("팀채팅, 가나", &both, true), Ok((15, true)));
    assert_eq!(
        pick_room_in_results("오픈채팅, 가나, 다라마", &typed, true),
        Err(("room_not_in_exposed_list", true))
    );
    // A row without AXIndex cannot be scrolled to.
    assert_eq!(
        pick_room_in_results("가나", &[("가나", None)], true),
        Err(("room_row_index_unavailable", false))
    );
}

#[test]
fn read_timeout_env_parsing() {
    use std::time::Duration;
    assert_eq!(parse_read_timeout(None), Duration::from_secs(8));
    assert_eq!(parse_read_timeout(Some("30")), Duration::from_secs(30));
    assert_eq!(parse_read_timeout(Some(" 12.5 ")), Duration::from_secs_f64(12.5));
    assert_eq!(parse_read_timeout(Some("0.2")), Duration::from_secs(1));
    assert_eq!(parse_read_timeout(Some("999")), Duration::from_secs(120));
    for bad in ["", "abc", "-5", "0", "NaN", "inf"] {
        assert_eq!(parse_read_timeout(Some(bad)), Duration::from_secs(8), "{bad:?}");
    }
}

#[test]
fn hidden_self_chat_friends_menu_selection_and_homonym_friend_guard() {
    use kakaotalk_ax::macos_ax_logic::{
        select_self_chat_menu_item, select_self_profile_cell, verify_opened_self_window,
    };

    // Friends AXOutline (`26.10.0` bidirectional disclosure structure):
    //   row[0]: AXDisclosureLevel=0, AXDisclosedRows=[row1], _NS:96 AXStaticText="내 기본프로필"
    //   row[1]: AXDisclosureLevel=1, AXDisclosedByRow=[row0], AXCell.actions=["AXShowMenu"]
    //   row[2]: AXDisclosureLevel=0, next section header "친구 10"
    //   row[3]: AXDisclosureLevel=1, AXDisclosedByRow=[row2], friend row "나"
    let mut tree = SyntheticTree::new();
    let header_row = tree.add("AXRow");
    let header_cell = tree.add("AXCell");
    let header_label = tree.add("AXStaticText");
    tree.set(header_label, "AXValue", AxValue::String("내 기본프로필".into()));
    tree.set(header_label, "AXIdentifier", AxValue::String("_NS:96".into()));
    tree.set(header_cell, "AXChildren", AxValue::Elements(vec![header_label]));
    tree.set(header_row, "AXChildren", AxValue::Elements(vec![header_cell]));
    tree.set(header_row, "AXDisclosureLevel", AxValue::Int(0));

    let self_row = tree.add("AXRow");
    let self_cell = tree.add("AXCell");
    let self_name = tree.add("AXStaticText");
    tree.set(self_name, "AXValue", AxValue::String("이현섭".into()));
    tree.set(self_cell, "AXChildren", AxValue::Elements(vec![self_name]));
    tree.actions.insert(self_cell, vec!["AXShowMenu".into()]);
    tree.set(self_row, "AXChildren", AxValue::Elements(vec![self_cell]));
    tree.set(self_row, "AXDisclosureLevel", AxValue::Int(1));
    tree.set(self_row, "AXDisclosedByRow", AxValue::Elements(vec![header_row]));
    tree.set(header_row, "AXDisclosedRows", AxValue::Elements(vec![self_row]));

    let next_header_row = tree.add("AXRow");
    let next_header_cell = tree.add("AXCell");
    let next_header_label = tree.add("AXStaticText");
    tree.set(next_header_label, "AXValue", AxValue::String("친구 10".into()));
    tree.set(
        next_header_cell,
        "AXChildren",
        AxValue::Elements(vec![next_header_label]),
    );
    tree.set(
        next_header_row,
        "AXChildren",
        AxValue::Elements(vec![next_header_cell]),
    );
    tree.set(next_header_row, "AXDisclosureLevel", AxValue::Int(0));

    let friend_row = tree.add("AXRow");
    let friend_cell = tree.add("AXCell");
    let friend_label = tree.add("AXStaticText");
    tree.set(friend_label, "AXValue", AxValue::String("나".into()));
    tree.set(friend_cell, "AXChildren", AxValue::Elements(vec![friend_label]));
    tree.actions.insert(friend_cell, vec!["AXShowMenu".into()]);
    tree.set(friend_row, "AXChildren", AxValue::Elements(vec![friend_cell]));
    tree.set(friend_row, "AXDisclosureLevel", AxValue::Int(1));
    tree.set(friend_row, "AXDisclosedByRow", AxValue::Elements(vec![next_header_row]));
    tree.set(
        next_header_row,
        "AXDisclosedRows",
        AxValue::Elements(vec![friend_row]),
    );

    assert_eq!(
        select_self_profile_cell(&tree, &[header_row, self_row, next_header_row, friend_row])
            .unwrap(),
        self_cell
    );
    // Without the "내 기본프로필" section header, fails closed
    assert_eq!(
        select_self_profile_cell(&tree, &[self_row, next_header_row, friend_row])
            .unwrap_err()
            .message(),
        "self_room_not_verified"
    );
    // Broken reverse link (AXDisclosedByRow != header_row) fails closed
    tree.set(self_row, "AXDisclosedByRow", AxValue::Elements(vec![next_header_row]));
    assert_eq!(
        select_self_profile_cell(&tree, &[header_row, self_row, next_header_row, friend_row])
            .unwrap_err()
            .message(),
        "self_room_not_verified"
    );
    tree.set(self_row, "AXDisclosedByRow", AxValue::Elements(vec![header_row]));
    // Ambiguous 2 disclosed rows fails closed
    tree.set(
        header_row,
        "AXDisclosedRows",
        AxValue::Elements(vec![self_row, friend_row]),
    );
    assert_eq!(
        select_self_profile_cell(&tree, &[header_row, self_row, next_header_row, friend_row])
            .unwrap_err()
            .message(),
        "self_room_not_verified"
    );
    tree.set(header_row, "AXDisclosedRows", AxValue::Elements(vec![self_row]));

    // Context menu on "내 기본프로필" has unique enabled "나와의 채팅"
    let menu = tree.add("AXMenu");
    let open_self = tree.add("AXMenuItem");
    tree.set(open_self, "AXTitle", AxValue::String("나와의 채팅".into()));
    tree.set(open_self, "AXEnabled", AxValue::Bool(true));
    let other_item = tree.add("AXMenuItem");
    tree.set(other_item, "AXTitle", AxValue::String("프로필 보기".into()));
    tree.set(other_item, "AXEnabled", AxValue::Bool(true));
    tree.set(menu, "AXChildren", AxValue::Elements(vec![open_self, other_item]));
    assert_eq!(select_self_chat_menu_item(&tree, &[menu]).unwrap(), open_self);

    // Opened self-chat window "이현섭" matches exact title & self-alias
    let self_win = tree.add("AXWindow");
    tree.set(self_win, "AXTitle", AxValue::String("이현섭".into()));
    let friend_win = tree.add("AXWindow");
    tree.set(friend_win, "AXTitle", AxValue::String("나".into()));
    tree.windows = vec![self_win, friend_win];

    assert_eq!(
        verify_opened_self_window(&tree, "이현섭", None, self_win).unwrap(),
        "이현섭"
    );
    assert_eq!(
        verify_opened_self_window(&tree, "이현섭", Some(self_win), self_win).unwrap(),
        "이현섭"
    );
    assert_eq!(
        verify_opened_self_window(&tree, "나와의 채팅", None, self_win).unwrap(),
        "이현섭"
    );
    // Homonym friend room "나" already open -> official self menu focused self_win ("이현섭"),
    // NOT friend_win -> MUST reject with self_room_not_verified!
    assert_eq!(
        verify_opened_self_window(&tree, "나", Some(friend_win), self_win)
            .unwrap_err()
            .message(),
        "self_room_not_verified"
    );
    // Requesting a different non-alias title fails closed
    assert_eq!(
        verify_opened_self_window(&tree, "다른 친구", None, self_win)
            .unwrap_err()
            .message(),
        "self_room_not_verified"
    );

    // Production transition guard (`resolve_self_menu_outcome`):
    // 1. If `main` was NOT proven focused before pressing the menu (e.g. friend window stayed focused),
    //    must reject immediately with `main_window_focus_not_observed` — never accept unchanged friend window!
    use kakaotalk_ax::macos_ax_logic::resolve_self_menu_outcome;
    let main_win = 999usize;
    let eq = |a: &usize, b: &usize| a == b;
    assert_eq!(
        resolve_self_menu_outcome(
            &main_win,
            Some(&friend_win),
            &[friend_win],
            &[friend_win],
            Some(&friend_win),
            eq
        )
        .unwrap_err()
        .message(),
        "main_window_focus_not_observed"
    );
    assert_eq!(
        resolve_self_menu_outcome(&main_win, None, &[friend_win], &[friend_win], Some(&friend_win), eq)
            .unwrap_err()
            .message(),
        "main_window_focus_not_observed"
    );

    // 2. Menu press failed / no-change (focus stays on `main_win`, no new chat opened):
    //    always returns Ok(None) so polling times out cleanly — never accepted by elapsed time!
    assert_eq!(
        resolve_self_menu_outcome(
            &main_win,
            Some(&main_win),
            &[friend_win],
            &[friend_win],
            Some(&main_win),
            eq
        )
        .unwrap(),
        None
    );

    // 3. Proven `main -> existing self_win` focus transition is accepted with `already_open = true`.
    assert_eq!(
        resolve_self_menu_outcome(
            &main_win,
            Some(&main_win),
            &[self_win, friend_win],
            &[self_win, friend_win],
            Some(&self_win),
            eq
        )
        .unwrap(),
        Some((&self_win, true))
    );

    // 4. Proven newly opened chat window is accepted with `already_open = false`.
    assert_eq!(
        resolve_self_menu_outcome(
            &main_win,
            Some(&main_win),
            &[friend_win],
            &[friend_win, self_win],
            Some(&main_win),
            eq
        )
        .unwrap(),
        None
    );

    assert_eq!(
        resolve_self_menu_outcome(
            &main_win,
            Some(&main_win),
            &[friend_win],
            &[friend_win, self_win],
            Some(&self_win),
            eq
        )
        .unwrap(),
        Some((&self_win, false))
    );

    // 5. Bound AX identity verification at dispatch time (`verify_bound_self_window`):
    //    - Missing bound identity -> self_room_not_verified
    //    - Matching unique window with same AX identity -> Ok(())
    //    - Window closed & replaced by a different AX element with the same title -> target_room_window_changed
    //    - Duplicate same-title windows -> target_room_window_ambiguous
    use kakaotalk_ax::macos_ax_logic::verify_bound_self_window;
    assert_eq!(
        verify_bound_self_window(&[self_win], None, eq)
            .unwrap_err()
            .message(),
        "self_room_not_verified"
    );
    assert!(verify_bound_self_window(&[self_win], Some(&self_win), eq).is_ok());
    assert_eq!(
        verify_bound_self_window(&[friend_win], Some(&self_win), eq)
            .unwrap_err()
            .message(),
        "target_room_window_changed"
    );
    assert_eq!(
        verify_bound_self_window(&[self_win, friend_win], Some(&self_win), eq)
            .unwrap_err()
            .message(),
        "target_room_window_ambiguous"
    );
    assert_eq!(
        verify_bound_self_window(&[], Some(&self_win), eq)
            .unwrap_err()
            .message(),
        "target_room_window_not_open"
    );
}

#[test]
fn folder_labels_and_room_row_facts_are_parsed() {
    use kakaotalk_ax::macos_ax_logic::{parse_folder_label, parse_room_row_labels, RoomRowFacts};

    assert_eq!(parse_folder_label("전체 폴더"), Some(("전체".into(), Some(0))));
    assert_eq!(parse_folder_label("안읽음 폴더, 새로운 메시지 47개"), Some(("안읽음".into(), Some(47))));
    assert_eq!(parse_folder_label("가상 폴더 이름 폴더, 새로운 메시지 2개"), Some(("가상 폴더 이름".into(), Some(2))));
    // Names with ", " stay whole; an unreadable count keeps the folder with an unknown count.
    assert_eq!(parse_folder_label("가족, 친구 폴더"), Some(("가족, 친구".into(), Some(0))));
    assert_eq!(parse_folder_label("가족, 친구 폴더, 새로운 메시지 3개"), Some(("가족, 친구".into(), Some(3))));
    assert_eq!(parse_folder_label("학교 폴더, 새로운 메시지 999+개"), Some(("학교".into(), None)));
    for bad in ["", "채팅방 폴더 관리", " 폴더", "학교 폴더, 다른 문구", "학교"] {
        assert_eq!(parse_folder_label(bad), None, "{bad:?}");
    }

    let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        parse_room_row_labels(&l(&["오픈채팅, 가상방", "102명", "오후 1:42, 알림 끄기, 핀 설정됨", "안읽음 1"])),
        RoomRowFacts {
            unread: Some(1),
            member_count: Some(102),
            last_message_time: Some("오후 1:42".into()),
            muted: Some(true),
            pinned: Some(true),
        }
    );
    // 1:1 room: no member count, no unread, plain time.
    assert_eq!(
        parse_room_row_labels(&l(&["가상 친구", "오전 9:05"])),
        RoomRowFacts {
            last_message_time: Some("오전 9:05".into()),
            muted: Some(false),
            pinned: Some(false),
            ..Default::default()
        }
    );
    // An unread label that is not a plain count is unknown, not 0.
    assert_eq!(parse_room_row_labels(&l(&["가상방", "오후 2:00", "안읽음 999+"])).unread, None);
    // Without a recognised last-activity label the flags are unknown, not false.
    let english = parse_room_row_labels(&l(&["Room", "2:00 PM, Muted"]));
    assert_eq!((english.muted, english.pinned, english.last_message_time), (None, None, None));
    for t in ["어제", "11월 3일", "2025. 11. 3."] {
        assert_eq!(parse_room_row_labels(&l(&["가상방", t])).last_message_time.as_deref(), Some(t));
    }
    // The name is never interpreted, even when it looks like a count or time.
    assert_eq!(parse_room_row_labels(&l(&["안읽음 5"])), RoomRowFacts::default());
    assert_eq!(parse_room_row_labels(&l(&["12명", "오후 2:13"])).member_count, None);
    // Unknown text is ignored.
    assert_eq!(parse_room_row_labels(&l(&["가상방", "다른 문구, 무언가"])), RoomRowFacts::default());
}

#[test]
fn the_self_chat_label_is_a_room_type_and_marks_the_own_chat_without_a_badge() {
    use kakaotalk_ax::macos_ax_logic::{match_room_name, room_base_name, room_row_is_self, split_room_type_prefix};
    // KakaoTalk Mac 26.10.0 lists the own chat as "나와의 채팅, <own name>" (no badge image,
    // no member count); its window is titled "<own name>".
    assert_eq!(split_room_type_prefix("나와의 채팅, 홍길동"), (Some("self_chat"), "홍길동"));
    assert_eq!(room_base_name("나와의 채팅, 홍길동"), "홍길동");
    assert_eq!(split_room_type_prefix("나와의 채팅"), (None, "나와의 채팅"));

    assert!(room_row_is_self("나와의 채팅, 홍길동", false, None));
    assert!(room_row_is_self("가상 친구", true, None), "the badge still counts");
    // A group room named like the self chat shows its member count.
    assert!(!room_row_is_self("나와의 채팅, 홍길동", false, Some(3)));
    assert!(!room_row_is_self("홍길동", false, None));
    assert!(!room_row_is_self("오픈채팅, 나와의 채팅, 홍길동", false, None));
    // A large group's count with a thousands separator still parses (and so is not self).
    let count = kakaotalk_ax::macos_ax_logic::parse_room_row_labels(&["나와의 채팅, 큰방".to_string(), "1,024명".to_string()]).member_count;
    assert_eq!(count, Some(1024));
    assert!(!room_row_is_self("나와의 채팅, 큰방", false, count));

    // A typed request picks only the self chat; an untyped one with a same-named friend is
    // ambiguous (both windows would be titled "홍길동").
    let list = ["홍길동", "나와의 채팅, 홍길동", "다른 방"];
    let typed = match_room_name("나와의 채팅, 홍길동", &list);
    assert_eq!((typed.base, typed.typed, typed.matching.clone(), typed.other_type), ("홍길동", true, vec![1], 1));
    assert_eq!(match_room_name("홍길동", &list).matching, vec![0, 1]);
}

#[test]
fn room_entries_mark_the_self_chat_row_by_label_and_require_self_opens_it() {
    let row_for = |tree: &mut SyntheticTree, labels: &[&str]| {
        let mut kids = Vec::new();
        for l in labels {
            let t = tree.add("AXStaticText");
            tree.set(t, "AXValue", AxValue::String((*l).into()));
            kids.push(t);
        }
        let cell = tree.add("AXCell");
        tree.set(cell, "AXChildren", AxValue::Elements(kids));
        let row = tree.add("AXRow");
        tree.set(row, "AXChildren", AxValue::Elements(vec![cell]));
        (row, cell)
    };
    let mut tree = SyntheticTree::new();
    let (self_row, self_cell) = row_for(&mut tree, &["나와의 채팅, 홍길동", "오전 12:24"]);
    let (group_row, _) = row_for(&mut tree, &["나와의 채팅, 가짜방", "3명", "어제"]);
    let table = tree.add("AXTable");
    tree.set(table, "AXVisibleRows", AxValue::Elements(vec![self_row, group_row]));
    let main = tree.add("AXWindow");
    tree.set(main, "AXChildren", AxValue::Elements(vec![table]));

    let (entries, _, _) = room_entries(&tree, main, false).unwrap();
    assert!(entries[0].is_self);
    assert!(!entries[1].is_self, "a group named like the self chat is not the self chat");
    assert_eq!(
        decide_room_open(&tree, &entries, "나와의 채팅, 홍길동", true).unwrap(),
        RoomLookupDecision::OpenCell(self_cell)
    );
    assert_eq!(decide_room_open(&tree, &entries, "홍길동", true).unwrap(), RoomLookupDecision::OpenCell(self_cell));
    assert_eq!(
        decide_room_open(&tree, &entries, "나와의 채팅, 가짜방", true).unwrap_err().message(),
        "self_room_not_verified"
    );
}

mod room_scroll_restore {
    use kakaotalk_ax::macos_ax_logic::{room_scroll_moved_by_user, room_scroll_should_restore};

    #[test]
    fn a_user_scroll_while_waiting_is_noticed_and_never_undone() {
        // The tool put the list at 0.40; while it waited the user scrolled to 0.65.
        assert!(room_scroll_moved_by_user(0.40, Some(0.65)));
        // Restoring then must not move it back, whatever the current value reads.
        assert!(!room_scroll_should_restore(true, Some(0.40), Some(0.65)));
        assert!(!room_scroll_should_restore(true, Some(0.40), Some(0.40)));
        // A user scroll after the tool finished waiting: current differs from where it left it.
        assert!(!room_scroll_should_restore(false, Some(0.40), Some(0.65)));
    }

    #[test]
    fn an_unreadable_value_never_restores_and_proves_no_move() {
        assert!(!room_scroll_should_restore(false, Some(0.40), None));
        assert!(!room_scroll_should_restore(false, None, Some(0.40)));
        assert!(!room_scroll_moved_by_user(0.40, None));
    }

    #[test]
    fn the_list_where_the_tool_left_it_is_put_back() {
        assert!(room_scroll_should_restore(false, Some(0.40), Some(0.4015)));
        assert!(!room_scroll_moved_by_user(0.40, Some(0.4015)));
        // An app correction is part of `expected` (read right after setting), so a list that
        // stayed at the corrected end value still counts as unmoved.
        assert!(room_scroll_should_restore(false, Some(1.0), Some(1.0)));
    }
}
