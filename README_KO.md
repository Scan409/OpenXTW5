# OpenXTW5

[English](README.md)

Yaojie **XTW-5** USB SPI 플래시 프로그래머용 고속·단독 실행 오픈소스 Rust GUI 툴입니다. 외부 DLL 의존성 없이 단일 실행 파일로 동작합니다.

## 스크린샷

| 한국어 UI | 영문 UI (English) |
| :---: | :---: |
| ![OpenXTW5 한국어 UI](assets/screenshots/openxtw5-ko.jpg) | ![OpenXTW5 English UI](assets/screenshots/openxtw5-en.jpg) |

## 주요 기능

- **별도 드라이버 설정 없는 Windows WinUSB**: Windows 10/11 기본 WinUSB로 바로 연결되며 Zadig나 추가 DLL 설치가 필요 없습니다.
- **25 시리즈 SPI Flash 전체 작업 지원**:
  - **칩 감지 (Detect)**: JEDEC ID 기반 원 제조사 우선 판별, 동일 ID **호환 칩 선택 팝업**, `1.8V`/`3.3V` 혼용 경고 및 DB 미등록 칩 기본 용량 추론.
  - **읽기 / 빈칩검사 / 지우기 / 쓰기 / 검증 / 중지**: 부분 버퍼 검증 및 작업 중 안전 취소를 지원합니다.
  - **맞춤형 자동 굽기 (Auto)**: **지우기 / 빈칩검사 / 쓰기 / 검증 / 0xFF 생략(고속)** 개별 선택과 지우기·빈 버퍼·용량 불일치 안전 확인창을 제공합니다.
- **SOP8 클립 안정화**: 실시간 SPI 속도 전환(`9 / 4.5 / 2.25 / 1.125 MHz`) 및 **2회 읽기 검증(SOP8)**으로 불일치 0건 확인 후 버퍼에 반영합니다.
- **Hex 뷰어 및 파일 도구**: HxD 스타일 Hex/ASCII 뷰어, **주소 이동 (HEX)**, **검색 (HEX / ASCII)**, **파일 비교**, `CheckSum` 및 클릭 복사 `CRC32`, `.bin` / `.rom` / `.cap` 드래그 앤 드롭 열기, `<모델명>@<용량>.bin` 덤프 저장, ASUS/AMI UEFI Capsule(`.cap`) 헤더 자동 제거.
- **내장 칩 DB 관리 (`data/mdb.yg`)**: **46개 제조사 920종**의 SPI25 칩 기본 탑재([지원 칩 목록](SUPPORTED_CHIPS.md)), 제조사 필터·실시간 검색 및 앱 내 **추가 / 편집 / 삭제** 지원.
- **다크/라이트 테마 및 실시간 한/영 전환** 지원.

## 설치 및 사용 방법

1. [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases)에서 최신 릴리즈 ZIP을 내려받아 압축을 풉니다 (`OpenXTW5.exe`, `data/mdb.yg`, `SUPPORTED_CHIPS.md` 포함).
2. XTW-5를 USB에 연결한 뒤 `OpenXTW5.exe`를 실행합니다.

## 소스에서 빌드하기

**Windows:**

```powershell
cargo build --release
```

**WSL / Linux (Windows 크로스 컴파일):**

```bash
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

## 면책 조항

OpenXTW5는 비공식 독립 오픈소스 프로젝트이며 Yaojie와 무관합니다. 쓰기·지우기 전 칩 모델, 동작 전압(`3.3V` / `1.8V`), 버퍼 내용을 반드시 확인하세요. 사용에 따른 책임은 사용자에게 있습니다.

## 라이선스

[MIT License](LICENSE)를 따릅니다.
