<p align="center">
  <a href="./README.md">English</a> | <strong>한국어</strong>
</p>

# OpenClam

[![Latest Release](https://img.shields.io/github/v/release/auleo732/OpenClam?color=008996&label=%EB%8B%A4%EC%9A%B4%EB%A1%9C%EB%93%9C)](https://github.com/auleo732/OpenClam/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg)](https://www.rust-lang.org/)

노트북 **덮개를 연 채로 액정만 끄고** 쓰는 초경량 Rust 시스템 트레이 앱입니다.  
덮개를 열어 두어 발열을 해소하면서 **외부 모니터 작업**, **AI 에이전트 24시간 무인 가동**, **원격 접속(RustDesk) 사생활 보호**를 한 번에 해결합니다.

> **[최신 버전 다운로드 (Windows 64비트 · 약 450KB · 무설치)](https://github.com/auleo732/OpenClam/releases/latest)**  
> 비개발자용 시각적 사용 설명서는 배포 파일에 포함된 [OpenClam_Guide.html](./OpenClam_Guide.html)을 브라우저로 열어 확인하세요.

<p align="center">
  <img src="./assets/preview.svg" alt="OpenClam 미리보기" width="100%" />
</p>

---

## 3가지 핵심 모드

트레이 아이콘(Windows: 오른쪽 아래 / macOS: 상단 메뉴 막대)을 우클릭해 모드를 선택합니다. 켜진 모드를 다시 누르면 기본 상태로 돌아옵니다.

| 모드 | 이럴 때 | 하는 일 |
| --- | --- | --- |
| **모니터 모드 (외부 모니터 / 집중)** | 외부 모니터 또는 한 화면 집중 작업 | **노트북:** 내장 액정을 검게 가리고 마우스를 외부 모니터에 가둡니다.<br>**듀얼 모니터 데스크탑:** 보조 모니터만 검게 가리고 주 모니터(1번)에 집중합니다. |
| **에이전트 모드 (24h 무인 가동)** | AI 에이전트·서버를 24시간 돌릴 때 | 화면을 끄고 시스템 절전을 차단하며, 메뉴 상단에 실시간 CPU 온도를 표시합니다. |
| **원격 보안 모드 (커튼 + 입력 잠금)** | RustDesk 원격 접속 중 사생활 보호 | 실제 화면만 검게 가리고 노트북/PC의 물리 키보드·마우스를 잠급니다. 원격 화면에서는 정상적으로 보이고 조작됩니다. |

### 자동 감지 (노트북 / 데스크탑 자동 구분)
- **노트북(내장 패널 감지 시):** 외부 모니터를 새로 연결하면 자동으로 **모니터 모드**에 진입합니다.
- **데스크탑(내장 패널 없음 감지 시):** 듀얼 모니터 때문에 화면이 멋대로 가려지지 않으며, **RustDesk 원격 보안 자동 감지는 그대로 작동**합니다.
- **RustDesk 감지:** RustDesk 실행 시 자동으로 **원격 보안 모드**가 켜지고, 종료되면 이전 상태로 자동 복구됩니다.

---

## 왼손 기본 단축키 & 직접 눌러서 변경

| Windows | macOS | 기능 |
| --- | --- | --- |
| `Ctrl + Alt + Q` | `Control + Option + Q` | 화면 끄기 / 켜기 |
| `Ctrl + Alt + W` | `Control + Option + W` | **비상 복구**: 모든 가림 · 마우스 가두기 · 입력 잠금 · 절전 방지를 즉시 해제 |

### 트레이 메뉴에서 원하는 키로 바로 바꾸기
트레이 우클릭 → **단축키 설정**에서:
1. **화면 끄기/켜기 키 변경...** 또는 **비상 복구 키 변경...** 클릭
2. 팝업 창이 뜨면 **원하는 키 조합을 그대로 누르기** (`Esc`: 취소) → 앱 재시작 없이 즉시 저장·적용
3. 언제든 **기본값으로 초기화 (`Ctrl+Alt+Q / W`)** 가능

---

## 4중 안전장치 (화면 먹통 · 입력 잠금 탈출)

1. **비상 복구 단축키 예외 통과:** 로컬 키보드·마우스가 잠겨 있어도 `Ctrl + Alt + W`만 예외로 통과되어 1초 만에 모든 잠금을 해제합니다.
2. **원격 입력 정상 통과:** RustDesk 등 원격 입력은 차단되지 않아 원격 화면의 트레이 메뉴에서 해제할 수 있습니다.
3. **외부 모니터 분리 자동 복구:** 모니터가 갑자기 분리되면 3~5초 카운트다운(트레이 메뉴에서 설정 가능) 후 화면을 강제 복구합니다.
4. **Windows 보안 키 (`Ctrl + Alt + Del`):** 항상 작동하며, 앱 종료 시 모든 잠금이 깨끗하게 해제됩니다.

---

## 다운로드 및 실행

### Windows (바로 실행)
1. **[Releases 페이지](https://github.com/auleo732/OpenClam/releases/latest)**에서 `OpenClam-Windows-x64.zip` 다운로드
2. 압축을 풀고 `openclam.exe` 실행 (별도 설치 · 외부 DLL 불필요)

> **Windows SmartScreen 안내:** 유료 코드 서명이 없는 오픈소스 개인 빌드이므로 처음 실행 시 "Windows의 PC 보호" 창이 뜰 수 있습니다. **`추가 정보` → `실행`**을 눌러 주세요. 모든 배포 파일은 [GitHub Actions](./.github/workflows/release.yml)가 이 저장소의 공개 소스 코드로 직접 빌드합니다.

### 소스 코드에서 직접 빌드 (Windows / macOS)
```bash
git clone https://github.com/auleo732/OpenClam.git
cd OpenClam
cargo build --release
```
- **Windows:** `target\release\openclam.exe` (Windows 10 2004 이상 / Windows 11)
- **macOS:** `target/release/openclam` (**시스템 설정 → 개인정보 보호 및 보안 → 손쉬운 사용** 허용 필요)

---

## 라이선스

[MIT License](./LICENSE)
