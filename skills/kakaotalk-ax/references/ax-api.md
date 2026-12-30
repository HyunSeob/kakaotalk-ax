# 카카오톡 네이티브 헬퍼 API (`kax`)

단일 네이티브 바이너리 `kax`가 제공하는 **18개 AX 도구**의 전체 스펙, 옵션, 반환 필드, 오류(`reason`) 코드 레퍼런스입니다.
macOS에서는 Accessibility(AX)·ScreenCaptureKit·Vision OCR을, Windows에서는 Win32·UI Automation·클립보드·WinRT OCR을 직접 호출합니다.

---

## 1. 호출 방식

- **MCP 서버**: `kax mcp`로 stdio 서버를 실행해 `kakaotalk_ax_*` 도구를 호출합니다.
- **CLI**: macOS·Windows 모두 아래 형식을 사용합니다. 인수 파일은 UTF-8 JSON 객체이며 인수가 필요 없는 메서드(`windows`, `rooms`, `folders`, `friends`)는 `--args-file`을 생략할 수 있습니다.

```bash
kax ax-call METHOD --args-file /absolute/path/arguments.json
```

일괄 조회 인수 예시:

```json
{"window_titles": ["방 A", "방 B"], "limit": 50, "close_after": true}
```

---

## 2. 메서드·MCP 도구 전체 목록

| 분류 | `kax ax-call` 메서드 및 인자 | MCP 도구 (`kax mcp`) | 플랫폼 |
|---|---|---|---|
| 창·방 | `windows` | `kakaotalk_ax_windows` | 공통 |
| 창·방 | `rooms` (`query=""`, `scroll=false`, `limit=300`, `folder=null`) | `kakaotalk_ax_rooms` | 공통 (`folder`: macOS) |
| 창·방 | `folders` | `kakaotalk_ax_folders` | macOS |
| 창·방 | `search_rooms` (`query`) | `kakaotalk_ax_search_rooms` | 공통 |
| 창·방 | `open_room` (`window_title`, `require_self=false`) | `kakaotalk_ax_open` | 공통 |
| 창·방 | `close_room` (`window_title`, `dismiss_modal=null`) | `kakaotalk_ax_close` | 공통 (`dismiss_modal`: macOS) |
| 창·방 | `members` (`window_title`, `limit=1000`) | `kakaotalk_ax_members` | macOS |
| 친구 | `friends` (`query=""`, `limit=100`) | `kakaotalk_ax_friends` | macOS |
| 친구 | `open_friend_chat` (`friend_name`) | `kakaotalk_ax_open_friend` | macOS |
| 친구 | `friend_avatar` (`friend_name`, `output_path=null`) | `kakaotalk_ax_friend_avatar` | macOS |
| 읽기·검색 | `read_messages` (`window_title`, `limit=50`, `offset=0`, `snapshot_id=""`, `from="newest"`) | `kakaotalk_ax_read` | 공통 (`from="oldest"`: macOS) |
| 읽기·검색 | `read_many` (`window_titles`, `limit=50`, `open_if_needed=true`, `close_after=false`, `max_workers=3`) | `kakaotalk_ax_read_many` | 공통 (Windows 순차) |
| 읽기·검색 | `load_more` (`window_title`, `pages=1`, `include_items=false`, `read_after=true`, `until_date=null`) | `kakaotalk_ax_load_more` | 공통 (`read_after`·`until_date`: macOS) |
| 읽기·검색 | `read_attachment` (`window_title`, `row_index`, `snapshot_id`, `output_path=null`, `ocr=false`) | `kakaotalk_ax_read_attachment` | 공통 |
| 읽기·검색 | `search_messages` (`window_title`, `query`, `limit=100`, `load_pages=0`, `case_sensitive=false`, `use_app_search=true`, `max_steps=10`, `context_rows=2`) | `kakaotalk_ax_search` | 공통 |
| 읽기·검색 | `close_search` (`window_title`) | `kakaotalk_ax_close_search` | 공통 |
| 전송 | `send_message` (`window_title`, `text`, `operation_id`, `wait_seconds=3`, `require_self=false`) | `kakaotalk_ax_send` | 공통 |
| 전송 | `send_result` (`operation_id`, `wait_seconds=0`) | `kakaotalk_ax_send_result` | 공통 |

---

## 3. 창·채팅방 탐색 및 열기/닫기

