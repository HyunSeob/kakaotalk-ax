---
name: kakaotalk-ax
description: "카카오톡(카톡)의 방 열기·닫기·친구 목록 검색·친구 1:1 대화창 열기·본문 읽기·일괄 읽기·검색·이전 대화 요청·메시지 전송을 단일 네이티브 kax CLI 및 MCP 서버로 수행한다."
---

# kakaotalk-ax

앱 자동화는 설치된 `kax` 단일 네이티브 바이너리와 `kakaotalk_ax_*` MCP 도구를 사용한다.
`kax`가 macOS의 Accessibility(AX)와 Windows의 Win32·UIA·WinRT 백엔드를 자동 선택한다.

## 실행

연결된 `kakaotalk_ax_*` MCP 도구(`kax mcp`)를 우선 사용한다.
MCP 연결이 없으면 설치된 `kax` CLI를 직접 호출한다. 사용자 텍스트는 셸 코드에 넣지 않고 UTF-8 JSON 파일로 전달한다.

```bash
kax status
kax ax-windows
kax ax-read --window-title '정확한 방 이름' --limit 50
kax ax-call rooms --args-file /absolute/path/arguments.json
kax ax-call send_message --args-file /absolute/path/request.json
```

Windows에서도 같은 명령(`kax.exe` 또는 `kax`)을 사용한다. Qt 6(26.11 이상)은 UIA로 방을 찾는다. 구버전 목록 탐색과 사진 OCR에는 한국어 OCR 언어팩이 필요하다.
전체 메서드·인자·반환 필드·오류 코드는 [AX API](references/ax-api.md)를 읽는다.

## 작업별 규칙

### 방·친구 탐색과 창 열기
- 열린 창은 `kakaotalk_ax_windows`(`kax ax-windows`), 방 목록은 `kakaotalk_ax_rooms`(`kax ax-call rooms`)로 확인한다.
- 정확한 방 이름으로 `kakaotalk_ax_open`을 호출한다. 앱의 방 검색은 `kakaotalk_ax_search_rooms`이며 빈 검색어는 해제다. 동명 방은 중단한다.
- 안 읽은 방은 `kakaotalk_ax_rooms(folder="안읽음")`으로 고른다. 폴더 이름은 `kakaotalk_ax_folders`로 확인한다(macOS).
- 단체방 대화상대는 방을 연 뒤 `kakaotalk_ax_members(window_title)`로 읽는다(macOS).
- Windows 목록의 `windows_ocr`·`windows_uia` 이름과 미리보기는 탐색용이다. 열린 창의 원문 제목을 확인하고 사용한다.
- 채팅 목록에 방이 없는 친구(처음 1:1로 보내는 상대)는 `kakaotalk_ax_open`이 `room_not_in_exposed_list`로 멈춘다. 이때 macOS에서 `kakaotalk_ax_open_friend(friend_name)`(`kax ax-call open_friend_chat`)로 1:1 창을 연 뒤, 반환된 `windowTitle`로 바로 전송한다.
- 친구의 정확한 표시 이름을 모르면 먼저 `kakaotalk_ax_friends(query)`(`kax ax-call friends`)로 앱 검색 결과를 보고(부분 일치·대소문자 무시, 예: `mj` → `* mj *`), 돌려받은 `name`을 그대로 넘긴다. `friend_not_found`면 `candidates`를 확인한다. 빈 `query`는 섹션이 있는 전체 목록이다(macOS).
- 사람을 사진으로 확인해야 하면 `kakaotalk_ax_friend_avatar(friend_name)`(`kax ax-call friend_avatar`)의 PNG `imagePath`를 사용자에게 보여 주고 사용자가 판단하게 한다(목록 썸네일, 화면 기록 권한 필요). 사진만으로 대상이 맞다고 단정하지 않는다.
- 동명이인(`friend_name_ambiguous`)·없음(`friend_not_found`)·제목 불일치(`friend_chat_title_mismatch`)면 사용자에게 확인한다. GUI 스크립팅·키 입력·화면 캡처로 우회하지 않는다.

