# Paca

A simple, fast language for AI.

Paca는 사람이 읽고 AI가 작성하기 쉬운 웹 서비스용 프로그래밍 언어입니다. 하나의 함수로 REST와 gRPC 요청을 처리하고, 앱에 외부 패키지를 추가하지 않고도 네이티브 실행 파일 하나로 배포하는 것이 목표입니다.

**문법 초안 0.2** · [문법 가이드](syntax/README.md) · [예제](examples/) · [통합 개발 문서](docs/DEVELOPMENT_PLAN.md) · [실행 검증 기록](docs/VERIFICATION.md)

[첫 예제](examples/hello.paca)와 [재고 판단 예제](examples/decision.paca)를 네이티브 실행 파일로 빌드할 수 있습니다. [주문](examples/order.paca)과 [결제](examples/checkout.paca) 예제에서 레코드, 열거형, `Option`과 오류 처리도 실행할 수 있습니다. 서비스 선언은 타입을 검사하고 OpenAPI와 Protobuf 스키마를 생성할 수 있습니다. [상품 서비스](examples/catalog.paca)는 실행 파일 하나로 로컬 REST와 단건 gRPC 요청을 처리합니다.

```paca
func main() {
    print("Hello, Paca!")
}
```

## 빠른 시작

Git과 Python 3가 있으면 예제를 검사할 수 있습니다. [검사기](tools/check_syntax.py)는 Python 표준 라이브러리만 사용합니다.

```sh
git clone https://github.com/sendminder/paca.git
cd paca
python3 tools/check_syntax.py --style examples/*.paca
```

성공하면 출력 없이 종료 코드 `0`을 반환합니다. `--style`을 빼면 문법만 검사합니다.

## 컴파일러 개발판

[rust-toolchain.toml](rust-toolchain.toml)에 지정한 Rust 도구를 설치하면 외부 크레이트 없이 컴파일러를 빌드할 수 있습니다. 저장소 루트에서 실행합니다.

```sh
./paca check examples/hello.paca
./paca fmt --check examples/order.paca
./paca check examples/catalog.paca
./paca run examples/hello.paca
./paca run examples/decision.paca
./paca run examples/order.paca
./paca run examples/checkout.paca
./paca test examples/checkout.paca
./paca build examples/hello.paca --release -o target/hello
./target/hello
cargo test --frozen
```

`hello.paca`는 `Hello, Paca!`를 출력합니다. `decision.paca`는 재고 3개에 대해 주문 수량 2개와 4개를 검사해 `구매 가능`과 `재고 부족`을 한 줄씩 출력합니다. `./paca`는 저장소에서 Cargo를 호출하는 실행 스크립트입니다. 빌드에는 `rustc`와 시스템 링커가 필요하고, 생성된 프로그램은 같은 운영체제와 아키텍처에서 Rust 도구 없이 실행합니다.

`check --syntax-only`는 문법 초안 0.2 전체를 읽습니다. `check`는 타입과 지원 범위까지 확인하며 앱 실행 파일을 만들지 않습니다. `print(42)`는 `E0201`로 거부합니다. `--format json`으로 원본 UTF-8 바이트 위치와 기대 타입을 받을 수 있습니다.

`main`이 없는 함수 파일도 `check`로 검사할 수 있습니다. 일반 실행 파일의 진입점은 인자와 반환값이 없는 `func main()`입니다. 서비스는 `service` 선언을 진입점으로 사용합니다. `let`은 불변이고 `var`에만 재대입할 수 있습니다. 문자열은 `print`와 비교에서 읽고, 다른 변수에 대입하거나 함수 인자로 전달하면 소유권이 이동합니다.

## Paca 코드 읽기

### 실패가 발생하는 위치

[주문 예제](examples/order.paca)에서 `fails`는 함수가 반환할 수 있는 오류 타입을 표시합니다. `try`는 수량 검사에서 발생한 오류를 호출자에게 전달하고, `fail`은 이 함수에서 재고 부족을 알립니다.

```paca
func createOrder(quantity: i32, stock: i32) -> Order fails OrderError {
    let count = try checkQuantity(quantity)
    if (count > stock) {
        fail OrderError.OutOfStock
    }
    return Order(quantity: count)
}
```

`./paca run examples/order.paca`를 실행하면 세 가지 결과가 나옵니다.

```text
주문 가능
수량은 1개 이상이어야 합니다.
재고가 부족합니다.
```

