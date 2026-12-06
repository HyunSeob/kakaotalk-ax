# 카카오톡 네이티브 헬퍼 API (`kax`)

전체 API는 아래 18개 AX 도구다.
단일 네이티브 바이너리 `kax`가 macOS에서는 Accessibility(AX)·ScreenCaptureKit·Vision OCR을, Windows에서는 Win32·클립보드·WinRT OCR을 직접 호출한다.

| `kax ax-call` 메서드 | MCP 도구 (`kax mcp`) |
|---|---|
| `windows` | `kakaotalk_ax_windows` |
| `rooms` (`query=""`, `scroll=false`, `limit=300`, `folder=null`) | `kakaotalk_ax_rooms` |
| `folders` | `kakaotalk_ax_folders` |
| `search_rooms` (`query`) | `kakaotalk_ax_search_rooms` |
| `open_room` (`window_title`, `require_self=false`) | `kakaotalk_ax_open` |
| `open_friend_chat` (`friend_name`) | `kakaotalk_ax_open_friend` |
| `friends` (`query=""`, `limit=100`) | `kakaotalk_ax_friends` |
| `friend_avatar` (`friend_name`, `output_path=null`) | `kakaotalk_ax_friend_avatar` |
| `close_room` (`window_title`) | `kakaotalk_ax_close` |
| `members` (`window_title`, `limit=1000`) | `kakaotalk_ax_members` |
| `read_messages` (`window_title`, `limit=50`, `offset=0`, `snapshot_id=""`) | `kakaotalk_ax_read` |
| `read_attachment` (`window_title`, `row_index`, `snapshot_id`, `output_path=null`, `ocr=false`) | `kakaotalk_ax_read_attachment` |
| `read_many` (`window_titles`, `limit=50`, `open_if_needed=true`, `close_after=false`, `max_workers=3`) | `kakaotalk_ax_read_many` |
| `load_more` (`window_title`, `pages=1`) | `kakaotalk_ax_load_more` |
| `search_messages` (`window_title`, `query`, `limit=100`, `load_pages=0`, `case_sensitive=false`, `use_app_search=true`, `max_steps=10`, `context_rows=2`) | `kakaotalk_ax_search` |
| `close_search` (`window_title`) | `kakaotalk_ax_close_search` |
| `send_message` (`window_title`, `text`, `operation_id`, `wait_seconds=3`, `require_self=false`) | `kakaotalk_ax_send` |
| `send_result` (`operation_id`, `wait_seconds=0`) | `kakaotalk_ax_send_result` |

CLI는 macOS·Windows 모두 `kax ax-call METHOD --args-file FILE` 형태를 사용한다.
인수 파일은 위 키의 UTF-8 JSON 객체이며 `windows`/`rooms`는 생략할 수 있다.

일괄 조회 인수 예시:

```json
{"window_titles":["방 A","방 B"],"limit":50,"close_after":true}
```

`read_many`는 일부 방이 실패해도 `items`에 방별 결과를 보존한다. `partial`이면 `reason`을 확인한다.
`close_after`는 그 호출이 새로 연 창에만 적용한다. 원래 열린 창과 작성 중인 초안은 보존한다. Windows는 `parallel=false`로 응답한다.

`rooms`/`search_rooms`의 `items`는 현재 보이는 방이다. macOS AX 테이블의 행 수는 `reportedRowCount`다. Windows는 이 값을 `null`로 반환한다.

macOS `folders`는 채팅 목록 위 "채팅방 폴더" 목록에서 `{name, index, unread, selected}`를 읽는다. `rooms(folder=이름)`은 폴더 목록의 `AXSelectedChildren`으로 그 폴더를 고르고(마우스 없음) 방 목록을 읽은 뒤(`scroll`과 함께 사용 가능) 원래 폴더로 되돌린다. 결과에 `folder`(`name`·`index`·`unread`), `folderChanged`, `folderRestored`가 붙는다. 방 검색어가 있으면 `room_search_active`, 이름이 없으면 `folder_not_found`, 같은 이름이 여럿이면 `room_folder_name_ambiguous`. `rooms` 항목에는 `unread`·`memberCount`·`lastMessageTime`·`muted`·`pinned`가 있다.

