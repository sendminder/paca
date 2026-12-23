# Paca 실행 검증 기록

검증은 저장소 루트에서 수행한다. [개발 현황과 다음 작업](STATUS.md)에서 현재 상태를 요약하고 [통합 개발 문서](DEVELOPMENT_PLAN.md)에서 개발 목표와 통과 조건을 관리한다. 아래 기록은 시험한 환경에 한정한다.

## macOS arm64 · 2026-12-23

- 기준 코드는 [로컬 서비스 구현](https://github.com/sendminder/paca/commit/4f3147f)이다.
- 호스트는 macOS 15.0.1 arm64, 도구는 rustc 1.100.1, Cargo 1.100.1, Apple Clang 16.0.0이다.
- Rust 컴파일러 작업 공간의 `cargo tree --frozen`은 `paca` 한 개다. 선택형 웹 SDK의 전체 패키지 그래프는 [별도 목록](../sdk/web/COMPONENTS.csv)에 있다.

### 빈 캐시와 네트워크 차단

```sh
python3 -B tools/check_offline.py
./tools/build-web-sdk
python3 -B tools/check_offline.py --web
```

[격리 시험](../tools/check_offline.py)은 임시 디렉터리에 컴파일러 소스와 예제를 복사한다. 새 `HOME`과 빈 `CARGO_HOME`을 만들고 준비된 Rust 도구와 링커를 사용한다. `--web`을 지정하면 미리 준비한 웹 SDK의 링크 입력을 별도로 복사한다. SDK를 처음 내려받는 과정은 오프라인 빌드 범위에 포함되지 않는다.

macOS에서는 `sandbox-exec`로 네트워크를 차단하고 루프백 바인드가 실제로 거부되는지 먼저 확인했다. 기존 Cargo 패키지 디렉터리와 저장소 빌드 결과에 대한 읽기도 차단했다. 새 컴파일러와 일반 앱, 웹 앱을 빌드하고 테스트 바이너리를 실행했다. 패키지 소스 캐시가 새로 생성되지 않았다.

| 시험 | 관측 결과 |
|---|---|
| `hello.paca` 검사와 릴리스 빌드 | 종료 상태 0 |
| 도구와 저장소에 대한 읽기를 차단하고 프로그램 실행 | 표준 출력 `Hello, Paca!\n` |
| `checkout.paca` 네이티브 테스트 | `3 passed, 0 failed` |
| `catalog.paca` 빌드 후 SDK와 Rust 도구를 숨기고 실행 | 루프백 HTTP 상품 조회와 오류 응답 검증 성공 |
| 서버의 `otool -L` | `/usr/lib/libiconv.2.dylib`, `/usr/lib/libSystem.B.dylib` |

서버를 시험할 때는 로컬 클라이언트 접속을 위해 네트워크를 허용했다. 이 시험은 같은 호스트에서 접근 권한을 제한했다. 독립적인 새 OS 설치에서의 배포 시험은 남아 있다.

### 스키마와 실제 통신

```sh
cargo build --frozen
python3 -B tools/check_schemas.py target/debug/paca --external
python3 -B tools/check_web.py target/debug/paca --grpc --release
```

독립 검증에는 `protoc` 23.4, `openapi-spec-validator` 0.9.0, `grpcio`와 `grpcio-tools` 1.86.1을 사용했다. 이들은 검증 환경에만 설치했다. [스키마 시험](../tools/check_schemas.py)은 파일·표준 출력 일치, OpenAPI 문서 유효성, `.proto` 컴파일, 상품 메시지 인코딩과 디코딩을 확인한다. [통신 시험](../tools/check_web.py)은 생성된 바이너리 하나를 임시 포트 두 개로 실행하고 생성한 `.proto`에서 독립 클라이언트를 만든다.

| 상품 번호 | HTTP | 단건 gRPC |
|---|---|---|
| 7 | 200, `{"id":7,"name":"pen"}` | `OK`, 동일한 필드 |
| 0 | 400, `InvalidId` | `INVALID_ARGUMENT` |
| 8 | 404, `Missing` | `NOT_FOUND` |
| `abc` | 400, `InvalidRequest` | 정수 필드로 전송하지 않음 |

오류 후 상품 7을 다시 조회했고 종료 신호를 보낸 뒤 서버 종료 상태 0을 확인했다. 이 결과로 장시간 안정성, 성능 우위 또는 운영 보안을 판정하지 않는다.

### POST와 단건 메시지 경계

[에코 서비스](../examples/echo.paca)를 두 번째 실행 파일로 빌드해 같은 통신 시험에 포함했다. 한글과 이모지, `i64`의 최댓값, `false`, 바이트 `00 ff 01`이 왕복한 뒤 원본과 일치했다. JSON 객체 대신 배열을 보낸 경우, 잘못된 Base64, 선언하지 않은 필드, 범위를 넘은 정수는 HTTP 400이었다.

- HTTP 본문이 정확히 1 MiB일 때 200, 1바이트를 더 보냈을 때 413을 확인했다. 길이를 미리 지정하지 않은 청크 전송에서도 초과를 거부했다.
- Protobuf 메시지 크기가 정확히 1 MiB인 요청을 처리했고 1바이트를 더 보냈을 때 `RESOURCE_EXHAUSTED`를 확인했다. 이 크기는 gRPC 프레임 머리말을 제외한 메시지 크기다.
- 두 프로토콜에서 크기 초과 요청 뒤에 정상 요청을 다시 보냈고 응답 값이 일치했다.

### 고정 요청률 HTTP 비교

[예비 측정 기록과 원자료](../benchmarks/http/results/README.md)에 다섯 회차의 지연 분포와 서버 CPU 측정값을 보관한다. 첫 실험에서는 발생기가 예약한 112,500건 중 8건을 보내지 못했다. 동시 작업과 대기열을 각각 16에서 64로 늘리고 두 구현을 모두 다시 측정했을 때 112,500건의 상태, 미디어 타입과 본문이 일치했다. 부하 발생기와 서버가 같은 기기의 CPU를 사용했다.

## Linux x86-64 교차 빌드와 독립 실행 · 2026-12-23

macOS arm64에서 Rust 1.100.1의 `x86_64-unknown-linux-musl` 표준 라이브러리와 `rust-lld`를 사용했다. 앱 빌드에는 대상별 C 컴파일러를 설치하지 않았다.

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --frozen
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld cargo build --frozen --release --target x86_64-unknown-linux-musl
./tools/build-web-sdk --offline --target x86_64-unknown-linux-musl
python3 -B tools/check_linux.py target/debug/paca --web
```

- `hello`, `order`, `catalog`, `echo`를 서로 다른 두 디렉터리에서 같은 도구와 SDK로 빌드했다. 예제마다 결과가 바이트 단위로 일치했고 모두 x86-64 정적 PIE였다. `PT_INTERP`와 `DT_NEEDED` 항목이 없었다. 다른 기기에서 준비한 SDK까지 같은 결과가 나오는지는 별도 검증 대상이다.
- 최초 빌드에서는 웹 SDK가 Cargo 캐시의 절대 경로를 오류 위치에 기록했다. 빌드 도구에서 저장소, Cargo 캐시, 생성한 Rust 소스의 경로를 고정한 뒤 네 예제에서 임시 빌드 폴더, 저장소, 캐시 경로가 남아 있지 않음을 확인했다.
- 별도 디스크, 호스트 공유 디렉터리와 외부 네트워크 장치가 없는 QEMU 11.2.0 TCG 가상 머신에 Alpine 3.25.1의 Linux 7.3.9-0-virt x86_64 커널을 부팅했다. 초기 파일 시스템에 BusyBox, musl, 검증할 프로그램과 예제를 넣었다. Rust 도구, Cargo 캐시와 웹 SDK는 넣지 않았다.
- Linux용 Paca 컴파일러로 예제 여섯 개의 `check`와 `fmt --check`를 통과했다. `hello`는 `Hello, Paca!`를 출력했고 `order`에서 한글로 정상 결과와 두 오류가 출력됐다. `catalog`의 루프백 HTTP 요청은 상품 7에서 `{"id":7,"name":"pen"}`, 상품 8에서 404였다. `SIGTERM` 이후 종료 상태는 0이었다. 에뮬레이션 환경의 속도는 성능 비교에 사용하지 않았다.

## M1 대상별 판정 · 2026-12-23

macOS arm64와 에뮬레이션한 Linux x86-64에서 컴파일러와 앱을 각 대상 안에서 빌드했다. 같은 [명령행 시험](../compiler/tests/cli.rs)과 [입력 시험](../compiler/tests/syntax.rs)을 포함해 각각 51개가 통과했다. [macOS 결과](verification/macos-arm64-m1.txt)와 [Linux 가상 머신 출력](verification/linux-musl-m1.txt)을 보관한다. macOS 기록에서 임시 경로를 일반 이름으로 바꿨고 Linux 기록에서 터미널 색상 코드를 제거했다.

| 확인한 동작 | 결과 |
|---|---|
| 독립 실행 | 두 환경에서 종료 상태 0과 `Hello, Paca!\n` 일치 |
| 출력 데이터 | 한글, 이모지, 빈 문자열, 따옴표, 역슬래시, 중괄호와 `//`의 바이트 보존 |
| 타입 오류 | `print(42)`에서 `E0201` 한 개, 상태 1. 원본 바이트 범위는 20–22, 한글 주석과 CRLF를 추가한 경우 36–38 |
| 파일 보호 | 부분 파일을 남기고 실패한 백엔드, 도구 누락, 읽기 전용 파일과 소스 별칭에서 기존 내용 보존 |
| 입력 한도 | 상품 예제를 매 바이트 경계에서 잘라 검사. 고정 시드로 만든 1,024쌍의 변경된 예제와 임의 바이트, 크기와 토큰 한도 초과를 검사 |

### macOS에서 다시 실행하기

```sh
cargo test --tests --frozen
./tools/build-web-sdk --offline
python3 -B tools/check_offline.py --web
```

앞의 네트워크 격리 시험을 최신 구현에서 다시 실행했다. 기본 앱과 상품 서버에서 저장소, 임시 빌드 디렉터리, Rust 도구, SDK와 캐시의 절대 경로가 남지 않았음을 확인했다. macOS에서는 별도 디버그 정보 제거 도구를 실행할 때 LLVM 라이브러리를 찾지 못해 경로가 남을 수 있었다. 릴리스 빌드에서 링커에 `-S`를 전달하도록 변경했다.

### Linux에서 직접 빌드한 조건

위와 같은 QEMU와 Alpine 커널의 새 메모리 파일 시스템을 사용했다. 네트워크 장치와 호스트 공유 경로가 없었고 가상 머신 안에서 루프백도 껐다. 공식 Rust 1.100.1의 x86-64 musl용 rustc, Cargo, 표준 라이브러리, LLD 23.1.5와 도구 실행용 musl·libgcc를 넣었다. 미리 빌드한 Paca 컴파일러와 앱, 웹 SDK는 넣지 않았다. 소스 트리에는 `Cargo.toml`, `Cargo.lock`, `compiler/`, `examples/`와 회귀 시험에서 읽는 `docs/DEVELOPMENT_PLAN.md`를 포함했다.

```sh
export CARGO_HOME="$(mktemp -d)" CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=1
cargo build --frozen
for file in examples/*.paca; do target/debug/paca check "$file"; done
target/debug/paca build examples/hello.paca --release -o app
./app
target/debug/paca run examples/hello.paca
target/debug/paca test examples/checkout.paca
cargo test --tests --frozen
```

Cargo 소스 캐시가 생성되지 않았다. 테스트 후 가상 머신 안에서 564,736바이트의 `app` 하나만 남긴 디렉터리를 `chroot`로 지정해 빈 환경에서 실행했다. 정적 바이너리 하나로 출력 대조에 성공했다. 이 M1 시험은 물리 x86 서버의 부하 측정과 웹 SDK 제작을 포함하지 않았다. Linux 내부의 웹 SDK 빌드는 뒤의 [별도 검증](#linux-내부에서-웹-sdk-빌드)에서 다룬다.

## 독립 실행형 HTTP·gRPC 클라이언트

[검증용 Go 클라이언트](../tools/probe/main.go)는 Go 1.25.0 표준 라이브러리로 빌드했다. 기본 설정은 `127.0.0.1`의 HTTP 8080, gRPC 9090이다. Python이 없는 Linux 실행 환경으로 옮겨서 쓸 수 있다. 클라이언트는 상품, 에코, 재고 예제의 Protobuf 필드와 비압축 단건 프레임만 알고 있다. 일반 스키마 호환성은 별도의 생성 클라이언트로 검증한다.

```sh
go build -trimpath -o target/probe tools/probe/main.go
python3 -B tools/check_web.py target/debug/paca --release --probe target/probe
CGO_ENABLED=0 GOOS=linux GOARCH=amd64 go build -trimpath -o target/probe-linux tools/probe/main.go
```

Linux x86-64 가상 머신에서 상품 서버를 시작한 뒤 `./probe-linux catalog`를 실행했다. 서버를 종료한 뒤 에코 서버를 시작해 `./probe-linux echo`도 실행했다. [가상 머신의 실행 출력](verification/linux-services.txt)을 남겼다.

- 상품 7·0·8의 HTTP 상태가 차례로 200·400·404였고 gRPC 최종 상태는 0·3·5였다. 응답의 미디어 타입과 HTTP 버전을 대조했다.
- 유효한 상품 번호 7에 `grpc-timeout: 0n`을 지정하면 `DEADLINE_EXCEEDED`, 단위가 잘못된 `bad`를 보내면 `INVALID_ARGUMENT`였다. 이후 정상 요청은 `OK`였다.
- 에코 서버에서 HTTP JSON과 gRPC Protobuf에 보낸 값이 돌아왔다. 두 서버 모두 종료 신호 후 상태 0으로 끝났다.

## 포화, 기한, 취소와 종료 · 2026-12-23

macOS arm64에서 [자원 시험](../tools/check_runtime.py)이 자체 에코 서버를 임시 포트로 실행했다. 기본 HTTP 시험은 Python 표준 라이브러리만 필요하다. 아래 실행에는 `grpcio`와 독립 기한 시험용 Go 클라이언트도 사용했다.

```sh
cargo build --frozen
./tools/build-web-sdk --offline
go build -trimpath -o target/probe tools/probe/main.go
python3 -B tools/check_runtime.py target/debug/paca --grpc --probe target/probe
```

| 시험 | 관측 결과 |
|---|---|
| 활성 128건, 대기 64건 | 추가 HTTP 요청은 503 `Busy`, gRPC는 `RESOURCE_EXHAUSTED` |
| 대기 중인 요청의 기한 | 클라이언트 전송 제한 6초와 분리해 서버에 80ms를 지정했다. gRPC 최종 상태는 `DEADLINE_EXCEEDED` |
| 대기 취소 | 마지막 대기 자리를 차지한 gRPC 호출을 취소하자 처리 중인 128건을 유지한 상태에서 `/readyz`가 503에서 200으로 회복 |
| 요청 슬롯 회수 | 처리 중인 연결을 닫자 대기 64건이 모두 HTTP 200과 원래 JSON을 반환했다. 다음 gRPC 호출도 성공 |
| 느린 본문 | `100 Continue` 후 본문을 보내지 않자 약 3초 후 408 `RequestTimeout`. 다음 준비 확인은 200 |
| 정상 종료 | 이미 접수한 요청의 본문을 보내기 전에 `SIGTERM`을 보냈다. 리스너가 닫힌 뒤 그 요청을 완료하고 200과 종료 상태 0을 확인 |

수정 전에는 대기열이 가득 차면 `/livez`와 `/readyz`가 모두 503 `Busy`였다. 수정 후에는 두 확인 경로가 작업 대기열을 사용하지 않아 `/livez`는 200, `/readyz`는 503 `NotReady`였다. TCP 연결 상한까지 도달하면 새로운 연결은 거부될 수 있다. 대기 취소와 포화 복구는 같은 서버에서 두 번 반복했다. 이 시험은 이미 실행 중인 동기 함수의 강제 중단이나 장시간 메모리 안정성을 검증하지 않는다.

### 읽기를 중단한 클라이언트

같은 자원 시험에서 HTTP 클라이언트의 수신 버퍼를 1,024바이트로 요청하고 약 1 MiB의 에코 응답을 받다가 헤더 뒤에서 읽기를 멈췄다. 별도 gRPC 연결에는 요청을 보내지 않았다.

- macOS arm64에서 수정 전에는 4.06초 후에도 서버 프로세스가 두 TCP 소켓을 유지했다. 수정 후 3.24초 시점에 `lsof`로 확인했을 때 두 소켓 모두 정리됐다. 다른 연결의 `/livez`는 계속 200이었다.
- 재실행한 자원 시험에서 첫 gRPC 요청이 없을 때 약 3초 후 연결이 닫혔다. HTTP 클라이언트가 읽기를 재개하자 응답은 도중에 끊겨 있었고 다음 정상 에코 요청은 성공했다. 운영체제가 전체 응답을 먼저 버퍼링하는 환경에서는 전송 지연을 재현하지 못했다고 표시한다.
- [SDK 시험](../sdk/web/src/connection.rs)에서 응답 본문을 버려도 분할된 바이트 버퍼가 남아 있으면 처리 자리가 유지됐다. 마지막 참조를 제거하거나 전송 전 응답을 취소하면 자리가 반환됐다. 가상 시계로 첫 헤더, 유휴 상태와 동시 응답의 독립 기한도 확인했다.

## 호출 범위 대여 · 2026-12-23

문법 0.3의 [대여 예제](../examples/borrow.paca)를 macOS arm64와 오프라인 Linux x86-64 가상 머신에서 실행했다. `paca run examples/borrow.paca --release`의 출력은 `pen`과 `pencil` 두 줄이었다. `paca test examples/borrow.paca`에서는 읽기 대여 두 개가 공존하고 상품 이름을 바꾼 뒤에도 재고가 유지되는 것을 확인했다.

- 양쪽에서 `cargo test --tests --frozen`의 컴파일러 시험 58개가 통과했다. [명령행 시험](../compiler/tests/cli.rs)은 다른 함수에 수정 대여를 전달하고 실패를 처리한 뒤 같은 원본으로 재시도하는 동작을 디버그와 릴리스에서 대조했다.
- [컴파일 거부 시험](../compiler/tests/borrows.rs)에서 대여 중 이동·수정, 서로 다른 필드를 통한 충돌, 빌린 문자열을 레코드나 `Option`에 담아 유출하는 경우를 포함했다. 문법 검사기 두 개가 예제와 변형 900개의 수락 여부에 동의했다.
- macOS에서 상품 요청을 `invalid(&request)`로 검사하는 별도 예제를 빌드하고 HTTP·gRPC 응답과 기한 처리를 대조했다. 웹 처리 함수가 받는 요청 자체는 계속 값으로 전달한다.

## 정수 경계와 계산 결과 · 2026-12-23

문법 0.4의 [경계값 대조 시험](../tools/check_arithmetic.py)은 Python의 임의 정밀도 정수로 기댓값을 계산한다. 각 폭에서 최솟값·최댓값, 그 안쪽 값, 0과 부호가 다른 수를 포함한 11개를 고른다. 이항 연산 5개에 121쌍씩, 부호 변경에 11개씩 적용해 `i32`와 `i64`를 합쳐 1,232건이다. 나눗셈은 절댓값으로 몫을 구하고 부호를 적용하며 이 몫으로 나머지를 구한다.

```sh
cargo build --frozen
python3 -B tools/check_arithmetic.py target/debug/paca
./paca test examples/arithmetic.paca --release
```

- macOS arm64에서 디버그와 릴리스가 각각 1,232건 모두 일치했다. 문법 검사기 두 개의 수락 여부도 1,107개 입력에서 일치했다.
- [명령행 회귀 시험](../compiler/tests/cli.rs)은 같은 변수를 수정하는 두 인자의 평가 순서, 두 정수 폭의 최솟값을 -1로 나눌 때의 처리와 음수 몫·나머지를 검사한다.
- macOS arm64와 외부망을 끈 Linux x86-64 가상 머신에서 컴파일러 시험이 각각 62개 통과했고 [정수 예제](../examples/arithmetic.paca)도 두 환경에서 4개 모두 통과했다.

## 재고 미리보기 · 2026-12-23

[재고 계산](../examples/stock.paca)은 현재 수량과 증감을 매 요청에서 받고 결과를 저장하지 않는다. `./paca test examples/stock.paca --release`로 전량 차감과 세 가지 도메인 오류를 검사했다.

- macOS arm64에서 [웹 통신 시험](../tools/check_web.py)으로 동일한 입력 11건을 HTTP와 생성한 Python gRPC 클라이언트에서 대조했다. 재고 부족은 `409`와 `FAILED_PRECONDITION`, 음수 재고는 `400`과 `INVALID_ARGUMENT`, 합의 범위 초과는 `422`와 `OUT_OF_RANGE`였다. 오류 뒤 정상 요청도 성공했다.
- JSON에서 필드 누락·범위 초과·불리언 등 5건은 `400 InvalidRequest`였다. proto3에서 필드가 모두 생략된 요청의 결과는 0이었다. [Go 클라이언트](../tools/probe/main.go)는 음수의 가변 길이 표현과 값이 0인 응답의 빈 메시지까지 검사했다.
- `python3 -B tools/check_schemas.py target/debug/paca --external`로 상품·에코·재고 모두 OpenAPI 검사와 `protoc`의 메시지 인코딩·디코딩을 통과했다. 두 파서가 1,573개 입력의 문법 판정에 동의했다.
- Linux x86-64용 실행 파일 일곱 개를 각각 두 번 빌드했다. 결과가 예제별로 일치했고 모두 정적 PIE였다. 도구와 SDK가 없는 Linux 가상 머신에서 Go 클라이언트로 예제 서버 세 개를 차례로 시험했다. 재고 8건에 대해 양쪽 응답을 대조했고 서버마다 `SIGTERM` 후 종료 상태는 0이었다.

## SDK 구성품과 대상 조회 · 2026-12-23

`./paca inspect examples/stock.paca --format json --components`로 일반 프로그램의 앱 패키지, 웹 서비스의 SDK, 예상 수신 주소를 구분했다. [격리 시험](../tools/check_offline.py)은 조회할 때 `PATH`를 비우고 존재하지 않는 `RUSTC`를 지정했다. 소스에 포함된 문자열, 로컬 경로와 실제 포트 설정을 보고서에 출력하지 않는지도 검사했다.

- macOS arm64에서 네트워크를 끄고 SDK가 있는 경우와 없는 경우를 각각 실행했다. SDK가 있을 때는 62개 구성품의 이름·버전·라이선스·출처·체크섬·빌드 특성이 CSV 기록과 일치했다. `deps`의 라이브러리 45개, 매크로 5개도 보고서와 일치했다. SDK가 없을 때는 서비스에 `missing`, 일반 프로그램에 `not-required`가 표시됐다.
- macOS용 SDK로 Linux 빌드를 요청한 경우와 그 반대의 경우 모두 `incompatible`이 표시됐다. `build`는 종료 코드 2였고 기존 실행 파일을 유지했다. [명령행 시험](../compiler/tests/cli.rs)에서 미등록 파일, 잘못된 메타데이터와 선언하지 않은 수신 주소도 확인했다.
- [패키징 시험](../tests/test_sdk.py)은 이름이 같고 버전이 다른 패키지를 구분한다. 버전이나 체크섬이 바뀐 목록과 중복·누락 항목을 거부했다. 이 비교는 설치된 파일의 서명 검증이나 취약점 감사를 포함하지 않는다.
- macOS arm64와 네트워크를 끈 Linux x86-64 가상 머신에서 컴파일러 시험 65개가 각각 통과했다. Linux에서 SDK를 설치하지 않고 재고 처리 함수 4개 시험을 실행하고, 같은 서비스의 조회 결과가 `missing`임을 확인했다.

## 개발 서버 프로세스와 종료 신호 · 2026-12-24

수정 전 macOS arm64에서 `paca run examples/catalog.paca`의 PID에만 `SIGTERM`을 보내면 CLI가 신호로 종료됐고 자식 서버와 임시 빌드 디렉터리가 남았다. 프로세스 그룹 전체를 종료한 경우에는 보이지 않던 문제였다.

- Unix 웹 서비스는 빌드 후 `exec`로 같은 PID를 이어받는다. 임시 서버가 시작하면서 파일 이름과 빌드 폴더, PID를 대조한 뒤 자신의 임시 실행 파일과 빈 전용 폴더만 정리한다. 배포용 `build`에는 이 동작이 없다. 일반 프로그램과 테스트의 임시 파일은 실행이 끝날 때 정리한다.
- [자원 시험](../tools/check_runtime.py)에서 디버그 서버의 주소를 읽은 직후 `SIGINT`를 보냈다. 릴리스 서버에서는 `100 Continue`를 받은 뒤 원래 PID에 `SIGTERM`을 보냈다. 새 연결은 차단됐고 접수한 요청은 HTTP 200과 원래 본문을 돌려줬다.
- 두 경우 모두 종료 코드는 0이었고 두 수신 포트와 빌드 폴더가 남지 않았다. 저장소 실행 명령과 컴파일된 CLI 양쪽에서 재현했다. 컴파일 자체가 진행 중인 시점의 강제 종료까지 검증한 것은 아니다.

## 서버 관측 · 2026-12-24

`PACA_OBSERVE`를 생략하거나 `off`로 지정한 실행 파일은 기존 [통신 시험](../tools/check_web.py)과 [종료 시험](../tools/check_runtime.py)을 통과했다. 다음은 [관측 시험](../tools/check_observe.py)에서 집계 또는 요청별 기록을 선택한 경우다. 검증용 `--grpc`는 Python의 `grpcio`를, `--probe`는 Go 표준 라이브러리 클라이언트를 사용한다.

```sh
cargo build --frozen
./tools/build-web-sdk --offline
go build -trimpath -o target/probe tools/probe/main.go
python3 -B tools/check_observe.py target/debug/paca --grpc --probe target/probe
```

- macOS arm64에서 경로 변수, 쿼리, 요청 ID, 인증 헤더, 쿠키와 본문에 넣은 시험용 표식이 로그에 없었다. 상품 예제의 HTTP 200·400·404와 gRPC 0·3·5·4·4·3·0을 대조했다.
- 처리 128건과 대기 64건을 채운 뒤 회복하는 시험을 두 번 수행했다. `summary` 모드에서 요청별 이벤트 없이 누적 집계가 나왔다. 종료 시점에 HTTP 394건과 gRPC 4건이 응답 결정 397건과 취소 1건으로 나뉘었다. 이 중 처리 슬롯 부족으로 거부한 요청 3건과 기한 만료 1건이 기록됐다. 조회 요청 수는 실행 시점에 따라 달라질 수 있다.
- `requests` 상태에서 로그 파이프를 읽지 않은 채 `/livez`에 2,048번 요청했다. 전부 200을 받았고 로그를 읽기 전에 서버가 4초 안에 종료됐다. [SDK 단위 시험](../sdk/web/src/observe.rs)은 출력 대기열이 가득 차거나 닫힌 경우 누락 수 증가를 검사했다. 로그 유실 없이 모든 상황을 기록한다는 보장은 없다.
- macOS에서 교차 빌드한 재고 서버를 Linux x86-64 가상 머신에서 실행했다. HTTP 8건과 gRPC 8건의 종료 집계는 응답 결정 16건, 해당 예제의 의도한 오류 8건이었다. 활성·대기 슬롯, 연결과 관측 이벤트 누락은 모두 0이었다.

## Linux 내부에서 웹 SDK 빌드

2026-12-24 KST에 [225a80a](https://github.com/sendminder/paca/commit/225a80a) 기준으로 SDK를 만드는 단계부터 Linux x86-64 가상 머신 안에서 실행했다. 관측 기능을 추가하기 전의 코드다. [9fbd306](https://github.com/sendminder/paca/commit/9fbd306)의 관측 기능은 위의 교차 빌드로 확인했다.

### 환경과 입력

- QEMU 11.2.0 TCG, vCPU 2개, RAM 3,780 MiB, Alpine Linux 7.3.9-0-virt, `x86_64-unknown-linux-musl`, Rust·Cargo 1.100.1, Python 3.14.11을 사용했다. 가상 머신에 외부 네트워크 장치·디스크·호스트 공유 디렉터리를 연결하지 않았다.
- 부팅 이미지의 컴파일러, SDK, 예제와 패키징 도구 등 입력 파일 60개가 해당 커밋과 일치했다. SDK 제작에 필요한 레지스트리 인덱스와 `.crate` 파일 62개를 미리 복사했다. 루프백은 빌드 중 끄고 서비스 통신 시험에서만 켰다.
- 첫 시도에서 빌드용 절차 매크로를 공유 라이브러리로 링크할 때 `rust-lld`가 `libgcc_s`와 `libc`를 찾지 못했다. 가상 머신 안에서 `libgcc_s.so`를 설치된 `libgcc_s.so.1`로 연결하고, 링커 호출에 `-shared`가 있을 때만 `-L/lib -L/usr/lib`를 추가했다. 작은 매크로를 만들고 호출해 확인한 후 SDK를 빌드했다.

### 빌드 순서

아래 명령은 도구와 라이브러리 경로를 준비한 가상 머신 안에서 실행한 주요 단계다. `/cache`에는 사전 준비한 SDK 소스가 있다. `/tmp/empty`는 앱 빌드 직전에 새로 만든 빈 폴더다.

```sh
export CARGO_NET_OFFLINE=true
export CARGO_HOME=/cache
python3 -B tools/sdk_manifest.py > /tmp/list.csv
cmp /tmp/list.csv sdk/web/COMPONENTS.csv
./tools/build-web-sdk --offline

mkdir /tmp/empty
export CARGO_HOME=/tmp/empty
cargo build --frozen
target/debug/paca inspect examples/stock.paca --format json --components
target/debug/paca test examples/stock.paca
target/debug/paca build examples/catalog.paca --release -o /catalog
target/debug/paca build examples/stock.paca --release -o /stock
```

`inspect`에서 앱 패키지는 0개였고 `webSdk.status`는 `packaged`였다. SDK가 제공한 구성품 62개 중 대상용 라이브러리는 45개, 호스트 매크로는 5개였다. 재고 미리보기 처리 함수 시험은 4개 모두 통과했다.

### 실행 결과

두 앱의 빌드가 끝날 때까지 새 `CARGO_HOME`에 `registry/src`가 생기지 않았다. 이어서 루프백을 켜고 [Go 시험 클라이언트](../tools/probe/main.go)로 HTTP 12건과 단건 gRPC 16건의 응답을 확인했다. 아래 숫자는 요청 순서대로 받은 상태 코드다. 잘못된 입력, 재고 부족, 기한 만료 등 의도한 실패도 기대한 응답과 일치했다.

| 예제 | HTTP | gRPC |
|---|---|---|
| 에코 | 200 | 0 |
| 상품 조회 | 200, 400, 404 | 0, 3, 5, 4, 4, 3, 0 |
| 재고 미리보기 | 200, 200, 409, 400, 422, 409, 200, 200 | 0, 0, 9, 3, 11, 9, 0, 0 |

- `paca run examples/echo.paca`로 시작한 프로세스에 `SIGTERM`을 보내 종료 코드 0을 확인했다. `/tmp`에 `.paca-build-*` 임시 디렉터리가 남지 않았다.
- 상품과 재고 서버는 `catalog`(3,202,232바이트)와 `stock`(3,284,344바이트) 두 파일만 넣은 `/deploy`에서 각각 `env -i /bin/busybox chroot /deploy "/$name"`으로 실행했다. 서버가 보는 파일 시스템에 Rust, SDK와 Python이 없었다. 클라이언트는 같은 가상 머신의 `chroot` 밖에서 실행했다. 두 서버 모두 `SIGTERM`을 받고 종료 코드 0을 반환했다.

[가상 머신 실행 기록](verification/linux-web-sdk.txt)은 터미널 색상 코드와 줄바꿈을 정리한 출력이다. 이 시험은 오프라인 빌드와 독립 실행을 확인했다. 에뮬레이션에 걸린 시간은 성능 비교에 쓰지 않는다.