### `windows` / 단방향 채널 창 (macOS)
- 현재 열린 대화창의 원문 제목과 읽기 가능 여부를 조회합니다. 창을 열거나 올리지 않으며 초안·본문을 읽지 않습니다.
- 알림톡·비즈니스 채널처럼 입력창(composer)이 없는 단방향 채널 창도 대화 표가 정확히 하나이면 `readable: true`, `hasComposer: false`로 `open_room`·`read_messages`·`close_room`을 지원합니다(`composerCount` 함께 반환).
- `open_room`은 일반 채팅방이 그려지는 도중을 오인하지 않도록 입력창 없는 상태가 0.5초 유지될 때만 `hasComposer: false`로 인정합니다.
- `close_room`은 입력창이 0개이고 대화 표가 정확히 하나이면 초안 검사 없이 닫습니다(`hadComposer: false`). 이름표를 모르는 입력칸에 글이 있으면 `existing_draft_preserved`, 입력창이 2개 이상이면 `chat_composer_not_unique`로 차단합니다.
- 대화 표도 없는 창은 `channel_window_unreadable`, 단방향 창 전송은 `chat_composer_unavailable`, 메인 창은 `main_window_is_not_a_chat`입니다.
- `open_room`이 창을 열었지만 쓸 수 없는 창이면 `windowOpened: true`를 반환하며, `read_many`는 `close_after`와 무관하게 그 창을 다시 닫습니다.

### `rooms` · `folders` · `search_rooms`
- **기본 동작**: 현재 보이는 방 목록을 반환합니다. macOS는 AX 테이블 행 수 `reportedRowCount`를, Windows는 `null`을 반환합니다.
- **macOS 방 종류 접두어**: 목록 이름에는 `오픈채팅, `·`팀채팅, `·`나와의 채팅, `이 붙지만 창 제목에는 없습니다. 항목은 원문 `name`과 접두어를 뗀 `windowTitle`, `roomType`(`open_chat`·`team_chat`·`self_chat`·`null`), 그리고 행에 표시된 `unread`·`memberCount`·`lastMessageTime`·`muted`·`pinned`를 포함합니다(해석할 수 없으면 `null`).
  - `나와의 채팅, ` 접두어가 있고 인원 수가 없는 행을 `isSelf: true`로 표시합니다(같은 이름의 단체방은 인원 수가 있어 제외). 이는 목록 표시 기준 참고값이며, 실제 본인 방 검증은 `require_self=true`로 창 제목까지 확인합니다.
- **스크롤 수집 (`rooms(scroll=true, limit=300)`)**: 채팅 목록을 맨 위부터 한 페이지씩 스크롤하며 최대 `limit`개(1~1000)를 수집하고 원래 위치로 되돌립니다(`scope: "scrolled_room_list"`).
  - macOS는 화면 밖 행을 스크롤 없이 읽으면 행마다 AX 요청이 수 ms 걸려 느립니다(방 695개 기준 약 20초 vs 스크롤 약 6초).
  - Windows는 `WM_MOUSEWHEEL` + `PrintWindow` OCR로 페이지별 방 목록을 수집하고 겹치는 행을 순서대로 중복 제거한 뒤 원래 스크롤 위치로 복원합니다(`rowsSource: "windows_ocr+scroll"`, `historyComplete: false`, `reportedRowCount: null`).
  - `stopReason`: `complete` · `limit` · `end_of_list` · `no_new_rows` · `user_scrolled` · `tool_call_time_limit`.
  - `historyComplete: true`는 macOS에서 `reportedRowCount`개를 모두 읽었고 도중에 새 메시지 등으로 목록이 바뀌지 않았다(`listChanged: false`)는 뜻입니다.
  - 도중에 사용자가 스크롤하면 중단하고 위치를 되돌리지 않습니다(`userScrolled: true`, `scrollRestored: false`).
- **macOS 채팅방 폴더 (`folders`, `rooms(folder=...)`)**:
  - `folders`는 채팅 목록 상단 폴더의 `{name, index, unread, selected}`를 반환합니다.
  - `rooms(folder="안읽음")`은 `AXSelectedChildren`으로 폴더를 전환해 목록이 실제로 바뀐 것을 확인한 뒤 읽고(`scroll` 병행 가능), 실패하더라도 원래 폴더와 스크롤 위치로 되돌립니다(복원 최대 3초, 호출 한도를 소폭 초과할 수 있음). 결과에 `folder`·`folderChanged`·`folderRestored`가 포함됩니다.
  - 안 읽은 방을 골라 읽을 때는 `rooms(folder="안읽음")` 후 `read_many`를 사용합니다(방을 열면 읽음 처리됨).
  - 오류: `room_search_active`(방 검색어 입력 중), `folder_not_found`, `room_folder_name_ambiguous`, `room_folder_selection_unknown`(현재 폴더 판별 불가 시 변경 없음), `room_folder_reload_not_observed`, Windows는 `folder_unsupported`.
