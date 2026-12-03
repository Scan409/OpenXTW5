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
  - **칩 감지 (Detect)**: JEDEC 원 제조사 최우선 자동 판별, 동일 JEDEC ID 호환 모델이 2개 이상일 때 AsProgrammer 스타일 **호환 칩 선택 팝업** 표시(`1.8V`/`3.3V` 경고 및 DB 미등록 칩 기본 용량 추론 지원)
  - **읽기 (Read)**, **빈칩검사 (Blank Check)**, **지우기 (Chip Erase)**, **쓰기 (Write)**, **검증 (Verify)**(부분 버퍼 검증 시 `read_range`로 필요한 바이트만 읽어 검증), 작업 **중지 (Stop)**
  - **맞춤형 자동 굽기 (Auto)**: **지우기 / 빈칩검사 / 쓰기 / 검증 / 0xFF 생략(고속)** 개별 체크박스 지원 (`0xFF` 생략은 지우기 또는 빈칩검사가 함께 선택된 경우에만 안전하게 활성화)
  - **위험 작업 안전 확인**: **지우기** 실행 전 확인창을 띄우며, 기본 4 KB `0xFF` 빈 버퍼를 실수로 기록하는 것을 방지하고 버퍼 크기가 칩 용량보다 작을 때 경고를 표시합니다
  - **파일 입출력 및 드래그 앤 드롭**: `.bin`, `.rom`, `.cap` 열기 및 **창 드래그 앤 드롭** 열기, `<모델명>@<용량>.bin`(예: `W25Q64FV@8MB.bin`) 덤프 저장을 지원하며 **ASUS/AMI UEFI Aptio Capsule(`.cap`)의 2,048바이트(`0x800`) 헤더를 자동 감지해 제거**하므로 순수 ROM이 오프셋 `0`부터 정렬됩니다
- **SOP8 클립 안정화 및 실시간 SPI 클럭 동기화**:
  - **실시간 SPI 클럭 동기화**: 장치 연결 시 저장된 SPI 클럭을 조회(`Op 0x3A 0x0A`)해 UI와 맞추며, 속도 변경(`9 MHz`, `4.5 MHz`, `2.25 MHz (SOP8)`, `1.125 MHz (SOP8)`) 시 즉시 장치에 적용합니다
  - **SOP8 안전 2회 읽기 검증 (`2회 읽기 검증(SOP8)`)**: 칩을 연속 2회 읽어 바이트 단위로 교차 대조해 불일치가 `0`건일 때만 버퍼에 반영합니다
  - 전송 오류 시 자동 파이프 초기화(`WinUsb_FlushPipe`) 및 청크 단위 재시도(최대 2회)
- **HxD 스타일 Hex 뷰어 및 버퍼 비교**:
  - 고정폭 `Courier New` 폰트, 8바이트 기준 중앙 구분, 줄무늬(Zebra) 배경, `0xFF` / `0x00` / 일반 데이터 색상 구분
  - **주소 이동 (HEX)** 및 **검색 (HEX / ASCII)**(`5A A5 F0 0F` 바이트열 또는 ASCII 문자열 순환 찾기) 지원
  - **파일 비교**: 현재 버퍼를 `.bin`, `.rom`, `.cap` 파일과 비교(Aptio `.cap` 헤더 자동 제거 포함)해 다른 바이트 수를 로그에 남기고 첫 불일치 위치로 바로 이동합니다
  - 하단 우측 정렬로 잘리지 않는 `CheckSum`(32비트 누적합)과 클릭으로 복사 가능한 IEEE `CRC32` 표시
- **벡터 UI 및 다국어/테마**:
  - DPI 독립적인 커스텀 벡터 아이콘 툴바 (`egui`)
  - **다크 / 라이트** 테마 전환 및 실시간 **한국어 / English** 언어 전환
- **내장 칩 DB 관리 (`data/mdb.yg`)**:
  - 시작 시 `data/mdb.yg`(3DES-ECB)를 복호화해 25 시리즈 SPI Flash(**기본 DB 기준 63개 제조사, 1,331종** — 비-NOR SPI-NAND 87종을 SPI25 목록에서 재분류하고 잘렸던 `_1.8` `1.8V` 항목 7종 수정 반영)를 불러오며, 제조사 필터·실시간 검색(모델명·제조사·JEDEC ID) 및 자연 정렬(`W25Q16` < `W25Q32` < `W25Q64` < `W25Q128` < `W25Q256`)을 지원합니다
  - **추가 / 편집 / 삭제 (`+ 추가` / `편집` / `삭제`)**: 동일 모델명이 있어도 안전한 인덱스 기반 편집·삭제를 지원하며 `data/mdb.yg`에 암호화 저장합니다(비-SPI25 레코드는 보존되며, 최초 수정 시 `data/mdb.yg.bak` 백업을 1회 자동 생성)
  - **감지된 ID 채우기 및 자동 주소 설정**: 감지된 칩의 JEDEC ID와 용량을 바로 채워 넣을 수 있으며, `4 KB` .. `256 MB` 용량, `32 / 64 / 128 / 256 / 512 B` 페이지 크기, `1.8V` / `3.3V` / `5.0V` 전압 선택과 `32 MB` 이상 4바이트 주소 모드(`0x04`) 자동 적용을 지원합니다
  - *(외부 프로그램 DB 가져오기 기능은 포함되지 않으며 `data/mdb.yg` 직접 관리만 지원합니다)*
  - 기본 지원 모델 목록: **[지원 칩 목록 (`SUPPORTED_CHIPS.md`)](SUPPORTED_CHIPS.md)**