### 대화 읽기·첨부·검색
- 한 방은 `kakaotalk_ax_read`, 여러 방은 `kakaotalk_ax_read_many(window_titles=[...])`를 사용한다. 일괄 도구가 창 열기와 읽기를 수행하며 macOS는 병렬, Windows는 포커스·클립보드 충돌 방지를 위해 순차 조회한다.
- `close_after=true`이면 그 호출이 새로 연 창만 닫는다. 창만 닫기는 `kakaotalk_ax_close`이며 초안을 보존한다. 대화창 안내 시트가 뜨면(`modal_dialog_present`) 문구를 확인한 뒤 필요할 때만 `dismiss_modal`에 정확한 버튼 라벨을 넘긴다(macOS).
- `items`에는 현재 앱에서 읽힌 행이 포함된다. `kind=text`의 `text`가 본문이고, 이미지는 `attachment`/`attachments`로 보존한다. Windows는 클립보드에 포함된 작성자·날짜·시각을 제공하며 `user_input_active`는 사용자 조작과의 충돌을 뜻한다.
- `hasMore=true`면 `nextOffset`/`snapshotId`를 다음 호출의 `offset`/`snapshot_id`로 전달한다. `snapshot_changed`면 첫 페이지부터 다시 읽는다. `hasMore=false`라도 전체 과거 기록을 다 읽었다는 뜻은 아니다.
- 이전 대화는 `kakaotalk_ax_load_more(window_title, pages=1)`로 제한해서 요청한다. 추가 행이 없다는 결과만으로 과거 기록의 끝이라고 판단하지 않는다. 기본 스냅샷은 최대 1000행이며 `coverage`를 확인한다.
- `kakaotalk_ax_read_attachment`는 최신 `row_index`/`snapshot_id`로 사진 영역을 PNG `imagePath`에 반환한다. 이미지를 직접 확인하고, 텍스트 추출이 필요할 때만 `ocr=true`를 쓴다. macOS에는 화면 기록 권한이 필요하다.
- `kakaotalk_ax_search(window_title, query)`는 앱 검색의 이전 결과를 제한된 횟수만큼 순회하며 본문과 주변 행을 반환한다. `searchVerified`/`stopReason`을 확인한다. 겹치는 스냅샷은 같은 메시지를 다시 포함할 수 있다. `use_app_search=false`는 노출 본문만 검사한다. `kakaotalk_ax_close_search`로 검색 UI를 닫는다.

### 메시지 전송
- 전송은 `kakaotalk_ax_send(window_title, text, operation_id)`(`kax ax-call send_message`)다. 요청 ID를 한 번 정해서 보관한다.
- Windows는 이미 열린 창의 정확한 원문 제목을 요구한다. 본인 방을 열 때와 전송할 때 모두 `require_self=true`를 쓴다(Windows에서 본인 프로필명을 모르면 `kakaotalk_ax_open(window_title="나와의 채팅", require_self=true)`로 먼저 열어 반환된 원문 `windowTitle`을 사용한다).
- 기존 초안이 있으면 중단한다. `observed_in_ax`는 새 텍스트와 빈 입력창을 관찰한 결과이며 작성자·서버 ACK·읽음 확인이 아니다.
- 타임아웃·`outcome_unknown`에서는 원래 ID로 `kakaotalk_ax_send_result`만 조회하고 새 ID로 재발송하지 않는다.

## 제공 범위

- `status`는 열린 창을 확인한다.
- 최근 일주일처럼 기간 전체를 요청받아도 앱에서 읽힌 범위를 명시한다.
- 이미지는 `read_attachment`로 실제 확인한 범위만 설명한다. 원본 첨부·작성자·생략된 시각·전체 기록을 확인했다고 추측하지 않는다.
- 전송 본문은 사용자의 요청을 따른다. 본인 방에 검증을 요청받아 문구를 정해야 한다면 자연스러운 짧은 문장을 사용하고, 사용자가 원하지 않은 기술 설명이나 표식을 넣지 않는다.