- **macOS 방 검색 바 (`search_rooms`)**:
  - `rooms`·`search_rooms`의 `searchOpen`이 검색 바 열림 여부를 알립니다. `search_rooms(query="")`는 검색어를 지우고 헤더 토글로 검색 바를 닫습니다(이미 닫혀 있으면 유지).
  - `open_room`(및 내부 호출하는 `read_many`·`search_messages`)이 방 검색을 사용한 뒤에는 원래 열림 상태와 검색어로 복원합니다(`roomSearchWasOpen`, `roomSearchRestored`는 열림 상태와 검색어가 모두 같을 때 `true`).
  - 방 검색 결과가 화면에 보이는 행보다 많으면(예: 이름 없는 단체방 `A, B`) 결과 목록을 끝까지 스크롤해 정확히 일치하는 방이 하나일 때만 그 행을 보이게 하여 열고 스크롤을 되돌립니다(`roomSearchScroll`에 읽은 수와 연 행 번호 기록).
  - 오류: `target_room_name_ambiguous`(동명 2개 이상), `room_search_results_incomplete`, `room_list_moved_by_user`(대기 중 사용자 스크롤; 현재 위치나 이동 위치를 못 읽은 경우 되돌리지 않고 `roomRowScrollRestored: false`).
- **Windows 목록 탐색**은 26.11 이상에서 Qt 6의 UI Automation(`windows_uia`), 26.10 이하에서 `PrintWindow`와 한국어 OCR(`windows_ocr`)을 사용합니다. 두 버전 모두 `rowIndex`, `textExact: false`, `unread`, `isSelf`를 제공합니다. Qt 목록은 접근성 이름을 분리하므로 쉼표가 들어간 방 이름과 미리보기, 읽지 않은 메시지 표시가 부정확할 수 있습니다. 방을 열지 않으므로 읽음(`1`) 처리가 발생하지 않습니다.

### `open_room` · `close_room`
- **이름·종류 매칭 (macOS)**:
  - `open_room`은 접두어가 붙은 이름(`"팀채팅, A"`)과 뗀 이름(`"A"`)을 모두 받습니다.
  - 접두어를 뗀 이름이 정확히 같은 방이 둘 이상이면 `target_room_name_ambiguous`로 중단합니다(내 이름과 같은 친구가 있는 경우도 포함).
  - 요청에 방 종류를 명시했는데 해당 종류의 방이 없으면 `room_type_mismatch`입니다.
  - 창 제목에는 종류가 없으므로, 다른 종류의 같은 이름 방이 목록에 있고 그 이름의 창이 이미 열려 있으면 `target_room_window_ambiguous`로 차단합니다.
- **본인 채팅방 (`require_self=true`)**:
  - macOS는 본인 배지/창 제목으로 확인하며, 채팅 목록에서 숨긴 자기 방은 친구 탭의 `내 기본프로필 → 나와의 채팅`으로 확인합니다. 전송 직전에도 같은 창인지 재확인합니다.
  - Windows에서 본인 프로필명을 모를 때는 `open_room("나와의 채팅", require_self=true)`로 열어 반환된 원문 `windowTitle`을 사용합니다(`send_message`는 항상 정확한 원문 제목만 허용).
- **안내 시트·대화상자 처리 (macOS)**:
  - 대화창에 안내 시트/대화상자(예: `"채팅방이 없습니다."`)가 떠 있으면 모든 도구가 `modal_dialog_present`로 멈추며, 창에 직접 붙은 시트면 읽기 전용으로 `modal: {texts, buttons, dismissible}`을 반환합니다(도구가 문구를 판단해 임의로 누르지 않음). 창 자식 조회 실패 시 `texts`/`buttons`가 비고 `dismissible: false`입니다.
  - 해제하려면 내용을 확인한 뒤 `close_room(window_title, dismiss_modal="<버튼 라벨>")`로 정확한 버튼 라벨을 전달합니다.
  - `dismissible: true`(시트 1개·버튼 1개·입력 요소 없음·모든 조회 성공)이고 라벨이 일치할 때만 창을 검사 → 누르기 직전 시트 재조회(동일 시트 확인) → 버튼 누름 → 직계 시트 0개 확인 → 창 닫기(`modalDismissed: true`)를 수행합니다.
  - 시트가 없는데 `dismiss_modal`을 넘기면 평소처럼 닫고 `modalDismissed: false`, 버튼을 눌러 창이 스스로 닫히면 `alreadyClosed: true`·`modalDismissed: true`입니다.
  - `read_many(close_after=true)`는 시트를 누르지 않고 `windowLeftOpen: true`와 `modal`을 반환합니다.
  - 오류: `modal_not_dismissible`, `modal_label_mismatch`, `modal_changed_before_press`(`modal`이 없으면 시트가 스스로 사라진 것이므로 다시 `close_room`), `modal_dismiss_not_confirmed`, `closed_window_not_observed`(시트는 사라졌으므로 다시 `close_room`), Windows는 `dismiss_modal_unsupported`.