macOS에서 입력창(composer)이 없는 단방향 채널 창(알림톡 등)은 대화 표가 하나면 읽을 수 있다(`windows`의 `hasComposer=false`). `close_room`은 입력창이 0개면 초안 검사 없이 닫고, 2개 이상이면 `chat_composer_not_unique`로 막는다. 대화 표가 없으면 `channel_window_unreadable`, 전송은 `chat_composer_unavailable`이다. `open_room`이 쓸 수 없는 창을 열었으면 `windowOpened=true`를 돌려주고, `read_many`는 그런 창을 항상 다시 닫는다. 메인 창은 계속 `main_window_is_not_a_chat`이다.

macOS `members(window_title, limit=N)`은 열린 단체방 창의 `대화상대 N명` 버튼으로 목록 팝오버를 열고, 최대 N명(1~3000)을 읽은 뒤 `AXCancel`로 닫는다. 사용자가 이미 열어 둔 목록은 읽기만 하고 닫지 않는다(`listWasOpen`). 항목은 `name`·`rowIndex`·`isSelf`(`badge me`)·`role`(`badge openchat king`→`owner`, `badge openchat staff`→`staff`)·`badges`다. `memberCount`는 버튼의 숫자이고, `complete=true`는 그만큼 모두 읽었다는 뜻이다. `stopReason`은 `complete`·`limit`·`member_row_stalled`·`tool_call_time_limit`이고, 읽지 못한 행 수는 `skippedRows`다. 목록 행 자체를 읽지 못하면 `member_rows_unavailable`이다. 버튼이 없으면(1:1방·나와의 채팅) `member_list_unavailable`, Windows는 `member_list_unsupported`.