`try`를 빼면 처리하지 않은 오류로 `E0301`이 발생합니다. `match`에서 오류 분기를 하나 빼면 `E0303`과 함께 빠진 경우를 알려 줍니다.

### 조건을 묶는 괄호

[결제 예제](examples/checkout.paca)에서는 항상 재고가 있어야 합니다. 방문 수령을 선택하면 배송 주소가 없어도 됩니다. 같은 식에 `and`와 `or`를 섞을 때는 괄호로 묶음을 지정합니다.

```paca
func canCheckout(inStock: bool, pickup: bool, hasAddress: bool) -> bool {
    return inStock and (pickup or hasAddress)
}
```

### Paca로 테스트 작성하기

테스트 함수 이름은 `test`와 대문자로 시작하는 설명을 붙여 씁니다. 인자 없이 `bool`을 반환합니다. 아래 코드는 [결제 예제](examples/checkout.paca)에서 주소가 있어도 재고가 없으면 결제할 수 없는지 확인합니다.

```paca
func testAddressNeedsStock() -> bool {
    return not canCheckout(false, false, true)
}
```

`./paca test examples/checkout.paca`는 `main` 호출을 건너뛰고 테스트 세 개를 선언 순서대로 실행합니다. 하나라도 `false`를 반환하면 나머지 테스트까지 실행하고 종료 코드 `1`을 반환합니다. 테스트가 없거나 선언이 잘못되면 `E0209`로 거부합니다.

### 한 함수에 REST와 gRPC 연결하기

[상품 조회 예제](examples/catalog.paca)의 서비스 선언입니다. 두 요청은 `getItem`을 호출합니다. 상품이 없으면 같은 `Missing` 오류를 HTTP에서는 `404`로, gRPC에서는 `NOT_FOUND`로 변환하도록 선언합니다.

```paca
service Catalog {
    http GET "/v1/items/{id}" calls getItem
    grpc GetItem calls getItem

    on ItemError.InvalidId http 400 grpc INVALID_ARGUMENT
    on ItemError.Missing http 404 grpc NOT_FOUND
}
```

개발용 서버는 `127.0.0.1`에서만 수신합니다. 웹 SDK를 한 번 준비한 뒤 서버를 빌드하고 실행합니다.

```sh
./tools/build-web-sdk
./paca build examples/catalog.paca --release -o target/catalog
./target/catalog
```

다른 터미널에서 `curl -i http://127.0.0.1:8080/v1/items/7`을 실행하면 `200`과 `{"id":7,"name":"pen"}`을 받습니다. 같은 프로세스가 `127.0.0.1:9090`의 `catalog.v1.Catalog/GetItem`도 처리합니다. 포트는 `PACA_HTTP_PORT`와 `PACA_GRPC_PORT`로 바꿀 수 있습니다. 종료는 `Ctrl+C`입니다.

**의존성 범위** — 컴파일러는 Rust 표준 라이브러리만 사용합니다. 서비스 앱은 패키지를 선택하거나 설치하지 않습니다. [웹 SDK](sdk/web/README.md)를 처음 만들 때 Python 3와 네트워크가 필요합니다. [잠금 파일](sdk/web/Cargo.lock)의 외부 패키지 62개는 빌드 도구와 다른 플랫폼용 항목을 포함합니다. [구성품 목록](sdk/web/COMPONENTS.csv)에서 버전과 라이선스를 확인할 수 있습니다. SDK 준비 후에는 앱 빌드에 다운로드가 필요 없습니다.

서비스 계약을 검사하고 OpenAPI 3.1.1 문서와 `.proto`를 생성합니다. `-o`를 생략하면 표준 출력으로 내보냅니다.

```sh
./paca check examples/catalog.paca
./paca schema openapi examples/catalog.paca -o target/openapi.json
./paca schema proto examples/catalog.paca -o target/catalog.proto
python3 -B tools/check_schemas.py target/debug/paca
```

`tools/check_schemas.py`에 `--external`을 붙이면 설치된 `protoc`와 `openapi-spec-validator`로 독립 검증을 추가합니다. 이 두 도구는 스키마 생성에 필요하지 않습니다.

필드 번호 중복, 경로 변수 누락, 잘못된 처리 함수와 오류 응답 누락을 빌드 전에 검사합니다. `GET`은 모든 요청 필드를 경로에서, `POST`는 JSON 본문에서 받도록 선언합니다. 현재 `message`에는 `bool`, `i32`, `i64`, `string`, `bytes` 필드를 쓸 수 있습니다.