### `members` (macOS)
- 열린 단체방(일반·팀·오픈채팅) 창의 `대화상대 N명` 버튼으로 목록 팝오버를 열어 최대 `limit`명(기본 1000, 1~3000)을 읽고 `AXCancel`로 닫습니다. 사용자가 이미 열어 둔 목록은 닫지 않습니다(`listWasOpen`).
- 화면 밖 행도 한 명당 약 15ms로 읽히므로 스크롤하지 않으며, 목록이 열린 상태에서도 같은 방의 읽기·검색이 팝오버를 대화 표로 오인하지 않습니다.
- 항목: `name`, `rowIndex`, `isSelf`(`badge me`), `role`(`badge openchat king`→`owner`, `badge openchat staff`→`staff`, 그 외 `null`), `badges`.
- 완료 판정: `memberCount`(버튼 표시 인원), `complete`(전원 읽기 성공), `skippedRows`(못 읽은 행 수), `stopReason`(`complete` · `limit` · `member_row_stalled` · `tool_call_time_limit`).
- 오류: `member_rows_unavailable`, `member_list_unavailable`(1:1방·나와의 채팅), Windows는 `member_list_unsupported`.

---

## 4. 친구 목록·1:1 대화창·프로필 썸네일 (macOS 전용)

세 도구 모두 키 입력과 마우스 클릭을 사용하지 않으며, 종료 시(실패·시간 한도 초과 포함) 친구 검색창(`friendSearchWasOpen`·`friendSearchRestored`), 원래 목록의 스크롤 위치(`friendListScrollRestored`), 시작 탭(`startedPane`·`paneRestored`)을 복원합니다. Windows에서는 각각 `friends_unsupported` · `open_friend_chat_unsupported` · `friend_avatar_unsupported`를 반환합니다.

### `friends(query="", limit=100)`
- 친구 탭 목록을 읽기만 합니다(버튼을 누르지 않음). 화면 밖 행도 AX로 읽어 스크롤하지 않습니다(친구 300명 약 6초, 호출 한도 50초, 행당 약 20ms).
- **`query` 지정 시**: 친구 탭 검색창에 검색어를 넣어(`AXSelectedText`) 앱의 검색 결과(부분 일치·대소문자 무시, 예: `mj`→`* mj *`)를 그대로 반환합니다. 본인 프로필은 검색에 나오지 않습니다.
  - 검색창에 이미 같은 검색어가 있더라도 현재 목록이 그 결과인지 보장할 수 없으므로 빈 검색어를 한 번 거쳐 다시 넣고 갱신을 확인합니다.
- **빈 `query`**: 전체 목록을 반환합니다. 열려 있던 검색어는 잠시 비웠다가 복원합니다.
  - `sections`: `{rowIndex, title, count}` (내 기본프로필·업데이트한 친구·생일인 친구·즐겨찾기·채널·친구 등). 즐겨찾기 친구는 즐겨찾기와 친구 섹션에 두 번 나오며, 내 기본프로필 행은 `isSelf: true`입니다.
  - `otherRows`: 친구가 아닌 행(`kind`: `summary` 생일·채널 요약, `nested_list` 업데이트한 친구 띠, `unknown`).
- **반환 필드**:
  - `items`: `{rowIndex, name, statusMessage, section, isSelf}` (`open_friend_chat`·`friend_avatar`에는 `name` 원문을 그대로 전달).
  - `searchResultCount`: 검색 결과 머리글의 수(결과가 없으면 개수 없는 머리글 1행 → `0`).
  - `unreadableRows`: 이름 또는 행의 자식·동작·라벨을 읽지 못한 행 번호.
  - `truncated`: `limit`(1~1000) 또는 내부 상한 5000행 도달 여부.
  - `complete`: 모든 행을 읽었고 `unreadableRows`가 없으며 검색 수와 일치할 때 `true`.
  - 섹션 머리글이나 행 수준을 못 읽으면 다음 머리글까지 `section`·`isSelf`는 `null`.
- **검증·오류**:
  - 검색어를 바꿀 때는 처음 20행의 이름으로 변경을 확인하며, 그 안에 못 읽는 행이 있거나, 요청과 다른 종류의 목록이 남아 있거나, 머리글조차 없는 로딩 상태면 `friend_search_not_observed`로 중단합니다(바꾸지 않은 전체 목록은 해당 행만 `unreadableRows`로 제외).
  - 사람 행이 있는데 이름을 하나도 못 읽으면 `friend_list_layout_unknown`.
  - 다 읽은 뒤 검색어·행 수·행 요소·읽은 행 내용을 재대조해 달라졌으면 `friend_list_changed_during_read`.
  - 원래 검색어로 복원할 때는 이전 목록(행 수와 처음 20행)이 다시 보인 뒤에만 스크롤을 되돌리며, 화면이 같아 변화를 확인할 수 없으면 빈 검색어를 한 번 거칩니다(확인 실패 시 `friendListScrollRestored: false`).

