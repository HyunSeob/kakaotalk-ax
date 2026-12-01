//! A sheet blocking a room window: reported read-only (`modal`), pressed only by
//! `close(dismiss_modal)`. Shapes follow KakaoTalk Mac 26.10.0; texts are fictional or the app's
//! own wording.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};

use kakaotalk_ax::ax_core::{AxDriver, AxEngine, KakaoBackend};
use kakaotalk_ax::error::Result;
use kakaotalk_ax::macos_ax_logic::{inspect_modal, modal_gone, SheetTree};

/// A fake AX tree: element id → (role, text or label, children); ids in `broken` fail every
/// lookup, `broken_children` only their children lookup.
#[derive(Default)]
struct Tree {
    nodes: HashMap<usize, (&'static str, &'static str, Vec<usize>)>,
    broken: HashSet<usize>,
    broken_children: HashSet<usize>,
}

impl Tree {
    fn add(&mut self, id: usize, role: &'static str, text: &'static str, children: Vec<usize>) -> &mut Self {
        self.nodes.insert(id, (role, text, children));
        self
    }
}

impl SheetTree for Tree {
    type El = usize;
    fn children(&self, el: &usize) -> Option<Vec<usize>> {
        if self.broken.contains(el) || self.broken_children.contains(el) {
            return None;
        }
        Some(self.nodes.get(el)?.2.clone())
    }
    fn role(&self, el: &usize) -> Option<String> {
        (!self.broken.contains(el)).then(|| self.nodes.get(el).map(|n| n.0.to_string()))?
    }
    fn text(&self, el: &usize) -> Option<String> {
        (!self.broken.contains(el)).then(|| self.nodes.get(el).map(|n| n.1.to_string()))?
    }
    fn label(&self, el: &usize) -> Option<String> {
        self.text(el)
    }
}

/// Window 1 with a transcript and a sheet 10 holding the given children.
fn window_with_sheet(sheet_children: Vec<usize>) -> Tree {
    let mut t = Tree::default();
    t.add(1, "AXWindow", "", vec![2, 10]).add(2, "AXScrollArea", "", vec![]).add(10, "AXSheet", "", sheet_children);
    t.add(11, "AXStaticText", "채팅방이 없습니다.", vec![]).add(12, "AXButton", "확인", vec![]);
    t.add(13, "AXButton", "취소", vec![]).add(14, "AXCheckBox", "다시 보지 않기", vec![]);
    t.add(15, "AXImage", "", vec![]).add(16, "AXGroup", "", vec![11, 12]);
    t
}

#[test]
fn one_sheet_with_one_button_and_only_texts_is_dismissible() {
    let t = window_with_sheet(vec![15, 11, 12]);
    let m = inspect_modal(&t, &1).unwrap();
    assert_eq!(m.texts, vec!["채팅방이 없습니다."]);
    assert_eq!(m.buttons, vec!["확인"]);
    assert!(m.dismissible);
    assert_eq!(m.button, Some(12));
    // Inside a group too; any wording (no list of known texts).
    let t = window_with_sheet(vec![16]);
    assert!(inspect_modal(&t, &1).unwrap().dismissible);
}

#[test]
fn two_buttons_an_input_or_a_second_sheet_are_reported_but_not_dismissible() {
    for children in [vec![11, 12, 13], vec![11, 12, 14], vec![11]] {
        let m = inspect_modal(&window_with_sheet(children.clone()), &1).unwrap();
        assert!(!m.dismissible, "{children:?}");
        assert_eq!(m.button, None);
    }
    let mut t = window_with_sheet(vec![11, 12]);
    t.add(1, "AXWindow", "", vec![2, 10, 20]).add(20, "AXDialog", "", vec![]);
    assert!(!inspect_modal(&t, &1).unwrap().dismissible);
}

#[test]
fn any_failed_lookup_makes_it_not_dismissible() {
    // A second button whose lookup fails must not leave "one button".
    let mut t = window_with_sheet(vec![11, 12, 13]);
    t.broken.insert(13);
    let m = inspect_modal(&t, &1).unwrap();
    assert!(!m.dismissible);
    // The sheet's own children unreadable.
    let mut t = window_with_sheet(vec![11, 12]);
    t.broken_children.insert(10);
    assert!(!inspect_modal(&t, &1).unwrap().dismissible);
    // The window's children unreadable: reported as unknown, never dismissible.
    let mut t = window_with_sheet(vec![11, 12]);
    t.broken_children.insert(1);
    let m = inspect_modal(&t, &1).unwrap();
    assert!(!m.dismissible && m.buttons.is_empty());
}