## 설치 및 사용 방법

1. [GitHub Releases](https://github.com/Scan409/OpenXTW5/releases)에서 `OpenXTW5-v0.3.2-win64.zip`을 내려받아 압축을 풉니다 (`OpenXTW5.exe`, `data/mdb.yg`, `SUPPORTED_CHIPS.md` 포함).
   ```text
   OpenXTW5.exe
   data/
   └── mdb.yg
   ```
   > **참고:** 소스에서 직접 빌드한 경우 `data/mdb.yg`를 `OpenXTW5.exe` 옆의 `data/` 폴더에 두세요(또는 앱 내 **`+ 추가`** 버튼으로 새 `data/mdb.yg`를 생성할 수 있습니다). 파일이 없더라도 **칩 감지** 시 JEDEC ID 기반 기본 용량 추론으로 동작할 수 있습니다.
2. XTW-5 장치를 USB에 연결한 뒤 `OpenXTW5.exe`를 실행합니다(Windows 10/11 기본 WinUSB 드라이버 사용).

## 소스에서 빌드하기

`Cargo.toml`에서 `windows-sys`는 `[target.'cfg(windows)'.dependencies]`로 Windows 타깃에만 조건부 포함됩니다. Windows 타깃 빌드 시 `build.rs`가 `assets/app.rc` / `assets/app.ico` 임베드를 위해 `rc.exe`(MSVC) 또는 `x86_64-w64-mingw32-windres` / `windres`(GNU)를 자동 탐색하며, 해당 도구가 없더라도 경고를 출력한 뒤 아이콘 없이 정상 빌드됩니다.

### Windows 네이티브 빌드 (MSVC 또는 GNU)

```powershell
cargo build --release
```

- **MSVC 툴체인** (Windows 기본값): `rc.exe`가 있으면 아이콘을 임베드하고, 없으면 경고 후 아이콘 없이 빌드합니다. 생성 파일: `target/release/open-xtw5.exe`.
- **GNU 툴체인** (`x86_64-pc-windows-gnu`): `PATH`에 `x86_64-w64-mingw32-windres` 또는 `windres`가 있으면 아이콘을 임베드합니다. `--target x86_64-pc-windows-gnu` 지정 시 생성 파일: `target/x86_64-pc-windows-gnu/release/open-xtw5.exe`.

### WSL / Linux (Windows 크로스 컴파일)

```bash
sudo apt update && sudo apt install -y mingw-w64
rustup target add x86_64-pc-windows-gnu

cargo build --release --target x86_64-pc-windows-gnu
```

생성된 실행 파일: `target/x86_64-pc-windows-gnu/release/open-xtw5.exe`

## XTW-5 하드웨어 프로토콜 요약

모든 제어 패킷은 빅 엔디안 길이와 CRC-16/Modbus를 사용합니다:

```text
[0x02 (STX)] [Opcode] [0x00] [0x01 (Flag)] [Len_H] [Len_L] [Payload...] [CRC16_H] [CRC16_L]
```

| Opcode | 설명 | 비고 |
|---|---|---|
| `0x10` | 장치 모델 / FW (`DEV_INFO`) | `BOOT*` 접두사는 부트로더 모드 |
| `0x11` | HW 버전 (`HW_VERSION`) | 널 종료 / 공백 제거된 ASCII 문자열 |
| `0x12` | 장치 시리얼 (`DEV_SERIAL`) | 널 종료 / 공백 제거된 ASCII 문자열 |
| `0x20` | LED / 동작 상태 (`WORK_STATE`) | `0` = 대기/성공, `1` = 작업 중, `3` = 오류 |
| `0x31` | 칩 감지 (`DETECT_CHIP`) | 칩 패밀리, 3바이트 JEDEC ID, 채널 상태 반환 |
| `0x32` | 칩 지우기 (`CHIP_ERASE`) | 초기화(`0xFF`) → 시작(`0x00`) → 완료(`0x55`)까지 상태(`0x01`) 폴링 |
| `0x34` | 메모리 읽기 (`READ_MEM`) | Raw Bulk IN 수신, **요청당 최대 4096 B (4 KB)** |
| `0x35` | 메모리 쓰기 (`WRITE_MEM`) | **요청당 1024 B (1 KB)** 전송 + ACK 응답 |
| `0x39` | 칩 파라미터 설정 (`SET_CHIP_PARAMS`) | 타입, 전압(`0`=3.3V, `1`=1.8V, `2`=5.0V), 플래그(`32 MB` 이상 시 4바이트 주소 `0x04`), 페이지 크기, 용량 |
| `0x3A` | SPI 클럭 설정 / 조회 (`SET_SPI_SPEED`) | `2` = 9 MHz, `3` = 4.5 MHz, `4` = 2.25 MHz, `5` = 1.125 MHz; `0x0A` = 저장된 클럭 조회 |

> **경고:** **`0x34` 읽기 요청에 절대 4096 바이트(4 KB)를 초과하는 청크를 보내지 마세요.** 읽기 청크 크기는 항상 `4096` 바이트(`4 KB`) 이하로 유지해야 합니다.

## 면책 조항

OpenXTW5는 비공식 독립 오픈소스 프로젝트이며 Yaojie와 무관합니다. 실제 하드웨어에 쓰기 작업을 하기 전 칩 모델, 동작 전압(`3.3V` / `1.8V`), 버퍼 데이터를 반드시 확인하세요. 사용으로 인한 책임은 사용자에게 있습니다.

## 라이선스

[MIT License](LICENSE)를 따릅니다.