### `open_friend_chat(friend_name)`
- 채팅 목록에 아직 방이 없는 친구(처음 1:1로 보내는 상대)의 대화창을 엽니다. `open_room`이 `room_not_in_exposed_list`로 멈출 때 이 도구로 창을 연 뒤, 반환된 `windowTitle`로 `send_message`를 호출합니다(메시지는 보내지 않음).
- **동작 절차**:
  1. 메인 창에 초점을 준 뒤 친구 탭 검색창에 이름을 입력합니다(이전 검색어와 결과가 같으면 빈 검색어를 한 번 거쳐 갱신 확인).
  2. `Display Name`이 정확히 같은 친구가 **유일하게 1명**일 때만 검색어·일치 행·셀·창 목록·메인 창 초점(`AXFocusedWindow`)을 재대조한 뒤, 컨텍스트 메뉴(`AXShowMenu`)에서 `"채팅하기"`만 누릅니다(숨김·삭제·차단 미호출, 연 메뉴는 항상 닫음 `menuClosed`).
  3. 누른 뒤 새로 열려 **초점을 받은** 창 하나(또는 앱이 초점을 옮긴 기존 창)만 인정하고, 검색창·탭 복원 뒤 반환 직전에 그 창이 여전히 같은 제목의 유일한 창인지와 초점을 다시 확인합니다.
- **성공 반환**: `windowTitle`, `alreadyOpen`, `verifiedVia: "friends_chat_menu"`.
- **주의사항**:
  - 친구 확인의 효력은 열린 창에만 유효합니다. `send_message`는 제목으로 창을 다시 찾으므로 두 호출 사이에 창을 닫으면 같은 이름의 단체방이 대신 열릴 수 있습니다. 연 직후 바로 전송하고 창을 닫지 마세요.
  - 처음 연 빈 1:1 창은 메시지를 보내기 전까지 채팅 목록에 방을 만들지 않습니다.
  - 본인 프로필은 친구 검색에 나오지 않으므로 나와의 채팅은 `require_self=true`를 사용하세요.
  - 영어 UI 메뉴 이름(`"Chat"`)은 실측되지 않았습니다.
  - 복원 시 검색창에는 빈 검색어를 거치지 않으므로 이전 결과와 같아 갱신을 확인하지 못하면 `friendListRefreshObserved: false`가 나올 수 있습니다.
- **오류 코드**:
  - 탐색/상태: `friend_not_found`(`candidates` 최대 20개·`candidatesTruncated` 함께 반환), `friend_name_ambiguous`, `friend_row_unreadable`, `friend_rows_unavailable`, `friend_list_layout_unknown`, `friend_search_not_observed`, `search_value_unavailable`, `search_field_state_unreadable`, `pane_unknown`.
  - 메뉴/초점/창: `friend_list_changed`, `friend_chat_menu_item_not_unique`, `ax_action_failed`, `windows_changed_before_press`, `windows_unavailable`, `main_window_focus_not_observed`, `opened_window_not_focused`(`openedWindowTitle`, `windowOpened`), `friend_chat_title_mismatch`(`openedWindowTitle`, `windowOpened`), `target_room_window_ambiguous`, `window_title_unavailable`, `opened_window_changed`, `opened_window_focus_not_observed`.

### `friend_avatar(friend_name, output_path=null)`
- 이름이 정확히 같은 친구 1명의 목록 썸네일을 ScreenCaptureKit으로 잘라 PNG(`imagePath`, MCP는 이미지 콘텐츠 함께 반환)로 돌려줍니다. **화면 기록 권한**이 필요합니다.
- 사용자가 사진을 보고 대상을 확인하도록 보여 주는 참고 자료이며, 썸네일 로딩 완료를 AX로 알 수 없으므로 사진만으로 대상이 맞다고 단정하지 않습니다.
- `open_friend_chat`과 동일한 검색·단일 일치 규칙을 쓰며, 검색 머리글 수와 읽은 사람 행 수가 캡처 전후 모두 일치해야 합니다(`friend_search_incomplete`, 캡처 후 다르면 `friend_list_changed`).
- `프로필` 버튼 영역(화면상 40pt)을 0.25초 간격으로 두 번 캡처해 픽셀이 같을 때만 반환합니다(`friend_avatar_not_stable`). 결과는 `imageSource: "friends_list_thumbnail_crop"`, `originalImage: false`, `pointSize`, `width`·`height`(포인트의 2배 픽셀로 저장하므로 1배율 디스플레이에서는 확대되어 흐릿함). 프로필 팝업("프로필 보기")은 60pt로 크게 다르지 않고 팝오버와 채팅·통화 버튼을 띄우므로 사용하지 않습니다.
- 오류: `friend_not_found`(빈 결과 포함 `candidates`), `friend_name_ambiguous`, `friend_search_incomplete`, `friend_avatar_obscured`(팝오버·메뉴·시트 가림), `friend_avatar_overlay_unknown`, `friend_avatar_not_visible`(화면 밖), `friend_avatar_not_stable`, `friend_avatar_changed_during_capture`, `friend_list_changed`, `screen_recording_permission_required`.