macOS `rooms(scroll=true, limit=N)`은 채팅 목록을 맨 위부터 스크롤하며 `rowIndex` 기준으로 최대 N개(1~1000)를 모으고 원래 스크롤 위치로 되돌린다(`scope=scrolled_room_list`). `stopReason`은 `complete`·`limit`·`end_of_list`·`no_new_rows`·`user_scrolled`·`tool_call_time_limit` 중 하나이고, `historyComplete=true`는 `reportedRowCount`개를 모두 읽었고 도중에 목록이 바뀌지 않았다(`listChanged=false`)는 뜻이다. 사용자가 도중에 목록을 스크롤하면 멈추고 위치를 되돌리지 않는다(`userScrolled=true`). Windows는 `room_list_scroll_unsupported`로 막는다.
macOS에서 `require_self=true`는 본인 배지가 있는 방을 목록에서 열어 실제 채팅 창을 확인한다. 목록에서 숨긴 자기 방은 친구 탭의 ‘내 기본프로필 → 나와의 채팅’으로 확인한다. 전송 직전에도 같은 창인지 검사한다.
macOS `open_friend_chat(friend_name)`은 친구 목록에서 1:1 대화창을 연다. 채팅 목록에 방이 없는 친구에게 처음 보낼 때 `open_room`/`send_message`가 `room_not_in_exposed_list`로 멈추면 이 메서드로 창을 연 뒤 반환된 `windowTitle`로 `send_message`를 호출한다(두 단계로 나눠 전송 대상은 기존처럼 정확한 창 제목으로만 정한다). 친구 탭 검색창에 이름을 넣고(키 입력 없이 `AXSelectedText`) `Display Name`이 정확히 같은 친구가 하나일 때만 셀의 `AXShowMenu` → "채팅하기"를 누른다. 없으면 `friend_not_found`(본인은 친구 검색에 나오지 않음, 나와의 채팅은 `require_self=true`. 앱 검색이 그 이름으로 찾은 친구 이름을 `candidates`(최대 20개, 더 있으면 `candidatesTruncated`)로 붙인다), 동명이인 `friend_name_ambiguous`, 목록 구조를 모르면 `friend_list_layout_unknown`, 이름을 못 읽은 행이 있으면 `friend_row_unreadable`(행 목록을 못 읽으면 `friend_rows_unavailable`), 검색 결과 갱신을 3초 안에 확인하지 못하거나 검색 전 목록을 읽지 못하면 `friend_search_not_observed`(이전 검색어와 결과가 같아 목록이 그대로면 빈 검색어를 한 번 거쳐 갱신을 확인한다), 원래 검색어를 못 읽으면 `search_value_unavailable`, 검색창 상태를 판별할 헤더를 다 읽지 못하면 `search_field_state_unreadable`(아무것도 바꾸지 않음), 시작 탭을 모르면 `pane_unknown`(아무것도 바꾸지 않음)이다. 메인 창 초점을 먼저 잡고 친구를 고르며, 누르기 직전 검색어·유일한 일치 행·셀을 다시 대조해 다르면 `friend_list_changed`. 메뉴 항목이 없으면 `friend_chat_menu_item_not_unique`, 앱이 거부하면 `ax_action_failed`이고, 연 메뉴는 항상 닫는다(`menuClosed`). 창 목록·초점은 메뉴를 열기 전과 누르기 직전에 다시 확인해 그사이 창이 생기거나 사라지면 `windows_changed_before_press`(창 목록을 읽지 못하면 `windows_unavailable`), 초점이 메인 창이 아니면 `main_window_focus_not_observed`이다. 초점은 `AXFocusedWindow`만 증거로 쓴다. 누른 뒤 새로 열려 초점을 받은 창 하나(또는 앱이 초점을 옮긴 기존 창)만 인정한다. 새 창이 초점을 받지 않으면 `opened_window_not_focused`, 제목이 다르면 `friend_chat_title_mismatch`(둘 다 `openedWindowTitle`, `windowOpened`), 같은 제목 창이 둘 이상이거나 유일한 일치 창이 연 창과 다르면 `target_room_window_ambiguous`, 창 제목을 읽지 못하면 `window_title_unavailable`이다. 복원 뒤 반환 직전에 그 창이 여전히 같은 제목의 유일한 창인지(`opened_window_changed`), 다시 초점을 받았는지(`opened_window_focus_not_observed`) 확인한다. 성공 결과는 `windowTitle`·`alreadyOpen`·`verifiedVia: "friends_chat_menu"`. 성공·실패 모두 친구 검색창(`friendSearchWasOpen`·`friendSearchRestored`, 되돌린 검색어의 결과 표시를 확인하지 못하면 `friendListRefreshObserved: false`)과 시작 탭(`startedPane`·`paneRestored`, 탭을 바꾼 경우만)을 되돌린다. 메시지는 보내지 않는다. 친구 확인은 열린 창에만 유효하다. `send_message`는 제목으로 창을 다시 찾으므로 그사이 창이 닫히면 같은 이름의 단체방이 열릴 수 있다. 연 직후 보내고 창을 닫지 않는다. Windows는 `open_friend_chat_unsupported`.

