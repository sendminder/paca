# Paca 웹 SDK 개발판

Paca의 `service` 선언을 로컬에서 실행할 때 쓰는 선택 구성품이다. 컴파일러와 별도 Cargo 작업 공간을 사용한다. 일반 프로그램, `check`, `fmt`, `test`와 스키마 생성은 이 SDK를 사용하지 않는다.

## 첫 빌드

저장소 루트에서 [고정 Rust 도구](../../rust-toolchain.toml), 시스템 링커와 Python 3로 실행한다. 첫 명령만 잠금 파일에 지정된 SDK 구성품을 받는다.

```sh
./tools/build-web-sdk
./paca build examples/catalog.paca -o target/catalog --release
./target/catalog
```

표준 오류에 두 수신 주소를 표시한다. 기본 HTTP 포트는 8080, gRPC 포트는 9090이다. `PACA_HTTP_PORT=0 PACA_GRPC_PORT=0 ./target/catalog`로 실행하면 운영체제가 사용 가능한 포트를 선택한다. 선언에 없는 프로토콜의 포트는 열지 않는다. `SIGINT` 또는 `SIGTERM`으로 종료한다.

Unix에서 `paca run`으로 웹 서비스를 실행하면 컴파일러의 프로세스가 서버로 교체된다. 주소가 출력된 후 실행 명령의 PID로 종료 신호를 보낼 수 있다. 이때 서버는 임시 실행 파일과 전용 폴더를 이미 정리한 상태다. `paca build`로 저장한 실행 파일은 종료 후에도 남는다.

초기 앱 빌드는 `rustc`와 시스템 링커를 사용한다. SDK를 다시 컴파일하지 않는다. 컴파일러는 `target/paca-web-sdk`에서 필요한 라이브러리와 매크로를 찾는다. SDK를 옮겼다면 `PACA_WEB_SDK`에 신뢰하는 SDK 디렉터리의 절대 경로를 지정한다. SDK도 같은 Rust 버전과 대상 환경에서 빌드해야 한다. Cargo 캐시에 구성품을 보관했다면 `./tools/build-web-sdk --offline`으로 SDK 자체를 다시 만들 수 있다.

## 요청 규칙