---

## 5. 대화 읽기·이전 대화·첨부·검색

### `read_messages`
- 열린 창의 macOS AX 노출 행 또는 Windows 클립보드 원문에서 최신 기준 최대 **1000행**을 수집하고, 한 페이지에 `limit`(1~500)행씩 반환합니다.
- **페이지네이션**: `hasMore: true`이면 `nextOffset`과 `snapshotId`를 다음 호출의 `offset`·`snapshot_id`로 넘깁니다. 스냅샷이 달라지면 `snapshot_changed`가 반환되므로 `offset=0`부터 다시 읽으세요. 1000행 제한으로 오래된 행이 잘리면 `coverage.truncatedBefore`와 최상위 `warning`이 붙습니다.
- **macOS 메시지 메타데이터**:
  - `kind`: `text` · `attachment` · `file`(`file.name`·`size`·`expiresAt`) · `system`(`systemType`: `join`·`leave`·`kick`·`invite`·`role`·`hidden`·`deleted`·`notice`, `target`) · `date_separator` · `unclassified`. (`systemType`은 가운데 정렬 행의 문구 추정값.)
  - 보낸 사람: `sender`(그 행에 보이는 이름), `isSelf`, `groupSender`, `senderSource`(`row` · `inherited` 앞 행에 시각이 없어 이어받음 · `self_layout` 묶음 시작 이름 없는 행의 `AXFrame` 오른쪽 정렬 확인 · `not_own_layout` 오른쪽이 아닌 이름 없는 행 → `groupSender: null`). 말풍선 위치 확인으로 50~60행 기준 약 0.1~0.4초 추가 소요됩니다. 이름 칸과 파일 이름은 시각·`수정됨`·`안읽음` 판정에 섞지 않습니다.
  - 기타: `timeText` · `groupTimeText`(묶음 끝 시각), `date`(ISO) · `dateText`(위쪽 최근 날짜 구분선 기준), `unreadCount`("안읽음 N"), `edited`("수정됨"), `truncated`(500자 UTF-16 절단 여부).
  - 하위 호환 개수(`textMessageCount`·`unclassifiedRowCount`·`attachmentRowCount`)는 이전 버전 전송 저널 호환을 위해 `system`은 텍스트, `date_separator`·`file`은 미분류로 집계합니다.
- **macOS `from="oldest"`**:
  - 가장 오래된 행부터 센 `offset`으로 1000행 제한 없이 `limit`≤500행씩 읽습니다(`coverage.scope: "rows_from_oldest_loaded"`, `historyComplete: false`).
  - 아래에 새 메시지가 와도 위치가 고정되며, 위쪽에 더 오래된 행이 불러와지면 `snapshot_changed`, 읽는 도중 행이 바뀌면 `transcript_changed_during_read`가 반환됩니다(2페이지부터 첫 페이지 `snapshotId` 필수).
  - 날짜·내 메시지 맥락을 맞추기 위해 페이지 위 30행과 필요 시 첫 날짜 구분선까지 최대 300행을 추가 탐색합니다(`coverage.dateSearch`: `page`·`above`·`none_above`·`not_found`·`failed`, 못 찾으면 `null`).
  - `hasMore`·`total`은 불러온 전체 기준, 종류별 개수는 해당 페이지 기준이며 `exposedOldestDate`는 첫 페이지에만 포함됩니다.
  - `from="oldest"`의 `snapshotId`는 `read_attachment`에 쓸 수 없습니다(첨부는 기본 `from="newest"`의 `snapshotId` 사용). 화면 밖 행이라 500행에 약 17~35초 걸립니다. Windows는 `read_from_oldest_unsupported`.
- **`exposedOldestDate` vs `oldestDate` (macOS)**:
  - `coverage.exposedOldestDate`(`load_more` 요약에도 포함)는 1000행 제한과 무관하게 현재 불러온 가장 오래된 날짜 구분선입니다(잘린 읽기는 처음 120행 안에서 탐색, 없으면 `null`, 같은 `snapshotId`의 페이지 간 달라질 수 있음). 맨 위 행이 하루 중간부터 시작하면 그 위에 더 이른 날의 행이 일부 있을 수 있습니다.
  - `oldestDate`는 실제로 읽은 최신 1000행 안의 가장 오래된 날짜입니다.

### `read_many`
- 1~20개 방을 읽습니다. macOS는 최대 4개 워커(`max_workers`, 기본 3)로 병렬, Windows는 포커스·클립보드 보호를 위해 순차 조회합니다(`parallel: false`).
- 일부 방이 실패해도 `items`에 방별 결과를 보존합니다(`status: "partial"` 시 방별 `reason` 확인).
- `open_room`이 확인한 실제 창 제목으로 읽고 닫으며, 결과에 실제 제목 `windowTitle`과 요청 이름 `requestedTitle`이 함께 담깁니다.
- `close_after: true`는 이번 호출이 새로 연 창만 닫으며 기존 창과 초안을 보존합니다. 안내 시트로 닫지 못한 창은 `windowLeftOpen: true`와 `modal`을 반환합니다.

