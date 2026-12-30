use kakaotalk_ax::ax_core::KakaoBackend;
use kakaotalk_ax::error::{KaxError, Result};
use kakaotalk_ax::win32_api::*;
use kakaotalk_ax::win32_clipboard::{ClipboardBackend, ForegroundGuard};
use kakaotalk_ax::win32_dispatch::WindowsDispatchBackend;
use kakaotalk_ax::win32_image::Frame;
use kakaotalk_ax::win32_rows::OcrLine;
use kakaotalk_ax::win32_uia::*;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    qt: bool,
    login: bool,
    locked: bool,
    modal: bool,
    disabled: bool,
    ad: bool,
    legacy: bool,
    offline: bool,
    hidden: bool,
    chat: bool,
    other: bool,
    duplicate: bool,
    duplicate_uia_mismatch: bool,
    hidden_self_profile: bool,
    tooltip: bool,
    no_preview_self_row: bool,
    tab: bool,
    room_search: Option<String>,
    search: Option<String>,
    submitted: bool,
    focused: bool,
    previous: usize,
    draft: String,
    sent: usize,
    history: String,
    clicks: usize,
    fg: usize,
    photo: bool,
    wheels: usize,
    lost_focus: bool,
    interrupted: bool,
    disable_send: bool,
    unconfirmed: bool,
    race: bool,
}
#[derive(Clone)]
struct Desktop(Arc<Mutex<State>>);
impl Desktop {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
}
type Driver = WindowsDispatchBackend<Desktop, Desktop, Desktop, Desktop>;
fn setup() -> (tempfile::TempDir, Arc<Desktop>, Driver) {
    let temp = tempfile::tempdir().unwrap();
    let state = State {
        qt: true,
        fg: 1,
        history: "[A] [AM 2:11] hello\r\n".into(),
        ..Default::default()
    };
    let d = Arc::new(Desktop(Arc::new(Mutex::new(state))));
    let mut driver = Driver::new(d.clone(), d.clone(), d.clone(), d.clone());
    driver.qt.win.ui_root = temp.path().join("ui");
    driver.qt.win.state_root = temp.path().join("send");
    (temp, d, driver)
}
impl Win32Api for Desktop {
    fn handles(&self, parent: Option<usize>) -> Vec<usize> {
        let s = self.state();
        match parent {
            None => [
                (1, s.qt),
                (2, s.chat),
                (3, s.modal),
                (4, s.ad),
                (5, s.duplicate),
                (6, s.tooltip),
                (10, s.legacy),
            ]
            .into_iter()
            .filter_map(|(h, visible)| visible.then_some(h))
            .collect(),
            Some(4) => vec![40],
            Some(10) if !s.offline => vec![11],
            _ => vec![],
        }
    }
    fn title(&self, h: usize) -> Result<String> {
        Ok(match h {
            1 | 10 => "KakaoTalk",
            2 | 5 => "Ada",
            4 | 6 => "KakaoTalkUI",
            11 => "OnlineMainView_1",
            _ => "",
        }
        .into())
    }
    fn class_name(&self, h: usize) -> String {
        match h {
            10 => "EVA_Window_Dblclk",
            11 => "EVA_ChildWindow",
            40 => "Chrome_WidgetWin_0",
            _ => "Qt6128QWindowIcon",
        }
        .into()
    }
    fn dlg_ctrl_id(&self, _: usize) -> i32 {
        132
    }
    fn pid(&self, h: usize) -> u32 {
        if matches!(h, 10 | 11) {
            101
        } else {
            100
        }
    }
    fn process(&self, pid: u32) -> (String, u64) {
        (
            if pid == 100 {
                "kakaotalkui.exe"
            } else {
                "kakaotalk.exe"
            }
            .into(),
            55,
        )
    }
    fn is_window(&self, h: usize) -> bool {
        self.handles(None).contains(&h)
    }
    fn is_window_visible(&self, h: usize) -> bool {
        h != 10 || !self.state().hidden
    }
    fn is_window_enabled(&self, h: usize) -> bool {
        h != 1 || !self.state().disabled
    }
    fn is_iconic(&self, _: usize) -> bool {
        false
    }
    fn get_parent(&self, _: usize) -> usize {
        0
    }
    fn get_owner(&self, h: usize) -> usize {
        if matches!(h, 3 | 4 | 6) {
            1
        } else {
            0
        }
    }
    fn no_activate(&self, h: usize) -> bool {
        matches!(h, 4 | 6)
    }
    fn get_ancestor_root(&self, h: usize) -> usize {
        h
    }
    fn get_dpi_for_window(&self, _: usize) -> u32 {
        96
    }
    fn get_foreground_window(&self) -> usize {
        self.state().fg
    }
    fn set_foreground_window(&self, h: usize) -> bool {
        self.state().fg = h;
        true
    }
    fn bring_window_to_top(&self, _: usize) -> bool {
        true
    }
    fn show_window_async(&self, _: usize, _: i32) -> bool {
        true
    }
    fn get_async_key_state(&self, _: i32) -> i16 {
        0
    }
    fn window_from_point(&self, _: i32, _: i32) -> usize {
        self.state().fg
    }
    fn control_text(&self, _: usize) -> Result<String> {
        panic!()
    }
    fn set_text(&self, _: usize, _: &str) -> Result<()> {
        panic!()
    }
    fn replace_edit(&self, _: usize, _: &str) -> Result<()> {
        panic!()
    }
    fn post(&self, h: usize, code: u32, _: usize, _: isize) -> Result<()> {
        assert_eq!((h, code), (2, WM_CLOSE));
        self.state().chat = false;
        Ok(())
    }
    fn click(&self, _: usize, _: i32, _: i32, _: bool, _: bool) -> Result<()> {
        panic!()
    }
    fn wheel(&self, h: usize, delta: i32) -> Result<()> {
        assert_eq!((h, delta), (2, 360));
        self.state().wheels += 1;
        Ok(())
    }
    fn tick(&self) -> u32 {
        42
    }
    fn last_input(&self) -> Result<u32> {
        Ok(if self.state().interrupted { 99 } else { 42 })
    }
    fn idle(&self, _: u32) -> Result<u32> {
        Ok(42)
    }
    fn focus_hwnd(&self, h: usize) -> Result<usize> {
        Ok(h)
    }
    fn focus_child(&self, _: usize) -> Result<()> {
        panic!()
    }
    fn activate_foreground(
        &self,
        h: usize,
        _: Option<&mut std::collections::HashSet<u32>>,
        _: f64,
    ) -> bool {
        self.set_foreground_window(h)
    }
    fn pump_messages(&self) {}
    fn input_keys(&self, keys: &[(u16, bool)], _: u32) -> Result<()> {
        let mut s = self.state();
        assert_eq!(s.fg, 2);
        if keys.contains(&(VK_RETURN, false)) {
            assert!(s.focused);
            s.submitted = true
        }
        Ok(())
    }
    fn send_input(&self, _: &[InputEvent]) -> Result<()> {
        Ok(())
    }
    fn cursor(&self) -> Result<(i32, i32)> {
        Ok((0, 0))
    }
    fn mouse_click(&self, _: i32, _: i32, _: u32) -> Result<()> {
        let mut s = self.state();
        if s.fg == 1 {
            s.clicks += 1;
            if s.clicks % 2 == 0 {
                s.chat = true;
                s.fg = 2
            }
        } else {
            s.focused = false
        }
        Ok(())
    }
    fn mouse_move_event(&self, _: i32, _: i32, _: u32) -> Result<InputEvent> {
        panic!()
    }
    fn arm_list(&self, _: usize) -> Result<()> {
        panic!()
    }
    fn clear_selection(&self, _: usize) -> Result<()> {
        panic!()
    }
    fn rect(&self, _: usize, _: bool) -> Result<Rect> {
        Ok((0, 0, 380, 600))
    }
    fn point(&self, _: usize, x: i32, y: i32, _: bool) -> Result<(i32, i32)> {
        Ok((x, y))
    }
    fn dpi_aware(&self) -> DpiGuard {
        DpiGuard::noop()
    }
    fn capture(&self, _: usize) -> Result<Frame> {
        let frame = Frame::new(380, 600, vec![180; 380 * 600 * 4]);
        Ok(if self.state().photo {
            frame.fill(90, 150, 220, 270, (20, 20, 20))
        } else {
            frame
        })
    }
}
impl OcrBackend for Desktop {
    fn check_available(&self, _: &str) -> Result<()> {
        panic!()
    }
    fn recognize(&self, _: &str, _: &Frame) -> Result<Vec<OcrLine>> {
        Ok(vec![])
    }
}
impl ClipboardBackend<Desktop> for Desktop {
    fn copy_chat(
        &self,
        pid: u32,
        perform: &mut dyn FnMut(&mut ForegroundGuard<'_, Desktop>) -> Result<()>,
        guard: &mut ForegroundGuard<'_, Desktop>,
        check: &mut dyn FnMut() -> Result<()>,
    ) -> Result<String> {
        assert_eq!(pid, 100);
        perform(guard)?;
        check()?;
        let text = self.state().history.clone();
        if text.is_empty() {
            return Err(KaxError::blocked("clipboard_copy_not_observed"));
        }
        Ok(text)
    }
}
struct Element(Desktop, &'static str);
impl UiaElement for Element {
    fn invoke(&self) -> Result<()> {
        let mut s = self.0.state();
        match self.1 {
            "tab" => s.tab = true,
            "search" => s.search = Some(String::new()),
            "rooms" => s.room_search = Some(String::new()),
            "close_rooms" => s.room_search = None,
            "close" => s.search = None,
            "up" => s.previous += 1,
            "send" => {
                let text = std::mem::take(&mut s.draft);
                s.sent += 1;
                if s.unconfirmed {
                    return Err(KaxError::blocked("uia_element_unavailable"));
                }
                s.history.push_str(&format!("[Ada] [AM 2:12] {text}\r\n"));
            }
            _ => panic!("unexpected invoke"),
        }
        Ok(())
    }
    fn value(&self) -> Result<String> {
        let s = self.0.state();
        Ok(match self.1 {
            "draft" => s.draft.clone(),
            "query" => s.search.clone().unwrap(),
            "filter" => s.room_search.clone().unwrap(),
            _ => panic!(),
        })
    }
    fn set_value(&self, text: &str) -> Result<()> {
        let mut s = self.0.state();
        match self.1 {
            "draft" => {
                s.draft = text.into();
                if s.race {
                    s.draft.push('!');
                    s.interrupted = true;
                }
            }
            "query" => s.search = Some(text.into()),
            "filter" => s.room_search = Some(text.into()),
            _ => panic!(),
        }
        Ok(())
    }
    fn toggled(&self) -> Result<bool> {
        Ok(self.0.state().tab)
    }
    fn selected(&self) -> Result<bool> {
        Ok(false)
    }
    fn focus(&self) -> Result<()> {
        assert_eq!(self.1, "query");
        self.0.state().focused = true;
        Ok(())
    }
    fn focused(&self) -> Result<bool> {
        let s = self.0.state();
        Ok(self.1 == "query" && s.focused && !s.lost_focus)
    }
}
impl Desktop {
    fn node(&self, key: &'static str, control: i32, class: &str, name: &str, rect: Rect) -> Node {
        Node {
            control,
            name: name.into(),
            class: format!("{class}_QMLTYPE_987"),
            automation_id: String::new(),
            enabled: true,
            offscreen: false,
            rect,
            element: Rc::new(Element(self.clone(), key)),
        }
    }
}
impl UiaApi for Desktop {
    fn root(&self, h: usize) -> Result<Node> {
        let s = self.state();
        let (class, name) = match h {
            1 if s.login => ("LoginWindow", "KakaoTalk"),
            1 => ("MainWindow", "KakaoTalk"),
            2 => ("NormalChatWindow", "Ada"),
            5 if s.duplicate_uia_mismatch => ("NormalChatWindow", ""),
            5 => ("NormalChatWindow", "Ada"),
            3 => ("TalkMsgBox", "Notice"),
            6 => ("ToolTipWindow", "KakaoTalkUI"),
            _ => panic!("unexpected UIA root {h}"),
        };
        Ok(self.node("", WINDOW, class, name, (0, 0, 380, 600)))
    }
    fn descendants(&self, h: usize) -> Result<Vec<Node>> {
        let s = self.state();
        let at = (10, 50, 90, 80);
        let node = |key, ctrl, cls, name| self.node(key, ctrl, cls, name, at);
        if h == 1 {
            if s.locked {
                return Ok(vec![node("", PANE, "LockModeView", "")]);
            }
            let mut t = vec![node("tab", TAB_ITEM, "TabMenuButton", "Chats")];
            if s.tab {
                t.push(node("rooms", BUTTON, "BlackIconButton", "통합검색 Ctrl+F"));
                if s.room_search.is_some() {
                    t.push(node("filter", EDIT, "TextField", "채팅방, 참여자 검색"));
                    t.push(node("close_rooms", BUTTON, "GrayIconButton", "닫기"));
                }
                t.push(node("", LIST, "ChatRoomList", "Chats"));
                t.push(node(
                    "",
                    LIST_ITEM,
                    "ThreadStorageDelegate",
                    "Threads, hello",
                ));
                t.push(node(
                    "",
                    LIST_ITEM,
                    "ChatRoomItemDelegate",
                    if s.no_preview_self_row {
                        "나와의 채팅, Ada"
                    } else {
                        "나와의 채팅, Ada, hello, world, AM 2:11"
                    },
                ));
                t.push(node("", BUTTON, "ControlButton", "닫기"));
            }
            return Ok(t);
        }
        let mut t = vec![
            node(
                "",
                BUTTON,
                "TalkProfile",
                if s.other {
                    "Ada"
                } else {
                    "나와의 채팅, 채팅방 프로필"
                },
            ),
            node("search", BUTTON, "IconButton", "Search"),
            node("", BUTTON, "ControlButton", "Close"),
            self.node("", PANE, "ChatViewFooterNormal", "", (0, 490, 380, 600)),
            self.node("draft", EDIT, "TextObjectTextArea", "", (10, 510, 340, 540)),
        ];
        if s.hidden_self_profile {
            let mut hidden = node("", BUTTON, "TalkProfile", "나와의 채팅, 채팅방 프로필");
            hidden.offscreen = true;
            t.push(hidden);
        }
        let mut send = self.node(
            "send",
            BUTTON,
            "AbstractButton",
            "Send",
            (300, 550, 360, 580),
        );
        send.enabled = !s.disable_send && !s.draft.is_empty();
        t.push(send);
        if !s.history.is_empty() {
            t.push(self.node(
                "",
                TEXT,
                "CommonChatItemDelegate",
                if s.photo { "Photo" } else { "hello" },
                (0, 130, 360, 280),
            ))
        }
        if s.search.is_some() {
            t.push(node("query", EDIT, "TextField", "Search messages"));
            t.push(node("close", BUTTON, "GrayIconButton", "Close"));
            if s.submitted {
                t.push(node("up", BUTTON, "GrayIconButton", "위로"))
            }
        }
        Ok(t)
    }
}

#[test]
fn dispatch_rechecks_processes_and_visibility() {
    let (_root, d, k) = setup();
    assert_eq!(k.windows().unwrap()["source"], "windows_uia");
    d.state().qt = false;
    assert_eq!(k.windows().unwrap()["reason"], "app_not_running");
    assert!(matches!(
        k.read_messages("Ada", -1, 0, ""),
        Err(KaxError::Validation(_))
    ));
    d.state().legacy = true;
    assert_eq!(k.windows().unwrap()["source"], "windows_win32");
    d.state().qt = true;
    assert_eq!(k.windows().unwrap()["reason"], "app_window_ambiguous");
    d.state().hidden = true;
    assert_eq!(k.windows().unwrap()["processId"], 100);
    d.state().hidden = false;
    d.state().offline = true;
    assert_eq!(k.windows().unwrap()["processId"], 100);
    d.state().login = true;
    assert_eq!(k.windows().unwrap()["reason"], "not_logged_in");
    d.state().login = false;
    d.state().offline = false;
    d.state().locked = true;
    assert_eq!(k.windows().unwrap()["processId"], 101);
    d.state().locked = false;
    d.state().login = true;
    assert_eq!(k.windows().unwrap()["processId"], 101);
}
#[test]
fn login_lock_owned_message_box_migration_and_banner() {
    let (_root, d, k) = setup();
    d.state().login = true;
    assert_eq!(k.windows().unwrap()["reason"], "not_logged_in");
    d.state().login = false;
    d.state().locked = true;
    assert_eq!(k.windows().unwrap()["reason"], "lock_mode_active");
    d.state().locked = false;
    d.state().ad = true;
    assert_eq!(k.windows().unwrap()["status"], "ok");
    d.state().modal = true;
    assert_eq!(k.windows().unwrap()["reason"], "modal_dialog_present");
    d.state().modal = false;
    d.state().disabled = true;
    assert_eq!(
        k.open_room("Ada", false).unwrap()["reason"],
        "modal_dialog_present"
    );
}
#[test]
fn tabs_filter_threads_open_verify_close_and_restore_filter() {
    let (_root, d, k) = setup();
    assert_eq!(k.build("read").unwrap()["status"], "built");
    let v = k.rooms("ada", false, 10, None).unwrap();
    assert_eq!(v["totalExposed"], 1);
    assert_eq!(v["items"][0]["preview"], "hello, world");
    assert_eq!(v["items"][0]["isSelf"], true);
    assert_eq!(k.search_rooms("Ada").unwrap()["searchQuery"], "Ada");
    let opened = k.open_room("나와의 채팅", true).unwrap();
    assert_eq!(opened["windowTitle"], "Ada");
    assert_eq!(opened["isSelf"], true);
    assert_eq!(d.state().room_search.as_deref(), Some("Ada"));
    assert_eq!(k.open_room("Ada", true).unwrap()["alreadyOpen"], true);
    assert_eq!(k.search_rooms("").unwrap()["searchQuery"], "");
    d.state().other = true;
    assert_eq!(
        k.open_room("Ada", true).unwrap()["reason"],
        "self_chat_unverified"
    );
    d.state().duplicate = true;
    assert_eq!(
        k.close_room("Ada").unwrap()["reason"],
        "target_room_window_ambiguous"
    );
    d.state().duplicate = false;
    assert_eq!(k.close_room("Ada").unwrap()["alreadyClosed"], false);
    assert_eq!(k.close_room("Ada").unwrap()["alreadyClosed"], true);
}
#[test]
fn clipboard_blank_snapshot_change_batch_and_cleanup() {
    let (_root, d, k) = setup();
    let many = k.read_many(&["Ada".into()], 10, true, true, 1).unwrap();
    assert_eq!(many["succeeded"], 1);
    assert_eq!(many["cleanup"][0]["status"], "ok");
    assert!(!d.state().chat);
    d.state().chat = true;
    let v = k.read_messages("Ada", 10, 0, "").unwrap();
    assert_eq!(v["items"][0]["text"], "hello");
    d.state().history.clear();
    assert_eq!(
        k.read_messages("Ada", 10, 0, v["snapshotId"].as_str().unwrap())
            .unwrap()["status"],
        "snapshot_changed"
    );
    assert_eq!(k.read_messages("Ada", 10, 0, "").unwrap()["total"], 0);
}
#[test]
fn load_and_search_never_press_enter_without_edit_focus() {
    let (_root, d, k) = setup();
    d.state().chat = true;
    assert_eq!(k.load_more("Ada", 1).unwrap()["status"], "ok");
    assert_eq!(d.state().wheels, 1);
    d.state().lost_focus = true;
    let v = k
        .search_messages("Ada", "hello", 3, 0, false, true, 2, 0)
        .unwrap();
    assert_eq!(v["stopReason"], "search_query_changed");
    assert!(!d.state().submitted);
    d.state().lost_focus = false;
    let v = k
        .search_messages("Ada", "hello", 3, 0, false, true, 2, 0)
        .unwrap();
    assert_eq!(v["searchVerified"], true);
    assert_eq!(v["total"], 1);
    assert_eq!(d.state().previous, 1);
    assert_eq!(k.close_search("Ada").unwrap()["alreadyClosed"], false);
    assert_eq!(k.close_search("Ada").unwrap()["alreadyClosed"], true);
}
#[test]
fn send_guard_draft_self_and_idempotency() {
    let (_root, d, k) = setup();
    d.state().chat = true;
    d.state().draft = "메시지 입력".into();
    let send = || {
        k.send_message("Ada", "mock only", "test-qt", 0., true)
            .unwrap()
    };
    assert_eq!(send()["reason"], "existing_draft_preserved");
    assert_eq!(
        k.close_room("Ada").unwrap()["reason"],
        "existing_draft_preserved"
    );
    assert_eq!(d.state().draft, "메시지 입력");
    d.state().draft.clear();
    d.state().other = true;
    assert_eq!(send()["reason"], "self_chat_unverified");
    d.state().other = false;
    assert_eq!(send()["status"], "observed_in_ax");
    assert_eq!(send()["deduplicated"], true);
    assert_eq!(
        k.send_result("test-qt", 0.).unwrap()["status"],
        "observed_in_ax"
    );
    assert_eq!(d.state().sent, 1);
    assert!(k
        .send_message("Ada", "changed", "test-qt", 0., true)
        .is_err());
}
#[test]
fn attachment_requires_a_unique_visible_marker_and_box() {
    let (root, d, k) = setup();
    d.state().chat = true;
    d.state().photo = true;
    d.state().history = "[Ada] [AM 2:11] Photo\r\n".into();
    let path = root.path().join("photo.png");
    let v = k.read_messages("Ada", 10, 0, "").unwrap();
    let out = k
        .read_attachment(
            "Ada",
            0,
            v["snapshotId"].as_str().unwrap(),
            path.to_str(),
            true,
        )
        .unwrap();
    assert_eq!(out["width"], 130);
    assert!(path.exists());
    d.state().history.push_str("[Ada] [AM 2:12] Photo\r\n");
    let v = k.read_messages("Ada", 10, 0, "").unwrap();
    assert_eq!(
        k.read_attachment("Ada", 0, v["snapshotId"].as_str().unwrap(), None, false)
            .unwrap()["reason"],
        "attachment_position_not_verified"
    );
}

#[test]
fn failed_dispatch_clears_only_the_unchanged_helper_draft() {
    let (_root, d, k) = setup();
    d.state().chat = true;
    d.state().disable_send = true;
    let disabled = k
        .send_message("Ada", "test", "disabled", 0., false)
        .unwrap();
    assert_eq!(disabled["reason"], "send_button_not_enabled");
    assert!(d.state().draft.is_empty());
    d.state().disable_send = false;
    d.state().race = true;
    let changed = k.send_message("Ada", "test", "changed", 0., false).unwrap();
    assert_eq!(changed["reason"], "composer_text_not_exact");
    assert_eq!(d.state().draft, "test!");
    assert_eq!(d.state().sent, 0);
}

#[test]
fn invoke_failure_cannot_be_retried_by_replaying_the_operation() {
    let (_root, d, k) = setup();
    d.state().chat = true;
    d.state().unconfirmed = true;
    let send = || {
        k.send_message("Ada", "mock", "uncertain", 0., true)
            .unwrap()
    };
    assert_eq!(send()["status"], "outcome_unknown");
    assert_eq!(send()["nativeSendCalls"], 0);
    assert_eq!(
        k.send_result("uncertain", 0.).unwrap()["status"],
        "outcome_unknown"
    );
    assert_eq!(d.state().sent, 1);
}

#[test]
fn interruption_and_unsupported_options_never_touch_the_chat() {
    let (_root, d, k) = setup();
    d.state().interrupted = true;
    assert_eq!(
        k.open_room("Ada", false).unwrap()["reason"],
        "user_input_active"
    );
    assert_eq!(
        k.rooms("", true, 1, None).unwrap()["reason"],
        "room_list_scroll_unsupported"
    );
    assert_eq!(k.folders().unwrap()["reason"], "folder_unsupported");
    assert_eq!(k.friends("", 10).unwrap()["reason"], "friends_unsupported");
    assert_eq!(d.state().clicks, 0);
}

#[test]
fn review_guards_homonym_hidden_profile_draft_search_tooltip_and_terminal_result() {
    let (_root, d, k) = setup();
    d.state().chat = true;

    // L2: non-activating Qt ToolTipWindow does not block as a modal.
    d.state().tooltip = true;
    assert_eq!(k.windows().unwrap()["status"], "ok");
    d.state().tooltip = false;

    // H1: same-title window with mismatched UIA name blocks instead of falling back to sibling.
    d.state().duplicate = true;
    d.state().duplicate_uia_mismatch = true;
    assert_eq!(
        k.send_message("Ada", "nope", "h1-op", 0., false).unwrap()["reason"],
        "target_room_window_changed"
    );
    assert_eq!(d.state().sent, 0);
    d.state().duplicate = false;
    d.state().duplicate_uia_mismatch = false;

    // H2: offscreen self TalkProfile cannot satisfy require_self on another chat.
    d.state().other = true;
    d.state().hidden_self_profile = true;
    assert_eq!(
        k.send_message("Ada", "nope", "h2-op", 0., true).unwrap()["reason"],
        "self_chat_unverified"
    );
    assert_eq!(d.state().sent, 0);
    d.state().other = false;
    d.state().hidden_self_profile = false;

    // H3: in-chat search refuses VK_RETURN while a composer draft exists.
    d.state().draft = "unsent draft".into();
    let searched = k
        .search_messages("Ada", "hello", 3, 0, false, true, 1, 0)
        .unwrap();
    assert_eq!(searched["stopReason"], "existing_draft_preserved");
    assert!(!d.state().submitted);
    assert_eq!(d.state().draft, "unsent draft");
    d.state().draft.clear();

    // M3: two-token self-chat row without preview still parses as self.
    d.state().no_preview_self_row = true;
    let rooms = k.rooms("", false, 10, None).unwrap();
    assert_eq!(rooms["items"][0]["name"], "Ada");
    assert_eq!(rooms["items"][0]["isSelf"], true);
    assert!(rooms["items"][0]["preview"].is_null());
    d.state().no_preview_self_row = false;

    // M1: terminal send_result stays readable with original source even under app_window_ambiguous or app exit.
    let sent = k
        .send_message("Ada", "recorded", "m1-op", 0., true)
        .unwrap();
    assert_eq!(sent["status"], "observed_in_ax");
    assert_eq!(sent["source"], "windows_uia");
    d.state().legacy = true;
    let res_ambig = k.send_result("m1-op", 0.).unwrap();
    assert_eq!(res_ambig["status"], "observed_in_ax");
    assert_eq!(res_ambig["source"], "windows_uia");
    d.state().qt = false;
    d.state().legacy = false;
    let res_closed = k.send_result("m1-op", 0.).unwrap();
    assert_eq!(res_closed["status"], "observed_in_ax");
    assert_eq!(res_closed["source"], "windows_uia");

    // L1: unsupported Windows features preserve *_unsupported even when no app is running.
    assert_eq!(k.folders().unwrap()["reason"], "folder_unsupported");
    assert_eq!(k.members("Ada", 10).unwrap()["reason"], "member_list_unsupported");
    assert_eq!(
        k.rooms("", true, 10, None).unwrap()["reason"],
        "room_list_scroll_unsupported"
    );
}