macOS `friends(query="", limit=100)`는 친구 탭 목록을 읽기만 한다(누르는 것 없음). `query`가 있으면 친구 탭 검색창에 넣어(`open_friend_chat`과 같은 방식) 앱의 검색 결과를 그대로 돌려준다. 앱 검색은 부분 일치·대소문자 무시이고 본인 프로필은 나오지 않는다(예: `mj`·`MJ` → `* mj *`). 빈 `query`는 전체 목록이다. 열린 검색어가 있으면 잠시 비웠다가 되돌린다. 화면 밖 행도 AX로 읽히므로 스크롤하지 않는다(친구 300명 약 6초). 항목은 `{rowIndex, name, statusMessage, section, isSelf}`. `rowIndex`는 그 목록 안의 행 번호이고, 다른 호출에 넘길 값은 `name`이다(원문 그대로 `open_friend_chat`·`friend_avatar`에 넘긴다). 전체 목록에서는 `sections`(`{rowIndex, title, count}`: 내 기본프로필·업데이트한 친구·생일인 친구·즐겨찾기·채널·친구 등과 머리글의 수)와 친구가 아닌 행 `otherRows`(`kind`: 생일·채널 요약 `summary`, 업데이트한 친구 띠 `nested_list`, `unknown`)를 따로 준다. 내 기본프로필 섹션의 행은 `isSelf: true`, 즐겨찾기 친구는 즐겨찾기와 친구 섹션에 두 번 나온다. 검색에서는 결과 머리글의 수를 `searchResultCount`로 준다. 이름을 읽지 못한 행은 항목에서 빼고 `unreadableRows`(행 번호)에 넣는다(행의 자식·동작·라벨 읽기가 실패한 행도 요약 행으로 보지 않고 여기에 넣는다). `truncated=true`는 `limit`(1~1000) 또는 내부 상한 5000행에서 멈췄다는 뜻이고, `complete=true`는 모든 행을 읽었고 이름 못 읽은 행이 없으며 검색 수와 맞는다는 뜻이다. 결과가 없는 검색은 개수 없는 검색 머리글 한 행만 보이며 `searchResultCount: 0`(머리글조차 없는 목록은 아직 불러오는 중으로 보고 `friend_search_not_observed`). 섹션 머리글(또는 행 수준)을 읽지 못하면 다음 머리글까지의 항목은 `section`·`isSelf`가 `null`이다. 검색어를 바꿀 때는 `open_friend_chat`처럼 처음 20행의 이름으로 결과가 바뀐 것을 확인하므로, 그 안에 이름을 못 읽는 행이 있으면 이전 결과와 구별하지 못해 `friend_search_not_observed`로 멈춘다(바꾸지 않은 전체 목록은 그런 행을 `unreadableRows`로 두고 나머지를 돌려준다). 사람 행이 있는데 이름을 하나도 못 읽으면 `friend_list_layout_unknown`. 읽은 목록이 요청과 다른 종류면(검색인데 제목 있는 섹션이 보이거나 머리글이 둘 이상, 전체 목록인데 검색 머리글이 보임) 이전 목록이 남은 것이므로 `friend_search_not_observed`. 검색창에 이미 같은 검색어가 있어도 지금 목록이 그 결과인지는 알 수 없으므로, 빈 검색어(전체 목록)를 거쳐 다시 넣고 결과가 들어오는 것을 확인한다(몇 초 더 걸린다). 다 읽은 뒤 검색어·행 수·행 요소·읽은 모든 행의 내용을 다시 대조해 다르면 `friend_list_changed_during_read`. 끝나면 검색창(`friendSearchWasOpen`·`friendSearchRestored`)과 시작 탭(`startedPane`·`paneRestored`)을 되돌린다. 검색어를 바꿨으면 원래 목록(검색 전의 행 수와 처음 20행)이 다시 보인 뒤에만 스크롤 위치를 되돌리고(원래 검색어의 결과가 이번 결과와 같아 화면이 바뀌지 않으면 되돌릴 때도 빈 검색어를 거친다), 확인하지 못하면 `friendListScrollRestored: false`(`open_friend_chat`도 같음). 호출 한도는 50초다(행마다 약 20ms). Windows는 `friends_unsupported`.