### `load_more`
- 열린 대화창에서 이전 대화를 최대 `pages`(1~10)단계 요청합니다. 전체 과거 기록의 완전성은 보장하지 않습니다(`historyComplete: false`, `endOfHistory: null`).
- **기본 응답(macOS 요약)**: 본문 대신 단계별 행 수(`steps`), `after` 요약(`snapshotId`·`total`·`oldestDate`·`newestDate`·`rowsTruncated`·`truncatedBefore`), `exposedOldestDate`, `warning`, `itemsIncluded: false`를 반환합니다. 본문은 반환된 `snapshotId`로 `read_messages`를 호출해 읽고, 본문까지 한 번에 받으려면 `include_items=true`를 지정합니다(`steps` 전체와 `after.items` 반환; 실패 응답과 Windows는 기존 형식 유지).
- **macOS 추가 옵션**:
  - `read_after=false`: 마지막 최신 1000행 읽기를 건너뛰어 몇 초 안에 끝내고 `steps`·`loadStopReason`·`exposedOldestDate`·`readAfter: false`만 반환합니다(`after` 없음, `snapshotId: null`, `include_items=true`와 병용 불가).
  - `until_date="YYYY-MM-DD"`: 맨 위 날짜 구분선(맨 위 6행, 없으면 처음 120행 내)이 지정 날짜 이하이면 `loadStopReason: "until_date"`로 멈춥니다(그 날짜 시작까지 불러왔다는 뜻이며 대화의 처음은 아님).
  - Windows에서 두 옵션을 쓰면 `load_more_options_unsupported`.
- **단계 판정 (macOS)**: 단계마다 맨 위 6행을 확인해 맨 위 행이 바뀌거나 행 수가 5행 이상 늘어야 로드된 것으로 인정합니다(`loadProbe: "first_rows"`). 맨 위 행을 못 읽으면 행 수 비교로 폴백합니다(`loadProbe: "step_row_counts"`, 이때 `until_date` 정지 미적용). 불러오지 못한 단계가 나오면 `loadStopReason: "no_new_rows"`로 멈추며(일시적일 수 있으므로 필요 시 재호출), 시간 초과 시 `tool_call_time_limit`입니다.

### `read_attachment`
- `read_messages`(기본 `from="newest"`)에서 얻은 `kind: "attachment"` 행의 `rowIndex`와 최신 `snapshotId`로 사진 영역을 PNG(`imagePath`, MCP는 이미지 콘텐츠 포함)로 반환합니다.
- 기본값은 `ocr=false`이며 텍스트 추출이 필요할 때만 `ocr=true`를 지정합니다. `output_path` 미지정 시 임시 PNG가 생성되며, 지정 시 존재하지 않는 절대 경로여야 합니다.
- macOS 14.2+ 및 화면 기록 권한이 필요합니다. Windows는 `PrintWindow`로 캡처합니다. 구버전은 필요 시 스크롤 후 가능한 범위에서 위치를 복원합니다. Qt 6에서는 현재 화면의 사진과 복사한 첨부 행을 고유하게 연결할 수 있을 때만 저장하며, 위치를 확인할 수 없으면 `attachment_position_not_verified`로 중단합니다.

### `search_messages` · `close_search`
- `use_app_search=true`(기본): 대화창 내 앱 검색의 이전 결과를 최대 `max_steps`(1~50)회 방문하며 주변 `context_rows`(0~10)행과 함께 반환합니다. `load_pages`(0~10)를 주면 검색 전 이전 대화를 먼저 요청합니다(`historyLoad`에 단계별 행 수 포함).
- `use_app_search=false`: 앱 검색 UI를 건드리지 않고 현재 노출된 본문에서만 문자 그대로 검색합니다.
- macOS는 최신 **5000행**까지 읽어 검색하며, 그보다 오래된 노출 행이 있으면 `unsearchedRowRange`(`start`·`end`·`count`)로 미검색 범위를 알립니다. 이 경로에서는 말풍선 위치를 읽지 않아 `isSelf`가 `null`일 수 있습니다.
- `searchVerified: false` 또는 `partial`은 검색 동작의 결과를 확인하지 못했다는 뜻입니다. 겹치는 스냅샷 때문에 같은 메시지가 중복 포함될 수 있으며, `close_search`는 초안을 건드리지 않고 검색 UI만 닫습니다.

---

## 6. 메시지 전송 및 결과 확인