[에코 예제](examples/echo.paca)는 같은 메시지를 JSON과 Protobuf로 주고받습니다. 상품 서버를 종료한 뒤 `./paca run examples/echo.paca`로 실행하고 다른 터미널에서 다음 요청을 보냅니다.

```sh
curl -i http://127.0.0.1:8080/v1/echo \
  -H 'Content-Type: application/json' \
  -d '{"text":"파카","sequence":"9223372036854775807","active":false,"data":"AP8B"}'
```

`sequence`는 정밀도 손실을 피하는 십진 문자열이고 `data`는 Base64 문자열입니다. 본문이나 단건 메시지가 1 MiB를 초과하면 HTTP는 `413`, gRPC는 `RESOURCE_EXHAUSTED`를 반환합니다.

## 배포 전 계약 비교

`./paca compat previous.paca current.paca --format json`은 이전에 배포한 소스와 새 소스의 공개 계약을 비교합니다. 두 파일을 검사한 뒤 필드 번호 재사용, 타입 변경, 경로·RPC 삭제와 오류 상태 변경을 찾습니다. 기존 HTTP 메시지에 필수 필드를 추가해도 실패합니다. 함수 내부 동작이나 여러 배포본에 걸친 번호 사용 이력은 비교하지 않습니다. 호환되면 출력 없이 종료 코드 `0`을 반환합니다.

## 코드 정리

`./paca fmt --check examples/order.paca`는 파일을 바꾸지 않고 확인합니다. 정리가 필요하면 `S0102`와 종료 코드 `1`을 반환합니다. `./paca fmt examples/order.paca`는 문법이 맞는 파일의 들여쓰기, 공백과 줄바꿈을 정리합니다. 명시한 괄호와 주석을 유지하고, 토큰이 달라지면 원본을 교체하지 않습니다.

## 오류 확인과 자동화

예를 들어 `demo.paca` 첫 줄에 `func main() { if true { print("OK") } }`를 쓰면 검사기가 빠진 괄호의 위치를 알려 줍니다.

```text
demo.paca:1:18 E0101 if 뒤의 조건을 소괄호로 감싸세요.
```

`if (true)`로 고치면 문법 검사를 통과합니다. 에디터나 AI 도구에서는 `--format json`으로 파일별 첫 진단을 표준 오류에서 읽을 수 있습니다. `line`과 `column`은 1부터 시작하고, `start`와 `end`는 0부터 세는 UTF-8 바이트 범위입니다. 끝 위치는 포함하지 않습니다.

```sh
python3 tools/check_syntax.py --format json examples/catalog.paca
python3 -B -m unittest discover -s tests
```

검사 실패는 종료 코드 `1`, 파일이나 명령 인자 오류는 `2`입니다. 테스트는 문서에 실린 코드와 예제 파일, 괄호 규칙, 오류 위치를 함께 확인합니다.

## 개발 현황

| 단계 | 목표와 관련 문서 |
|---|---|
| 문법 · M0 | [문법 정의](syntax/paca.ebnf), [문법 가이드](syntax/README.md), [회귀 테스트](tests/test_syntax.py) |
| 진행 중 · M1 | [첫 컴파일러](docs/DEVELOPMENT_PLAN.md#3-첫-컴파일러)로 [hello.paca](examples/hello.paca)를 네이티브 실행 파일로 빌드 |
| 진행 중 · M2–M3 | [타입과 오류 처리](docs/DEVELOPMENT_PLAN.md#4-언어-규칙), [소유권과 동시성](docs/DEVELOPMENT_PLAN.md#6-메모리와-동시성) 검사 |
| 로컬 실행 · M4–M5 | [REST와 gRPC](docs/DEVELOPMENT_PLAN.md#7-rest와-grpc) 서비스 실행과 클라이언트 호환성 검증 |
| M6–M7 | [운영과 보안](docs/DEVELOPMENT_PLAN.md#8-운영과-보안) 검증, [Go 성능 비교와 AI 코드 작성 평가](docs/DEVELOPMENT_PLAN.md#9-검증과-벤치마크) |

[통합 개발 문서](docs/DEVELOPMENT_PLAN.md)에서 [의존성의 범위](docs/DEVELOPMENT_PLAN.md#2-의존성과-배포)와 [단계별 완료 조건](docs/DEVELOPMENT_PLAN.md#10-개발-순서)을 확인할 수 있습니다.