#[test]
fn no_direct_sheet_is_not_described() {
    let mut t = Tree::default();
    t.add(1, "AXWindow", "", vec![2]).add(2, "AXScrollArea", "", vec![]);
    assert_eq!(inspect_modal(&t, &1), None);
}

#[test]
fn gone_only_when_the_children_were_read_and_hold_no_sheet() {
    let mut t = window_with_sheet(vec![11, 12]);
    assert_eq!(modal_gone(&t, &1), Some(false));
    t.add(1, "AXWindow", "", vec![2]);
    assert_eq!(modal_gone(&t, &1), Some(true));
    t.broken_children.insert(1);
    assert_eq!(modal_gone(&t, &1), None, "a failed lookup is never taken as gone");
    let mut t = window_with_sheet(vec![11, 12]);
    t.broken.insert(10);
    assert_eq!(modal_gone(&t, &1), None, "a sheet whose role cannot be read is not gone");
}

fn modal() -> Value {
    json!({"texts": ["채팅방이 없습니다."], "buttons": ["확인"], "dismissible": true})
}

/// A room whose window a sheet blocks: reads and opens stop with `modal`; close presses only
/// with the exact label.
struct Blocked {
    controls: Mutex<Vec<Map<String, Value>>>,
}

impl AxDriver for Blocked {
    fn call(&self, _action: &str, _titles: &[String], _text: Option<&str>) -> Result<Value> {
        Ok(json!({"status": "blocked", "reason": "modal_dialog_present", "modal": modal()}))
    }
    fn control(&self, action: &str, args: &Map<String, Value>) -> Result<Value> {
        let mut logged = args.clone();
        logged.insert("action".to_string(), json!(action));
        self.controls.lock().unwrap().push(logged);
        let title = args.get("windowTitle").cloned().unwrap_or(Value::Null);
        Ok(match (action, args.get("dismissModal").and_then(|v| v.as_str())) {
            ("open", _) => json!({"status": "blocked", "reason": "modal_dialog_present", "windowTitle": title,
                                  "windowOpened": true, "modal": modal()}),
            ("close", Some("확인")) => json!({"status": "ok", "windowTitle": title, "modalDismissed": true}),
            ("close", Some(_)) => json!({"status": "blocked", "reason": "modal_label_mismatch", "modal": modal()}),
            ("close", None) => json!({"status": "blocked", "reason": "modal_dialog_present", "windowTitle": title,
                                      "modal": modal()}),
            ("rooms", _) => json!({"status": "ok", "items": [], "searchOpen": false}),
            (other, _) => panic!("unexpected {other}"),
        })
    }
    fn capture_attachment(&self, _: &str, _: i64, _: &[Value], _: usize, _: bool) -> Result<Value> {
        unreachable!()
    }
}

fn engine() -> (Arc<Blocked>, AxEngine<Blocked>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let d = Arc::new(Blocked { controls: Mutex::new(Vec::new()) });
    (Arc::clone(&d), AxEngine::with_roots(d, dir.path().join("ui"), dir.path().join("operations")), dir)
}

#[test]
fn close_presses_only_with_the_label_the_caller_names() {
    let (driver, e, _d) = engine();
    let plain = e.close_room("Closed").unwrap();
    assert_eq!(plain["reason"], "modal_dialog_present");
    assert_eq!(plain["modal"], modal());
    let wrong = e.close_room_with("Closed", Some("취소")).unwrap();
    assert_eq!(wrong["reason"], "modal_label_mismatch");
    let done = e.close_room_with("Closed", Some("확인")).unwrap();
    assert_eq!(done["modalDismissed"], true);
    let sent: Vec<Option<Value>> = driver.controls.lock().unwrap().iter().map(|a| a.get("dismissModal").cloned()).collect();
    assert_eq!(sent, vec![None, Some(json!("취소")), Some(json!("확인"))]);
    assert!(e.close_room_with("Closed", Some(" ")).is_err());
}

#[test]
fn reads_report_the_sheet_and_read_many_leaves_the_window_open() {
    let (driver, e, _d) = engine();
    let read = e.read_messages("Closed", 10, 0, "").unwrap();
    assert_eq!(read["reason"], "modal_dialog_present");
    assert_eq!(read["modal"], modal());
    let out = e.read_many(&["Closed".to_string()], 10, true, true, 1).unwrap();
    assert_eq!(out["items"][0]["modal"], modal());
    assert_eq!(out["items"][0]["windowLeftOpen"], true);
    assert_eq!(out["cleanup"][0]["windowLeftOpen"], true);
    // Nothing was pressed: the cleanup close carried no label.
    assert!(driver.controls.lock().unwrap().iter().all(|a| a.get("dismissModal").is_none()));
}
