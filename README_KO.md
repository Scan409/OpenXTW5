## OpenXTW5

<img align="right" width="160" src="assets/logo.png" alt="OpenXTW5 로고">

[English](README.md)

* [시스템 요구 사항 및 설치](#시스템-요구-사항-및-설치)
* [사용 방법](#사용-방법)
* [지원 칩 목록](#지원-칩-목록)
* [소스에서 빌드하기](#소스에서-빌드하기)
* [라이선스 및 참고 자료](#라이선스-및-참고-자료)

**OpenXTW5**는 Yaojie **XTW-5** USB SPI 플래시 프로그래머용 Windows 전용 고속 오픈소스 Rust GUI 툴입니다. 외부 DLL 의존성 없이 단일 실행 파일로 동작합니다.

![OpenXTW5 메인 화면](assets/screenshots/openxtw5-ko.jpg)

---

## 시스템 요구 사항 및 설치

- **OS**: Windows 10 / Windows 11 (64비트)
- **하드웨어**: Yaojie **XTW-5** USB SPI 플래시 프로그래머
- **드라이버**: Windows 기본 WinUSB 드라이버 자동 사용 (Zadig나 별도 DLL 설치 불필요)

1. [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases)에서 최신 릴리즈 ZIP을 내려받아 압축을 풉니다 (`OpenXTW5.exe`, `data/mdb.yg`, `SUPPORTED_CHIPS.md`).
2. XTW-5 프로그래머를 USB 포트에 연결한 뒤 `OpenXTW5.exe`를 실행합니다.

---

## 사용 방법

### 1. 상단 툴바 및 자동 굽기 옵션

![툴바 및 옵션](assets/screenshots/toolbar-ko.jpg)

| 버튼 / 항목 | 설명 |
|---|---|
| **열기 / 저장** | `.bin`, `.rom`, `.cap` 열기(ASUS/AMI `.cap` 헤더 자동 제거) 및 `<모델명>@<용량>.bin` 형식 저장 |
| **칩 감지** | JEDEC ID를 읽어 원 제조사를 우선 선택하며, 동일 ID 모델이 여러 개면 **호환 칩 선택** 창 표시 |
| **읽기 / 빈칩검사** | 칩 전체 데이터를 버퍼로 읽거나 전체 `0xFF` 여부 검사 |
| **지우기 / 쓰기 / 검증** | 칩 지우기, 버퍼 쓰기, 데이터 검증(작은 버퍼는 앞부분만 고속 검증) 및 파괴적 작업 전 안전 확인창 표시 |
| **자동 굽기 / 중지** | 선택된 옵션(`지우기`, `빈칩검사`, `쓰기`, `검증`, `0xFF 생략(고속)`) 순서대로 실행 또는 안전 중지 (칩 지우기는 중간에 멈출 수 없어 끝날 때까지 기다립니다) |
| **2회 읽기 검증(SOP8)** | 연속 2회 읽어 바이트 단위로 교차 대조해 0건 불일치 확인 후 버퍼 반영 (SOP8 클립 접촉 오류 방지) |
| **다크·라이트 / 한·영 전환** | 우측 버튼으로 테마 및 UI 언어 실시간 전환 |

### 2. 장치 상태 · SPI 속도 · 칩 선택

![좌측 사이드바](assets/screenshots/sidebar-ko.jpg)

- **장치 상태 및 SPI 속도**: 연결 상태, 펌웨어/하드웨어 버전, 시리얼 번호 확인 및 **재연결** 지원. **SPI 속도**(`9 / 4.5 / 2.25 / 1.125 MHz`)를 즉시 변경할 수 있으며 SOP8 클립 사용 시 `2.25` 또는 `1.125 MHz`를 권장합니다.
- **25 FLASH 칩 선택**: 제조사 필터 및 모델명/제조사/ID 실시간 검색을 지원합니다. **`+ 추가`**, **`편집`**, **`삭제`** 버튼으로 `data/mdb.yg`를 직접 관리할 수 있습니다(`32 MB` 이상 시 4바이트 주소 모드 자동 적용).
- **선택된 칩 정보**: 제조사, 모델명, 용량, 페이지 크기, 동작 전압, JEDEC ID를 표시합니다.
- **전압 선택 박스**: 기본은 DB 값이며 `1.8V` / `3.3V`를 직접 선택할 수 있습니다. DB 값보다 높은 전압은 확인 창을 거치며, 칩이 바뀌거나 **칩 감지**를 다시 실행하면 수동 선택이 해제됩니다. DB에 없는 칩은 전압을 선택해야 읽기/지우기/쓰기를 할 수 있습니다.
- **장착된 칩 확인**: 모든 작업은 먼저 장착된 칩의 JEDEC ID를 읽고, 선택한 칩과 다르면 중단합니다. 시작할 때는 아무 칩도 선택되어 있지 않습니다. 1.8V와 3.3V 칩이 같은 ID를 쓰는 경우가 있으니 칩 표면의 모델명도 확인하세요.

### 3. Hex 뷰어 및 버퍼 도구

![Hex 뷰어](assets/screenshots/hexviewer-ko.jpg)

- **Hex / ASCII 뷰어**: 8바이트 구분선, 줄무늬 배경, `0xFF` / `0x00` / 일반 데이터 색상 구분을 제공하는 HxD 스타일 뷰어입니다.
- **주소 이동 / 검색**: HEX 주소로 바로 점프하거나 **HEX**(`5A A5 F0 0F`) / **ASCII** 문자열을 순환 검색(**찾기**)할 수 있습니다.
- **파일 비교 및 드래그 앤 드롭**: 현재 버퍼를 다른 `.bin` / `.rom` / `.cap` 파일과 비교해 첫 불일치 위치로 이동하며, 창에 파일을 드래그 앤 드롭해 바로 열 수 있습니다.

### 4. 하단 상태 표시줄 및 작업 로그

![상태 표시줄 및 작업 로그](assets/screenshots/statusbar-ko.jpg)

- 진행률 및 전송 속도(`KB/s`), 현재 버퍼 크기, 클릭 시 클립보드로 복사되는 IEEE **`CRC32`**, 32비트 누적 **`CheckSum`**을 표시합니다.
- **작업 로그**에 감지된 호환 모델, `1.8V`/`3.3V` 혼용 경고, `0xFF` 생략량, 오류 내역이 실시간 기록됩니다.

---

## 지원 칩 목록

배포본 `data/mdb.yg`에는 **54개 제조사 1,241종의 SPI25 NOR Flash** 모델이 자연 정렬 및 Bulk Erase/4바이트 주소 플래그 검증 상태로 포함되어 있습니다.

전체 목록: **[지원 칩 목록 (`SUPPORTED_CHIPS.md`)](SUPPORTED_CHIPS.md)**

---

## 소스에서 빌드하기

**Windows 네이티브:**

```powershell
cargo build --release
```

**WSL / Linux (Windows 크로스 컴파일):**

```bash
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

---

## 라이선스 및 참고 자료

### 소프트웨어 라이선스

- **OpenXTW5 소스 코드**: [MIT License](LICENSE)를 따릅니다. 외부 프로그래머의 소스를 복사하지 않고 Rust로 처음부터 직접 작성했습니다.
- **사용된 Rust 크레이트**:
  - `eframe` / `egui` — MIT OR Apache-2.0
  - `windows-sys` — MIT OR Apache-2.0
  - `des` / `cipher` — MIT OR Apache-2.0
  - `rfd` — MIT

### 칩 DB · 동작 방식 · UI 참고 출처

| 프로젝트 / 출처 | 라이선스 / 구분 | 구체적인 참고 내용 |
|---|---|---|
| **Yaojie XTW-5 (`V0.5.0.T0`)** | 상용 (Yaojie) | `data/mdb.yg` 데이터베이스 호환 구조 및 기본 SPI25 칩 레코드 기반 (`data/mdb.yg` 바이너리는 Git 소스 트리에 포함하지 않고 릴리즈 패키지에 포함). |
| **AsProgrammer** ([nofeletru/UsbAsp-flash](https://github.com/nofeletru/UsbAsp-flash)) | GPL-3.0 | SPI25 칩 파라미터(JEDEC ID, 동작 전압, 지우기 명령, 4바이트 주소 플래그) 교차 검증 및 칩 감지 시 **호환 칩 선택 팝업** UX 참고. |
| **IMSProg** ([bigbigmdm/IMSProg](https://github.com/bigbigmdm/IMSProg)) | GPL-3.0 | SPI25 칩 DB 사양 교차 검증 및 본 README 문서 구성·안내 스타일 참고. |
| **XGecu / Xgpro** | 상용 (Haikou Xingong Electronics) | SPI25 칩 모델명, JEDEC ID, 용량, 동작 전압 목록 교차 검증. |
| **반도체 제조사 데이터시트** | 공개 기술 문서 | ST, Numonyx, Spansion, Intel, Winbond, MXIC, GigaDevice 등 각 칩의 `0xC7` Bulk Erase·`>= 32 MB` 4바이트 주소·`1.8V`/`3.3V` 동작 전압 등 사실적 하드웨어 스펙 확인. |
| **HxD** | 프리웨어 (Maël Hörz) | 16바이트 단위 Hex/ASCII 분할 및 바이트 값 색상 구분 레이아웃 참고. |

### 면책 조항

OpenXTW5는 비공식 독립 오픈소스 프로젝트이며 Yaojie, XGecu 및 각 칩 제조사와 무관합니다. 쓰기·지우기 전 칩 모델, 동작 전압(`3.3V` / `1.8V`), 버퍼 내용을 반드시 확인하세요. 사용에 따른 책임은 사용자에게 있습니다.