- HTTP/1.1은 [Hyper](https://docs.rs/hyper/), HTTP/2의 단건 gRPC는 Hyper와 [tonic](https://docs.rs/tonic/)을 사용한다. [Prost](https://docs.rs/prost/)가 바이너리 메시지를 읽고 쓴다.
- `GET`은 각 필드를 경로 구간에서 한 번씩 읽는다. `POST`는 `application/json` 객체 하나를 받는다. 선언하지 않은 필드와 누락된 필드를 거부한다. JSON의 `i64`는 십진 문자열, `bytes`는 표준 Base64 문자열이다.
- HTTP 경로는 고정 문자열을 쓰거나 `{id}`처럼 필드 한 개를 구간 전체에 지정한다. `GET /livez`는 처리 대기열과 별도로 200을 반환한다. `GET /readyz`는 요청을 받을 자리가 있으면 200, 대기열이 찼거나 종료 중이면 503 `NotReady`를 반환한다. 두 확인 요청도 TCP 연결과 헤더 한도의 적용을 받는다.
- 명시적으로 매핑한 실패는 HTTP에서 `application/problem+json`, gRPC에서 지정한 상태와 오류 항목 이름으로 전송한다. gRPC는 압축하지 않은 메시지 한 개를 받는다.
- 요청 본문과 단건 메시지의 상한은 각각 1 MiB다. 활성 요청은 최대 128개, 대기는 64개다. 대기와 본문 수신에는 최대 3초를 허용하고 더 짧은 `grpc-timeout`을 우선한다.
- 새 연결에서 3초 안에 첫 요청 헤더를 받지 못하면 연결을 닫는다. 이후 새 요청이 없으면 최대 30초까지 기다린다. HTTP/1.1 헤더 읽기 제한은 3초다. TCP 연결은 최대 256개, 한 HTTP/2 연결에서는 동시 스트림을 64개로 제한한다.
- 응답 생성 후에는 전송 계층이 마지막 앱 버퍼를 놓을 때까지 처리 자리를 유지한다. 전송 대기가 별도로 3초를 넘으면 해당 연결을 닫는다. 한 HTTP/2 연결을 공유하는 다른 스트림도 함께 종료될 수 있다. 이미 운영체제에 복사한 데이터의 수신 완료는 알 수 없다. 종료 신호를 받으면 리스너를 닫고 최대 10초간 진행 중인 연결을 정리한다.

## 요청 처리 상태 확인

기본 설정에서는 주소와 시작 오류만 표준 오류에 표시한다. 관측 기능은 SDK를 다시 만들고 서비스를 새로 빌드한 뒤 사용할 수 있다. 기존 캐시가 있으면 다음 명령으로 확인한다.

```sh
./tools/build-web-sdk --offline
./paca build examples/stock.paca --release -o target/stock
PACA_OBSERVE=summary ./target/stock
```

| `PACA_OBSERVE` | 표준 오류 출력 |
|---|---|
| 미설정 또는 `off` | 관측 이벤트 없음 |
| `summary` | 기동 후 5초 간격과 정상 종료 시점에 누적 집계 |
| `requests` | 집계와 요청별 처리 결과 |

그 외 값은 시작 오류다. 지정한 값 자체는 오류 문구에 넣지 않는다. 관측 이벤트는 주소 안내 뒤에 JSON 한 줄씩 기록한다. 추가 포트나 조회용 HTTP 경로는 열지 않는다.

- `summary`의 `connections`는 연결 작업 수다. `active`는 송신 버퍼를 보유한 응답까지 포함한 처리 슬롯 수다. `waiting`은 접수 슬롯 수에서 처리 슬롯 수를 뺀 순간 추정치다. `totals`는 시작 후 HTTP·gRPC 요청, 응답 결정, 오류, 취소, 포화 또는 종료 중 거부(`busy`), 기한 만료(`expired`), 연결 한도 초과(`connectionsRejected`), 관측 대기열 누락(`eventsDropped`)을 센다. 오류 수는 HTTP 400 이상 또는 0이 아닌 gRPC 상태를 포함한다.
- `request`는 프로세스 안에서 발급한 `id`, 프로토콜, 메서드, 경로 템플릿 또는 RPC 이름, 처리 결과, 상태와 경과 시간(`elapsedUs`)을 담는다. 경로를 찾기 전에 거부하면 `route`는 `null`이다. HTTP 메서드는 `GET`, `POST`, `OTHER`로 한정한다.
- 상태와 시간은 서버가 응답을 결정한 시점까지다. 단건 gRPC에서 HTTP 200이고 초기 오류 상태가 없으면 성공(`0`)으로 기록한다. 클라이언트가 최종 응답을 받았는지는 확인하지 않는다. 응답을 정하기 전에 처리 작업이 취소되면 상태는 `null`이고 `outcome`은 `cancelled`다.
- 요청 본문, 헤더, 쿼리, 경로 변수 값과 클라이언트가 보낸 요청 ID는 SDK 관측 이벤트에 넣지 않는다. 앱 코드가 직접 `print`한 값은 별도로 관리해야 한다.
- 출력 스레드가 느리면 최대 256건을 대기시킨다. 대기열이 가득 차면 새 이벤트를 버리고 누락 수를 늘린다. 종료할 때는 최대 250ms 동안 남은 출력을 기다린다. 로그가 막히면 마지막 집계도 유실될 수 있다.

## Linux x86-64로 교차 빌드

```sh
rustup target add x86_64-unknown-linux-musl
./tools/build-web-sdk --target x86_64-unknown-linux-musl
./paca build examples/catalog.paca --release --target x86_64-unknown-linux-musl -o target/catalog-linux
python3 -B tools/check_linux.py target/debug/paca --web
```

같은 소스 캐시가 있다면 SDK 명령에 `--offline`을 추가한다. 대상별 패키지는 `target/paca-web-sdk-x86_64-unknown-linux-musl`에 만든다. Rust 매크로는 빌드 기기에서 실행하고 앱에 링크하는 라이브러리는 대상에 맞춰 컴파일한다. 다른 호스트에서 SDK를 다시 사용할 때는 호스트와 대상, Rust 버전이 모두 같은지 확인한다. `PACA_WEB_SDK`를 직접 지정했다면 해당 경로가 우선한다.

[교차 빌드 검사](../../tools/check_linux.py)는 서로 다른 두 임시 경로에서 예제별로 릴리스 빌드를 실행한다. 바이트 일치 여부, ELF의 아키텍처, 동적 로더와 공유 라이브러리 요청 유무, 빌드 경로 노출 여부를 확인한다. 이 명령 자체는 생성한 Linux 앱을 실행하지 않는다.

## 검증

```sh
cargo test --frozen --manifest-path sdk/web/Cargo.toml --target-dir target/web-sdk --release
python3 -B tools/check_web.py target/debug/paca
python3 -B tools/check_web.py target/debug/paca --grpc --release
python3 -B tools/check_runtime.py target/debug/paca
python3 -B tools/check_observe.py target/debug/paca
```

[통신 시험](../../tools/check_web.py)은 새 서버에 임시 포트를 할당하고 HTTP 결과를 확인한 뒤 종료한다. `--grpc`는 생성된 `.proto`로 독립 Python 클라이언트를 만든다. 그 경우에만 검증 환경에 `grpcio`와 `grpcio-tools`가 필요하다. 프로덕션 앱에는 Python과 검증 도구를 함께 배포하지 않는다.

[자원과 종료 시험](../../tools/check_runtime.py)은 자체 에코 서버의 처리 슬롯 128개와 대기열 64개를 채운 뒤 초과 요청 거부, 연결 종료 후 복구, 본문 수신 제한과 정상 종료를 검사한다. `--grpc`에 필요한 패키지는 `grpcio`다. `--probe`로 [별도 클라이언트](../../tools/probe/main.go)를 지정하면 대기 중인 요청에 서버가 적용하는 기한도 확인한다. [검증 기록](../../docs/VERIFICATION.md)에 실행 명령과 한계가 있다.

[잠금 파일](Cargo.lock)과 [구성품 목록](COMPONENTS.csv)은 전체 SDK 빌드 그래프를 기록한다. 목록에는 대상 OS별 구성품, 컴파일 중 실행되는 빌드 스크립트와 절차 매크로가 포함된다. Python 3.11 이상에서 `python3 tools/sdk_manifest.py`로 재생성할 수 있다. 버전과 체크섬 기록만으로 개별 구성품의 안전성이나 재배포 조건이 입증되지는 않는다.

### 패키지에 들어가는 파일

`./tools/build-web-sdk`는 빌드 전에 Cargo의 패키지 이름·버전·출처·라이선스·빌드 스크립트·매크로와 `COMPONENTS.csv`의 내용을 대조한다. 각 체크섬은 고정된 Cargo.lock v4의 패키지 머리말과 대조한다. 새 잠금 파일의 형식이 바뀌면 묶기 전에 도구를 검토한다. 앱을 빌드할 때 사용하는 파일은 대상용 Rust 라이브러리와 빌드 기기용 매크로다.

`SDK.tsv`에는 웹 SDK 버전, 빌드 기기와 대상, Rust 버전, 전체 외부 패키지 수가 첫 줄에 들어간다. 이후 한 줄에 패키지 이름, 버전, 라이선스, 빌드 스크립트와 매크로 여부, 원본 패키지의 SHA-256, `deps`의 파일 이름을 탭으로 구분해 기록한다. 해당 묶음에 파일이 없으면 마지막 열은 `-`다.

macOS arm64에서 macOS용과 Linux x86-64 musl용을 준비했을 때 잠금 파일의 62개 중 각각 45개가 대상 라이브러리, 5개가 호스트 매크로였다. 나머지 12개는 해당 묶음의 `deps`에 파일이 없었다. 이 수치는 컴파일에 제공하는 파일 기준이다. 최종 실행 파일의 코드 구성이나 설치된 SDK의 무결성을 증명하지 않는다.

### 구성품 조회

`./paca inspect examples/catalog.paca --format json --components`를 실행하면 정상 소스의 조회 결과를 표준 출력에 JSON 객체 하나로 기록한다. `--components`를 생략하면 SDK의 숫자만 요약한다. `--target x86_64-unknown-linux-musl`을 지정하면 해당 대상을 조회한다. 빌드와 동일하게 `PACA_WEB_SDK` 경로를 우선 사용한다.

| `webSdk.status` | 의미 | 서비스 빌드 |
|---|---|---|
| `not-required` | 일반 프로그램이나 함수 파일 | SDK를 사용하지 않음 |
| `missing` | 주 라이브러리 또는 `deps` 디렉터리 없음 | SDK 준비 필요 |
| `unrecorded` | `SDK.tsv`가 없는 이전 묶음 | 기존 방식으로 빌드 시도. 구성품 조회에는 재생성 필요 |
| `invalid` | 목록 형식 오류, 중복, 라이브러리 파일 누락 또는 추가 | 빌드 중단 |
| `incompatible` | 확인 가능한 호스트나 빌드 대상이 다름 | 해당 기기와 대상에 맞게 재생성 |
| `packaged` | 목록과 라이브러리 파일 이름이 일치함 | 백엔드로 전달 |

조회는 SDK가 없어도 정상 소스에 대해 성공한다. 자동화에서 서비스 빌드 준비 상태를 확인할 때는 `webSdk.status`를 읽는다. `inspect`는 설치된 `rustc`를 호출하지 않는다. `webSdk.rustc`는 SDK를 만들 때 기록한 버전이다. 실제 컴파일러와 라이브러리의 호환성은 빌드로 확인한다. 버전·체크섬 정보는 SDK가 제공하는 기록이므로 신뢰할 수 있는 경로에서 준비해야 한다.

## 범위

루프백 개발용 평문 서버다. 인증·인가, TLS, 스트리밍, 운영 부하 검증과 모든 장애 상황에 대한 취소 보장은 남아 있다. 컴파일러는 웹 처리 경로의 재귀와 과도한 중첩 호출을 [정적 한도](../../docs/DEVELOPMENT_PLAN.md#개발판의-입력과-실행-한도)에 따라 거부한다. 시간 제한은 비동기 대기에서 적용된다. 이미 실행 중인 동기 함수의 연산을 강제로 중단하지 않는다. 외부 공개와 운영 배포에 사용하기 전 [개발 문서의 검증 기준](../../docs/DEVELOPMENT_PLAN.md)을 확인한다.