macOS `friend_avatar(friend_name, output_path=null)`은 이름이 정확히 같은 친구의 프로필 썸네일을 PNG(`imagePath`)로 준다. 사용자가 사진을 보고 사람을 확인하도록 보여 주는 참고 자료이며, 사진이 맞는 사람이라는 증거는 아니다(썸네일 로딩 완료를 AX로 알 수 없다). `open_friend_chat`처럼 친구 검색으로 그 친구 행 하나를 고르되(`friend_not_found`+`candidates`, `friend_name_ambiguous` 등 같은 이유 코드), 검색 머리글의 수와 이름을 읽은 사람 행 수가 캡처 전후 모두 같아야 한다(`friend_search_incomplete`, 캡처 뒤 다르면 `friend_list_changed`). 결과가 없는 검색은 `friend_not_found`와 빈 `candidates`. 메인 창에 팝오버·메뉴·시트가 떠 있으면 `friend_avatar_obscured`, 메인 창의 역할·자식을 다 읽지 못해 가림 여부를 확인할 수 없으면 `friend_avatar_overlay_unknown`. 메인 창을 ScreenCaptureKit으로 캡처해 행의 썸네일(`프로필` 버튼 영역, 화면에서 40pt)을 자른다. 썸네일이 로딩 중일 수 있어 0.25초 간격 두 캡처가 같을 때 쓴다(`friend_avatar_not_stable`). 캡처 뒤 한 번 읽은 목록으로 같은 검색어, 완전한 결과, 그 이름이 하나뿐인지, 그 행이 같은 셀인지 확인한다(`friend_list_changed`, 썸네일 위치가 바뀌면 `friend_avatar_changed_during_capture`). 썸네일이 목록 화면 밖이면 `friend_avatar_not_visible`, 화면 기록 권한이 없으면 `screen_recording_permission_required`. 결과는 `imageSource: friends_list_thumbnail_crop`, `originalImage: false`, `pointSize`, `width`·`height`(포인트의 2배 픽셀로 저장하므로 1배율 디스플레이에서는 40px를 키운 것). 프로필 팝업(컨텍스트 메뉴 "프로필 보기")은 쓰지 않는다. 팝업 사진도 60pt뿐이고 메인 창에 팝오버가 생기며 1:1 채팅·통화·즐겨찾기 버튼이 함께 있어서다. Windows는 `friend_avatar_unsupported`.
Windows `rooms`와 `search_rooms`는 `PrintWindow`와 한국어 내장 OCR로 방 이름과 미리보기를 읽는다. 각 항목은 `rowIndex`, `textExact=false`, `source=windows_ocr`, 픽셀 기반 `unread`·`isSelf`를 제공한다.
`require_self=true`는 공식 앱 내 프로필의 ‘나와의 채팅’ 동작으로 확인하며, Windows에서 본인 프로필명을 모를 때는 `open_room("나와의 채팅", require_self=true)`로 열어 실제 원문 `windowTitle`을 반환받을 수 있다(`send_message`는 항상 정확한 원문 제목만 허용).

