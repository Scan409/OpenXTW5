# OpenXTW5

[English](README.md)

Yaojie **XTW-5** USB SPI 플래시 프로그래머(`VID_1A86&PID_1001`, WinUSB)용 고속·단독 실행 오픈소스 Rust GUI 툴입니다. 외부 DLL 의존성 없이 처음부터 작성되었으며 약 3.5 MB 단일 `.exe` 파일로 동작합니다.

## 스크린샷

| 한국어 UI | 영문 UI (English) |
| :---: | :---: |
| ![OpenXTW5 한국어 UI](assets/screenshots/openxtw5-ko.jpg) | ![OpenXTW5 English UI](assets/screenshots/openxtw5-en.jpg) |

## 주요 기능

- **네이티브 Windows WinUSB 통신 (`windows-sys`)**: Windows 10/11에서 XTW-5 USB 인터페이스(`{F1347262-9770-2022-1013-103410341034}`)와 직접 통신합니다. Zadig나 `libusb` 등 추가 드라이버/DLL 설치가 필요 없습니다.
- **25 시리즈 SPI Flash 전체 기능**:
  - **칩 감지 (Detect)**: JEDEC ID 자동 판별 (DB 미등록 칩도 기본 용량 추론 지원)
  - **읽기 (Read)**, **빈칩검사 (Blank Check)**, **지우기 (Chip Erase)**, **쓰기 (Write)**, **검증 (Verify)**, 작업 **중지 (Stop)**
  - **맞춤형 자동 굽기 (Auto)**: **지우기 / 빈칩검사 / 쓰기 / 검증 / 0xFF 생략(고속)** 개별 체크박스 지원 (`0xFF` 생략은 지우기 또는 빈칩검사가 함께 선택된 경우에만 안전하게 활성화)
- **SOP8 클립 안정화**:
  - SPI 클럭 선택: `9 MHz`, `4.5 MHz`, `2.25 MHz (SOP8)`, `1.125 MHz (SOP8)`
  - 전송 오류 시 자동 파이프 초기화(`WinUsb_FlushPipe`) 및 청크 단위 재시도(최대 2회)
- **HxD 스타일 Hex 뷰어**:
  - 고정폭 `Courier New` 폰트, 8바이트 기준 중앙 구분, 줄무늬(Zebra) 배경, `0xFF` / `0x00` / 일반 데이터 색상 구분
  - **주소 이동 (HEX)** 및 하단 우측 정렬로 잘리지 않는 32비트 누적 `CheckSum` 표시
- **벡터 UI 및 다국어/테마**:
  - DPI 독립적인 커스텀 벡터 아이콘 툴바 (`egui`)
  - **다크 / 라이트** 테마 전환 및 실시간 **한국어 / English** 언어 전환
- **XTW-5 칩 DB (`data/mdb.yg`) 호환**:
  - 공식 소프트웨어의 3DES-ECB 암호화 DB(`data/mdb.yg`) 복호화 로드, 25 시리즈 SPI Flash 필터링(**63개 제조사, 1,418종**), 제조사 필터·실시간 검색 및 자연 정렬(`W25Q16` < `W25Q32` < `W25Q64` < `W25Q128` < `W25Q256`) 지원
  - 전체 지원 모델 목록: **[지원 칩 목록 (`SUPPORTED_CHIPS.md`)](SUPPORTED_CHIPS.md)**

## 설치 및 사용 방법

1. [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases)에서 `OpenXTW5-v0.1.1-win64.zip`을 내려받아 압축을 풉니다 (`OpenXTW5.exe`, 정제·자연 정렬된 `data/mdb.yg`, `SUPPORTED_CHIPS.md` 포함).
   ```text
   OpenXTW5.exe
   data/
   └── mdb.yg
   ```
   > **참고:** 소스에서 직접 빌드한 경우 `data/mdb.yg`를 `OpenXTW5.exe` 옆의 `data/` 폴더에 두세요. 파일이 없더라도 **칩 감지** 시 JEDEC ID 기반 기본 프로필로 동작할 수 있습니다.
2. XTW-5 장치를 USB에 연결한 뒤 `OpenXTW5.exe`를 실행합니다(Windows 10/11 기본 WinUSB 드라이버 사용).

## 소스에서 빌드하기

`build.rs`가 `assets/app.rc` 및 `assets/app.ico` 리소스를 임베드하기 위해 `x86_64-w64-mingw32-windres`를 호출하므로 Windows 타깃 빌드 시 `mingw-w64`가 필요합니다.

### WSL / Linux (Windows 크로스 컴파일)

```bash
sudo apt update && sudo apt install -y mingw-w64
rustup target add x86_64-pc-windows-gnu

cargo build --release --target x86_64-pc-windows-gnu
```

생성된 실행 파일: `target/x86_64-pc-windows-gnu/release/open-xtw5.exe`

### Windows 네이티브 빌드

GNU 타깃과 `mingw-w64`(예: MSYS2 설치 후 `x86_64-w64-mingw32-windres`가 `PATH`에 등록된 환경)를 사용합니다:

```powershell
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

*(MSVC 툴체인을 사용할 경우에도 `build.rs` 실행을 위해 `PATH`에 `x86_64-w64-mingw32-windres`가 있어야 합니다.)*

## XTW-5 하드웨어 프로토콜 요약

모든 제어 패킷은 빅 엔디안 길이와 CRC-16/Modbus를 사용합니다:

```text
[0x02 (STX)] [Opcode] [0x00] [0x01 (Flag)] [Len_H] [Len_L] [Payload...] [CRC16_H] [CRC16_L]
```

| Opcode | 설명 | 비고 |
|---|---|---|
| `0x10..0x12` | 장치 정보 | `0x10` 모델/FW(`BOOT*`는 부트로더 모드), `0x11` 시리얼, `0x12` HW 버전 |
| `0x20` | LED / 동작 상태 | `0` = 대기/성공, `1` = 작업 중, `3` = 오류 |
| `0x31` | 칩 감지 | 칩 패밀리, 3바이트 JEDEC ID, 채널 상태 반환 |
| `0x32` | 칩 지우기 | 초기화(`0xFF`) → 시작(`0x00`) → 완료(`0x55`)까지 상태(`0x01`) 폴링 |
| `0x34` | 메모리 읽기 | Raw Bulk IN 수신, **요청당 최대 4096 B (4 KB)** |
| `0x35` | 메모리 쓰기 | **요청당 1024 B (1 KB)** 전송 + ACK 응답 |
| `0x39` | 칩 파라미터 설정 | 타입, 전압(`0`=3.3V, `1`=1.8V, `2`=5.0V), 플래그, 페이지 크기, 용량 |
| `0x3A` | SPI 클럭 설정 | `2` = 9 MHz, `3` = 4.5 MHz, `4` = 2.25 MHz, `5` = 1.125 MHz |

> **경고:** **`0x34` 읽기 요청에 절대 4096 바이트(4 KB)를 초과하는 청크를 보내지 마세요.** 읽기 청크 크기는 항상 `4096` 바이트(`4 KB`) 이하로 유지해야 합니다.

## 면책 조항

OpenXTW5는 비공식 독립 오픈소스 프로젝트이며 Yaojie와 무관합니다. 실제 하드웨어에 쓰기 작업을 하기 전 칩 모델, 동작 전압(`3.3V` / `1.8V`), 버퍼 데이터를 반드시 확인하세요. 사용으로 인한 책임은 사용자에게 있습니다.

## 라이선스

[MIT License](LICENSE)를 따릅니다.
