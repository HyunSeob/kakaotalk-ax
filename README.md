# kakaotalk-ax

[![CI](https://github.com/HyunSeob/kakaotalk-ax/actions/workflows/ci.yml/badge.svg)](https://github.com/HyunSeob/kakaotalk-ax/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/HyunSeob/kakaotalk-ax)](https://github.com/HyunSeob/kakaotalk-ax/releases/latest)
[![crates.io](https://img.shields.io/crates/v/kakaotalk-ax)](https://crates.io/crates/kakaotalk-ax)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-lightgrey)
![MCP](https://img.shields.io/badge/MCP-server-blue)
[![License: MIT](https://img.shields.io/github/license/HyunSeob/kakaotalk-ax)](LICENSE)

macOS와 Windows의 공식 카카오톡 앱에서 채팅방 탐색, 본문·사진 읽기, 검색, 메시지 전송을 제공하는 단일 네이티브 바이너리(`kax`) CLI·MCP 서버입니다.

`kax` 실행 파일 하나로 macOS에서는 Accessibility(AX)·ScreenCaptureKit·Vision OCR을, Windows에서는 Win32 API·UI Automation(UIA)·WinRT OCR을 직접 호출합니다. Python, Xcode, Rust 도구 체인 설치가 필요하지 않으며, 카카오톡 DB·프로세스 메모리·네트워크 데이터에는 접근하지 않습니다.

## 설치

### macOS (Apple Silicon + Intel Universal)

시스템 설정에서 실행하는 터미널 또는 에이전트에 **손쉬운 사용(Accessibility)** 권한을 부여하세요. 사진 읽기(`read_attachment`)와 친구 프로필 썸네일(`friend_avatar`)은 macOS 14.2 이상과 **화면 기록** 권한이 필요합니다.

```bash
curl -fsSL https://raw.githubusercontent.com/hyunseob/kakaotalk-ax/main/install.sh | bash
```

설치 후 새 터미널 창을 열어 확인합니다.

```bash
kax status
```

- `install.sh`는 GitHub Releases에서 Universal 바이너리와 `checksums.txt`를 내려받아 SHA-256 검증 후 `~/.local/bin/kax`에 설치하고, 필요 시 `~/.zshrc` 또는 `~/.bash_profile`에 `PATH`를 추가합니다.
- 현재 터미널에서 바로 실행하려면 `export PATH="$HOME/.local/bin:$PATH"`를 실행하세요.
- 셸 시작 파일 수정을 원하지 않으면 `KAX_NO_MODIFY_PATH=1`을 지정하세요:
  ```bash
  curl -fsSL https://raw.githubusercontent.com/hyunseob/kakaotalk-ax/main/install.sh | KAX_NO_MODIFY_PATH=1 bash
  ```

### Windows (x64)

Windows 10/11과 같은 데스크톱 세션에서 실행 중인 공식 카카오톡 PC가 필요합니다. 카카오톡 26.11 이상(`KakaoTalkUI.exe`, Qt 6)은 UI Automation으로 방 목록을 읽습니다. 26.10 이하(`KakaoTalk.exe`)의 목록 탐색과 두 버전의 사진 OCR에는 Windows 설정에서 **한국어 언어팩의 광학 문자 인식**을 설치하세요.

두 버전이 함께 실행되면 명령마다 로그인 상태와 메인 창 표시 여부를 확인합니다. 사용할 수 있는 메인 창이 둘이면 `app_window_ambiguous`로 중단합니다.

```powershell
irm https://raw.githubusercontent.com/hyunseob/kakaotalk-ax/main/install.ps1 | iex
kax build
kax status
```

`install.ps1`은 SHA-256 검증 후 `%LOCALAPPDATA%\kakaotalk-ax\bin\kax.exe`에 설치합니다.

### Cargo로 설치

```bash
cargo install --locked --git https://github.com/HyunSeob/kakaotalk-ax.git
# 또는 crates.io 게시 버전:
cargo install --locked kakaotalk-ax
```

### 구버전(Python) 전송 저널 이전

구버전 CLI·MCP를 종료한 뒤 Rust판에서 처음 `send_message`나 `send_result`를 호출하면 기존 전송 기록(`~/.config/kakaotalk-reader/ax-send-operations` 또는 `%LOCALAPPDATA%\kakaotalk-ax\ax-send-operations`)이 자동으로 한 번 이전됩니다. 수동 이전은 아래 명령을 사용하세요.

```bash
kax migrate-journal
```

이전 결과가 `partial`이면 손상된 원본 기록을 백업에서 복구한 뒤 다시 실행해야 해당 `operation_id`의 전송·조회가 재개됩니다.

## CLI

```bash
kax status
kax ax-windows
kax ax-read --window-title '정확한 방 이름' --limit 50
kax ax-call read_many --args-file /absolute/path/arguments.json
kax ax-call send_message --args-file /absolute/path/send.json
kax ax-call send_result --args-file /absolute/path/result.json
```

`ax-call`은 UTF-8 JSON 객체 파일로 인수를 받습니다. 사용자 텍스트는 셸 인자 대신 JSON 파일로 전달하세요.
전체 18개 메서드의 인자·반환 필드·오류 코드는 [AX API 레퍼런스](skills/kakaotalk-ax/references/ax-api.md)를 참고하세요.

## MCP 서버

단일 실행 파일 `kax mcp`로 stdio MCP 서버를 실행합니다. GUI 클라이언트에서 `kax`를 찾지 못하면 `command`에 절대 경로(macOS `command -v kax`, Windows `(Get-Command kax).Source`)를 지정하세요.

```json
{
  "mcpServers": {
    "kakaotalk-ax": {
      "command": "kax",
      "args": ["mcp"]
    }
  }
}
```

| 분류 | 기능 | MCP 도구 | 플랫폼 |
|---|---|---|---|
| 창·방 | 열린 창 확인 | `kakaotalk_ax_windows` | 공통 |
| 창·방 | 채팅방 목록 (`scroll`·`folder` 지원) | `kakaotalk_ax_rooms` | 공통 (`scroll`·`folder`: macOS) |
| 창·방 | 채팅방 폴더 목록 | `kakaotalk_ax_folders` | macOS |
| 창·방 | 앱의 방 검색 / 해제 | `kakaotalk_ax_search_rooms` | 공통 |
| 창·방 | 방 열기 / 창 닫기 | `kakaotalk_ax_open` / `kakaotalk_ax_close` | 공통 |
| 창·방 | 단체방 대화상대 목록 | `kakaotalk_ax_members` | macOS |
| 친구 | 친구 목록 읽기·검색 / 프로필 썸네일 | `kakaotalk_ax_friends` / `kakaotalk_ax_friend_avatar` | macOS |
| 친구 | 친구 목록에서 1:1 대화창 열기 | `kakaotalk_ax_open_friend` | macOS |
| 읽기·검색 | 한 방 / 여러 방 읽기 | `kakaotalk_ax_read` / `kakaotalk_ax_read_many` | 공통 |
| 읽기·검색 | 이전 대화 요청 | `kakaotalk_ax_load_more` | 공통 |
| 읽기·검색 | 이미지 첨부 읽기 | `kakaotalk_ax_read_attachment` | 공통 |
| 읽기·검색 | 본문 검색 / 검색 닫기 | `kakaotalk_ax_search` / `kakaotalk_ax_close_search` | 공통 |
| 전송 | 전송 / 결과 확인 | `kakaotalk_ax_send` / `kakaotalk_ax_send_result` | 공통 |

총 18개 AX 도구를 제공합니다. 에이전트 운용 규칙은 [카카오톡 에이전트 스킬](skills/kakaotalk-ax/SKILL.md)을 참고하세요.

## 메시지 전송과 안전장치

- **명시적 대상·멱등성**: 요청별 `operation_id`(1~128자 영문·숫자·`_.:-`)를 한 번 정해 보관합니다. 전송 직전 본문 해시와 함께 본인 전용 파일(`0600`)에 먼저 기록하며, 같은 ID는 재전송하지 않고 다른 방·본문에 재사용하면 거부합니다.
- **정확한 대상 검증**: 동명 방·기존 초안·모호한 대상은 즉시 중단합니다. 본인 채팅은 `open_room`과 `send_message` 모두 `require_self=true`를 사용합니다. Windows는 이미 열린 창의 원문 제목(`GetWindowTextW`)을 요구하며 로그인·잠금·모달·사용자 입력(`user_input_active`)을 함께 확인합니다.
- **처음 1:1로 보내는 친구 (macOS)**: 채팅 목록에 방이 없어 `open_room`이 `room_not_in_exposed_list`로 멈추면 `open_friend_chat`으로 1:1 창을 연 뒤 반환된 `windowTitle`로 바로 `send_message`를 호출하세요.
- **관찰 결과의 의미**: `observed_in_ax`는 새 본문 행과 빈 입력창을 UI에서 관찰했다는 뜻이며 작성자·서버 ACK·읽음 확인이 아닙니다. `outcome_unknown`이나 타임아웃에서는 새 ID로 재발송하지 말고 원래 ID로 `send_result`만 조회하세요.
- **미제공 기능**: 파일 전송, 메시지 수정·삭제, 채팅방 나가기는 제공하지 않습니다.

## 주요 동작과 제한

- **읽기 범위와 페이지네이션**: 기본 `read_messages`는 최신 최대 1000행 스냅샷에서 `limit`(1~500)행씩 반환합니다. 다음 페이지는 `nextOffset`과 `snapshotId`를 넘기고 `snapshot_changed`면 첫 페이지부터 다시 읽으세요. macOS에서는 `from="oldest"`로 1000행 제한 없이 순차 읽기도 가능합니다.
- **이전 대화와 검색**: `load_more`와 `search_messages`는 제한된 UI 탐색이며 전체 과거 기록의 완전성을 보장하지 않습니다(`historyComplete: false`, `endOfHistory: null`). `search_messages`는 macOS에서 최신 5000행까지 읽어 검색합니다.
- **macOS UI 복원과 시트 처리**: 방 검색·폴더 전환·친구 검색·스크롤은 종료 시 원래 상태로 되돌립니다. 대화창에 안내 시트가 떠 있으면 도구가 임의로 누르지 않고 `modal_dialog_present`로 멈추며, 필요 시 `close_room(dismiss_modal=...)`으로만 해제합니다.
- **Windows 목록과 클립보드**: Windows의 `rooms`·`search_rooms`는 방을 열지 않고 UIA 또는 OCR로 이름과 미리보기를 읽습니다. 목록은 `textExact: false`이며 대상은 열린 창의 원문 제목으로 확인합니다. 본문 읽기와 전송은 클립보드·포커스를 잠시 사용한 뒤 원상 복원합니다.
- **macOS 시간 한도 환경변수**: `KAX_READ_TIMEOUT_SECS`(기본 8초, 읽기 정지 감지)와 `KAX_CALL_TIMEOUT_SECS`(기본 120초, 호출 전체 한도)로 조정할 수 있습니다. 화면 밖 행은 AX 셀 생성 비용으로 행당 수십 ms가 걸립니다.

세부 동작(방 종류 접두어, 단방향 채널 창, 메시지 메타데이터, `load_more` 옵션, `friends`/`open_friend_chat`/`friend_avatar` 규칙, 모든 `reason` 오류 코드)은 **[AX API 레퍼런스](skills/kakaotalk-ax/references/ax-api.md)**에 정리되어 있습니다.

## 개발 및 검증

```bash
cargo test
```

단위 테스트에는 로그인된 앱이 필요하지 않습니다. 모의 Win32·UIA·클립보드, 합성 접근성 트리, 저널 이전 테스트로 양쪽 OS의 동작을 검증합니다.

## 라이선스

[MIT](LICENSE). 카카오톡 이용약관을 지키는지, 다른 사람의 대화를 어떻게 다루는지는 쓰는 사람의 책임입니다.