조회 한도 `limit`은 1~500행이다. 한 번 수집하는 최대 범위는 1000행이다. 페이지는 `nextOffset`/`snapshotId`를 다음 호출의 `offset`/`snapshot_id`로 전달한다. `snapshot_changed`면 첫 페이지부터 다시 읽는다.
macOS `read` 항목의 메시지 정보: `sender`는 그 행에 보이는 이름(남이 묶음을 시작한 행에만 있음)이다. 이름 없는 행은 앞뒤 맥락으로 판정한다. 묶음이 끝난 행(시각 있음)·날짜 구분선·시스템 알림 바로 뒤의 이름 없는 행은 말풍선이 오른쪽에 붙었는지(`AXFrame`)를 확인해 `isSelf: true`(`senderSource: self_layout`)로 보고, 앞 행에 시각이 없으면 앞 행의 보낸 사람을 이어받는다(`groupSender`, `senderSource: inherited`). 오른쪽에 붙지 않은 이름 없는 행은 남의 메시지지만 누가 보냈는지 모르므로 `groupSender: null`, `senderSource: not_own_layout`이다. 위치를 읽지 못하거나 맥락이 없으면 `null`이다. `groupTimeText`는 묶음 끝 행의 시각, `date`(ISO)·`dateText`는 위쪽 가장 가까운 날짜 구분선(`kind: date_separator`)에서 온다. `unreadCount`는 "안읽음 N", `edited`는 "수정됨" 표시, `truncated`는 카카오톡이 500자(UTF-16 단위)에서 잘라 보여 준 메시지다. 파일은 `kind: file`과 `file.name`·`size`·`expiresAt`, 가운데 정렬된 알림은 `kind: system`과 `systemType`(`join`·`leave`·`kick`·`invite`·`role`·`hidden`·`deleted`·`notice`)·`target`이다. `search_messages`(최대 5000행) 경로는 위치를 읽지 않아 `isSelf`가 `null`일 수 있다. `systemType`은 가운데 정렬로 확인한 행의 문구로 추정한 값이다. 이름 칸(프로필 다음 글자)과 파일 이름은 그대로만 쓰고 시각·`수정됨`·`안읽음` 판정에 넣지 않는다. 응답의 `textMessageCount`·`unclassifiedRowCount`·`attachmentRowCount`는 항목의 `kind`(`system`·`file`·`date_separator`)가 아니라 이전 버전과 같은 분류로 센다(예: 시스템 알림은 텍스트, 날짜 구분선은 미분류. 이전 버전 전송 저널 호환).
`load_more`는 기본으로 요약(`steps`의 행 수, `after`의 `snapshotId`·`total`·`oldestDate`·`newestDate`·`rowsTruncated`·`truncatedBefore`, `warning`, `itemsIncluded=false`)만 돌려준다. 본문은 `read(window_title, limit, offset, snapshot_id)`로 나눠 읽고, `include_items=true`면 예전 형식(`steps` 전체와 `after.items`)이다. macOS `read(from="oldest", offset, limit)`는 가장 오래된 행부터 센 위치로 1000행 제한 없이 나눠 읽고, 더 오래된 행이 불러와져 위치가 바뀌면 `snapshot_changed`, 읽는 도중 바뀌면 `transcript_changed_during_read`다(`coverage.scope: rows_from_oldest_loaded`, `historyComplete=false`, 페이지 날짜를 찾은 방법 `coverage.dateSearch`, `exposedOldestDate`는 첫 페이지만, 개수는 페이지 안 기준, Windows는 `read_from_oldest_unsupported`). 두 번째 페이지부터는 첫 페이지의 `snapshotId`가 필요하다. 이 `snapshotId`는 `read_attachment`에 쓸 수 없다(첨부는 기본 `read`의 `snapshotId`로). macOS `load_more(read_after=false)`는 마지막 최신 1000행 읽기를 건너뛰고 요약(`steps`의 행 수, `loadStopReason`, `exposedOldestDate`, `readAfter=false`, `after` 없음, `snapshotId: null`)만 준다. `until_date=YYYY-MM-DD`는 맨 위 날짜 구분선(맨 위 6행, 없으면 처음 120행까지)이 그 날짜 이하이면 멈춘다(`loadStopReason: until_date`, 처음이라는 주장 아님). `include_items=true`와 `read_after=false`는 함께 쓸 수 없다. 단계마다 맨 위 행이 바뀌거나 5행 이상 늘어야 불러온 것으로 보고, 못 불러온 단계에서 `no_new_rows`로 멈춘다(일시적일 수 있음, `loadProbe: first_rows`; 맨 위 행을 못 읽으면 `step_row_counts`)(Windows는 두 옵션 미지원: `load_more_options_unsupported`). macOS `coverage.exposedOldestDate`(`load_more` 요약에도 있음)는 불러온 가장 오래된 날짜(맨 위 날짜 구분선. 잘린 읽기는 처음 120행 안에서 찾고 없으면 `null`. 그 위에 더 이른 날의 행이 조금 있을 수 있고, 같은 `snapshotId`의 페이지끼리 달라질 수 있음), `oldestDate`는 읽은 최신 1000행 안의 가장 오래된 날짜다. `load_more.pages`는 1~10, `search_messages.load_pages`는 0~10이다. `endOfHistory=null`, `coverage.historyComplete=false`는 의도된 한계다.