### `send_message` · `send_result`
- **입력 제약**: `operation_id`는 1~128자의 영문·숫자·`_.:-`, `text`는 공백 제외 비어 있지 않은 최대 16,000 UTF-8 바이트, `wait_seconds`는 0~20초(기본 `send_message` 3초, `send_result` 0초).
- **저널과 멱등성**: 전송 직전 본문 해시와 함께 본인 전용 파일(`0600`)에 기록합니다. 같은 `operation_id`는 재전송하지 않으며, 다른 방이나 다른 본문에 재사용하면 거부합니다.
- **관찰 기반 확인 (`observed_in_ax`)**:
  - `observed_in_ax`는 새 본문 행 출현과 빈 입력창을 관찰했다는 뜻이며 작성자·서버 ACK·상대방 읽음 확인이 아닙니다.
  - macOS는 대화창 전체가 아니라 끝부분(전송 전 마지막 15행, 전송 후 그 시작부터 끝까지 최대 80행)만 읽어 전송 전 행의 순서 유지, 행 수 증가, 새 행 중 보낸 본문의 정확히 1회 출현, 내 메시지 쪽(오른쪽 정렬) 위치를 모두 확인합니다(위치를 못 읽으면 확정하지 않음).
  - **단일 이모지**: 카카오톡이 큰 이미지로 그리므로 내 쪽의 설명 없는 이미지 행 1개가 새로 생기면 `reason: "new_emoji_image_row_and_empty_composer"`로 관찰합니다(이모지 종류는 AX로 판별 불가).
  - **500자 초과 메시지**: 카카오톡이 500자(UTF-16 단위, 이모지 2, 경계에 걸친 그래핌 클러스터는 통째로, CRLF는 예외로 분할)에서 앞부분과 `…`로 줄여 표시하므로 그 절단 형태와 일치하는지로 확인합니다.
- **미확정 결과 처리**: 타임아웃이나 `outcome_unknown`에서는 **새 `operation_id`로 재발송하지 말고** 원래 ID로 `send_result`만 호출하세요(`send_result`는 창을 열거나 재전송하지 않고 읽기만으로 재확인합니다).
- **구버전(Python) 저널 이전**: `kax migrate-journal` 또는 첫 `send_message`/`send_result` 호출 시 구버전 기록(`~/.config/kakaotalk-reader/ax-send-operations` 또는 `%LOCALAPPDATA%\kakaotalk-ax\ax-send-operations`)이 단방향으로 자동 이전됩니다. 이전 결과가 `partial`이면 해당 ID의 전송·조회가 차단되므로 `sourceDir`의 손상된 원본을 백업에서 복구한 뒤 다시 실행하세요.

---

## 7. 공통 제약·재시도·시간 한도

- **일시적 창 탐색 실패 재시도 (macOS)**: UI를 건드리기 전 단계에서 `main_window_not_unique` 또는 읽기 중 `target_room_window_not_open`이 발생하면 0.3초 뒤 1회 자동 재시도합니다(`retriedAfter`). `send_message`·`send_result`는 방 열기와 확인 읽기 경로를 재시도하지 않습니다.
- **권한 안내**: `accessibility_permission_required` 응답에는 권한을 켜야 할 위치 `hint`와 실제 실행 파일 `executablePath`가 함께 포함됩니다.
- **macOS AX 시간 한도 환경변수**:
  - `KAX_READ_TIMEOUT_SECS` (기본 `8`, 범위 `1..120`): 읽기가 **멈춘 채로** 이 시간이 지나면 `accessibility_read_limit`으로 중단합니다. 행을 하나 읽을 때마다 타이머가 초기화되므로 꾸준히 읽히는 동안에는 끊기지 않습니다.
  - `KAX_CALL_TIMEOUT_SECS` (기본 `120`, 범위 `5..600`): `read_messages`·`load_more`·`search_messages` 도구 호출 1회 전체 시간 한도입니다. 초과 시 `tool_call_time_limit`(`load_more`는 `loadStopReason: "tool_call_time_limit"`). `read_many`는 방마다 별도 적용합니다.
- **macOS 화면 밖 행 성능**: macOS 카카오톡은 화면 밖 행의 AX 요청마다 셀을 새로 생성해 행당 수십 ms가 걸립니다(보이는 행은 1ms 미만). 수천 행 읽기에는 수십 초가 걸릴 수 있습니다.
- **Windows 안전장치**:
  - 미실행(`app_not_running`), 미로그인(`not_logged_in`), 잠금모드(`lock_mode_active`), 모달(`modal_dialog_present`), 동명 열린 창(`target_room_window_ambiguous`), 기존 초안(`existing_draft_preserved`) 시 차단합니다.
  - 포커스·클립보드 개입 직전 사용자의 실시간 입력이 감지되면 작업을 끊지 않고 `user_input_active`로 중단하며, 사용 후 포커스와 다중 포맷 클립보드를 복원합니다.