macOS 대화창의 시트·대화상자는 `modal_dialog_present`로 멈추며, 창에 직접 붙은 시트면 `modal: {texts, buttons, dismissible}`을 읽기 전용으로 준다(문구 판단·누르기 없음). 해제는 `close(dismiss_modal="<버튼 라벨>")`로만: `dismissible`(시트 1개·버튼 1개·입력 요소 없음·조회 모두 성공)이고 라벨이 정확히 같을 때 창 검사 → 시트 다시 읽기(문구·버튼·`dismissible`이 그대로일 때만) → 누름 → 직계 시트 0개 확인 → 닫기(`modalDismissed`). 그 밖에는 `modal_not_dismissible`·`modal_label_mismatch`·`modal_changed_before_press`(`modal` 없음 = 시트가 스스로 사라짐, 다시 `close`)·`modal_dismiss_not_confirmed`. `read_many(close_after)`는 누르지 않고 `windowLeftOpen: true`. 시트 없이 `dismiss_modal`을 주면 평소처럼 닫고 `modalDismissed: false`, 누르자 창이 스스로 닫히면 `alreadyClosed: true`+`modalDismissed: true`. 누른 뒤 창 닫힘을 확인하지 못하면 `closed_window_not_observed`(시트는 사라짐, 다시 `close`). 창 자식 조회 실패면 `modal`은 빈 `texts`·`buttons`, `dismissible: false`. Windows는 `dismiss_modal_unsupported`.

전송은 명시적으로 요청받은 방·본문에만 수행한다. `operation_id`는 1~128자의 영문·숫자·`_.:-`다.
`observed_in_ax`는 텍스트 행 증가와 빈 입력창의 관찰이며 작성자·서버 ACK·상대방 읽음을 보장하지 않는다.
macOS는 대화창 전체가 아니라 끝부분(전송 전 마지막 15행, 전송 후 그 시작부터 끝까지, 최대 80행)만 읽어 확인한다.
전송 전 행이 같은 순서로 남아 있고 행 수가 늘었으며 새 행 중 보낸 텍스트가 정확히 한 번이어야 하며, 그 행이 내 메시지 쪽(오른쪽 정렬)으로 확인되어야 한다(위치를 읽지 못하면 확정하지 않는다).
이모지 하나만 보내면 카카오톡이 큰 이미지로 그리므로, 내 쪽의 설명 없는 이미지 행 하나가 새로 생겼을 때 `reason: new_emoji_image_row_and_empty_composer`로 관찰한다(이모지 종류는 AX로 알 수 없다). 카카오톡은 500자(UTF-16 단위, 이모지는 2, 경계에 걸친 글자(국기·조합 이모지 등 그래핌 클러스터)는 통째로, CRLF는 예외로 쪼갬)를 넘는 메시지를 앞부분과 `…`로만 보여 주므로, 긴 텍스트는 그 모양과 맞는지로 확인한다.
응답 유실이나 `outcome_unknown`은 같은 ID로 결과만 확인한다. 다른 ID로 재발송하지 않는다.
구버전(Python)에서 기록된 전송 저널은 `kax migrate-journal`(또는 첫 전송/조회 시 자동)로 단방향 이전되며 같은 `operation_id`의 중복 전송 방지와 결과 조회를 이어간다.

이미지는 `read_messages`의 `kind=attachment` 행과 최신 `snapshotId`를 `read_attachment`에 전달한다.
결과 `imagePath`를 직접 확인한다. 기본은 이미지 반환이며 OCR은 `ocr=true`일 때만 수행한다.
검색은 이전 결과를 최대 `max_steps`(1..50)번 방문하며 `context_rows`(0..10)만큼 주변 행을 포함한다.
`searchVerified=false`/`partial`은 검색 동작의 결과가 확인되지 않았다는 뜻이다.
