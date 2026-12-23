# Paca

Paca는 사람이 읽고 AI가 쓰기 쉬운 웹 서비스용 컴파일 언어입니다. 같은 함수를 REST와 단건 gRPC에 연결하고 하나의 네이티브 실행 파일로 빌드합니다.

**문법 초안 0.4** · [개발 현황과 다음 작업](docs/STATUS.md) · [문법 가이드](syntax/README.md) · [예제](examples/) · [통합 개발 문서](docs/DEVELOPMENT_PLAN.md) · [실행 검증 기록](docs/VERIFICATION.md)

현재 macOS arm64와 에뮬레이션한 Linux x86-64에서 실행을 확인한 개발판입니다. 컴파일러는 Rust 표준 라이브러리만 사용합니다. 웹 서비스는 별도로 준비한 [웹 SDK](sdk/web/README.md)를 사용하며, 앱에 외부 패키지를 추가할 필요가 없습니다. 서버는 루프백에서만 실행됩니다.

```paca
func main() {
    print("Hello, Paca!")
}
```

## 빠른 시작

Git, [고정 버전의 Rust 도구](rust-toolchain.toml)와 시스템 링커가 필요합니다. `./paca`는 Cargo로 저장소의 컴파일러를 실행합니다.

```sh
git clone https://github.com/sendminder/paca.git
cd paca
./paca run examples/hello.paca
```

`Hello, Paca!`가 출력되면 새 프로그램을 만들어 테스트하고 실행 파일을 빌드합니다.

```sh
./paca new demo
./paca check demo/main.paca
./paca test demo/main.paca
./paca build demo/main.paca --release -o target/demo
./target/demo
```

`new demo`는 새 폴더에 `main.paca`를 만듭니다. `new demo.paca`는 파일 하나를 만듭니다. 기존 파일과 디렉터리는 덮어쓰지 않습니다. 빌드한 프로그램은 같은 대상 환경에서 Rust 도구 없이 실행할 수 있습니다.

| 직접 해 볼 작업 | 명령 |
|---|---|
| [재고와 주문 수량 비교](examples/decision.paca) | `./paca run examples/decision.paca` |
| [실패 전파와 오류별 분기](examples/order.paca) | `./paca run examples/order.paca` |
| [조건식과 선택 값 테스트](examples/checkout.paca) | `./paca test examples/checkout.paca` |
| [상품 이름을 수정하고 재고 유지](examples/borrow.paca) | `./paca test examples/borrow.paca` |
| [정수 계산과 범위 초과 처리](examples/arithmetic.paca) | `./paca test examples/arithmetic.paca` |
| [재고 증감과 오류 응답](examples/stock.paca) | `./paca test examples/stock.paca` |
| [앱과 SDK 구성품, 수신 주소 확인](sdk/web/README.md#구성품-조회) | `./paca inspect examples/stock.paca` |
| [서비스 계약 검사](examples/catalog.paca) | `./paca check examples/catalog.paca` |
| [POST 요청과 단건 gRPC](examples/echo.paca) | 웹 SDK 준비 후 `./paca run examples/echo.paca` |

일반 프로그램의 진입점은 `func main()`입니다. `main`이 없는 함수 파일도 검사하고 테스트할 수 있습니다. `let`은 불변이고 `var`에만 재대입할 수 있습니다. 문자열은 `print`와 비교에서 읽고, 다른 변수에 대입하거나 함수에 값으로 넘기면 소유권이 이동합니다. 같은 값을 계속 사용할 때는 호출 동안 대여할 수 있습니다.

### Linux x86-64 실행 파일 만들기

```sh
rustup target add x86_64-unknown-linux-musl
./paca build examples/hello.paca --target x86_64-unknown-linux-musl --release -o target/hello-linux
```

결과는 Linux x86-64에서 실행하는 정적 PIE 파일입니다. 웹 서비스에는 [같은 대상의 웹 SDK](sdk/web/README.md#linux-x86-64로-교차-빌드)가 필요합니다. `run`과 `test`는 현재 기기에서 실행합니다. [검증 기록](docs/VERIFICATION.md)에서 Linux 가상 머신의 시험 범위를 확인할 수 있습니다.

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

### 범위를 넘을 수 있는 계산

[재고 예제](examples/arithmetic.paca)에서 `checkedSub(stock, quantity)`는 뺄셈 결과를 `Some(remaining)`으로 반환합니다. 결과가 정수 범위를 벗어나면 `None`입니다. 재고가 음수인 경우와 계산 자체가 불가능한 경우를 구분할 수 있습니다.

```paca
func canReserve(stock: i32, quantity: i32) -> bool {
    if (quantity < 1) {
        return false
    }
    match (checkedSub(stock, quantity)) {
        case Some(remaining) {
            return remaining >= 0
        }
        case None {
            return false
        }
    }
}
```

덧셈, 뺄셈, 곱셈, 나눗셈, 나머지와 부호 변경에는 [같은 규칙](syntax/README.md#정수-계산)을 적용합니다. 예를 들어 `checkedDiv(9, 0)`은 디버그와 릴리스에서 모두 `None`입니다.

### 호출이 끝나면 다시 쓰는 값

[대여 예제](examples/borrow.paca)에서 `&`는 읽기, `&var`는 수정을 허용합니다. 함수 선언과 호출에 같은 표기를 씁니다. 수정 대여 중에는 다른 인자가 같은 값에 접근할 수 없습니다.

```paca
func rename(name: &var string, next: string) {
    name = next
}

func main() {
    var name = "pen"
    rename(&var name, "pencil")
    print(name)
}
```

호출이 끝나면 원래 변수를 다시 쓸 수 있습니다. 실행하면 `pencil`을 출력합니다. [문법 가이드](syntax/README.md#값을-넘길-때-선택하는-세-가지-방식)에 읽기 대여, 값 전달과 필드의 규칙이 있습니다.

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

`service` 선언이 서버의 진입점입니다. `./paca new welcome --service`로 시작하면 `GET /hello/{name}`과 `greeting.v1.Welcome/Greet`를 제공하는 [서비스 템플릿](compiler/templates/service.paca)이 생성됩니다. `./paca test welcome/main.paca`는 포트를 열지 않고 처리 함수를 검사합니다.

아래 명령은 [상품 예제](examples/catalog.paca)를 실행합니다. 웹 SDK를 한 번 준비한 뒤 서버를 빌드하고 실행합니다.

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

### 재고가 바뀌면 몇 개 남을까

[재고 미리보기](examples/stock.paca)는 입력한 재고와 증감량으로 결과만 계산합니다. 재고를 저장하거나 변경하지 않습니다. `./paca test examples/stock.paca`로 서버를 띄우기 전에 처리 함수를 시험할 수 있습니다. 웹 SDK를 준비하고 다른 예제 서버를 종료한 뒤 `./paca run examples/stock.paca`를 실행합니다.

```sh
curl -i http://127.0.0.1:8080/v1/stock/preview \
  -H 'Content-Type: application/json' \
  -d '{"current":7,"delta":-2}'
```

단건 gRPC `stock.v1.Inventory/PreviewStock`도 같은 `previewStock`을 호출합니다.

| 현재 재고 | 증감량 | 결과 | HTTP | gRPC |
|---:|---:|---|---|---|
| 7 | -2 | `{"remaining":5}` | 200 | `OK` |
| -1 | 1 | `InvalidStock` | 400 | `INVALID_ARGUMENT` |
| 7 | -8 | `InsufficientStock` | 409 | `FAILED_PRECONDITION` |
| 2147483647 | 1 | `Overflow` | 422 | `OUT_OF_RANGE` |

HTTP 본문에서 `current`나 `delta`가 빠지거나 `i32` 범위를 넘으면 처리 함수를 호출하기 전에 `400 InvalidRequest`를 반환합니다. gRPC의 proto3 스칼라 필드는 생략하면 기본값 0으로 처리합니다.

### 서버 상태 확인

`PACA_OBSERVE=summary ./paca run examples/stock.paca`로 실행하면 5초마다 활성 요청, 대기, 취소와 오류 건수를 표준 오류에 JSON으로 출력합니다. 개별 요청의 상태와 경과 시간은 `PACA_OBSERVE=requests`로 확인합니다. 기본값은 꺼짐입니다. [관측 항목과 한계](sdk/web/README.md#요청-처리-상태-확인)에서 출력 예산과 개인정보 처리 범위를 확인할 수 있습니다.

## 빌드 전에 의존성과 수신 주소 확인

`inspect`는 소스를 검사한 뒤 실행 대상, 패키지, 서비스 경로와 함수 선언을 보여줍니다. 앱을 실행하거나 포트를 열지 않습니다.

```sh
./paca inspect examples/stock.paca
./paca inspect examples/stock.paca --components --format json
./paca inspect examples/stock.paca --target x86_64-unknown-linux-musl
```

`appPackages`는 앱이 선택한 외부 패키지입니다. 현재는 빈 배열입니다. `webSdk`에는 [SDK 상태](sdk/web/README.md#구성품-조회)와 잠금 파일에 기록된 패키지 수, 대상용 라이브러리와 빌드 기기용 매크로 수가 따로 나옵니다. `--components`로 개별 버전과 라이선스를 볼 수 있습니다. SDK가 없어도 경로와 함수 선언을 조회할 수 있습니다.

`permissions.listeners`는 서비스 선언에서 예상한 루프백 주소와 기본 포트를 보여줍니다. 실제 환경 변수의 값은 읽지 않습니다. 현재 `permissions.enforced`는 `false`이며, 운영체제 권한 통제와 실행 파일 검증은 별도로 필요합니다.

## 배포 전 계약 비교

`./paca compat previous.paca current.paca --format json`은 이전에 배포한 소스와 새 소스의 공개 계약을 비교합니다. 두 파일을 검사한 뒤 필드 번호 재사용, 타입 변경, 경로·RPC 삭제와 오류 상태 변경을 찾습니다. 기존 HTTP 메시지에 필수 필드를 추가해도 실패합니다. 함수 내부 동작이나 여러 배포본에 걸친 번호 사용 이력은 비교하지 않습니다. 호환되면 출력 없이 종료 코드 `0`을 반환합니다.

## 코드 정리

`./paca fmt --check examples/order.paca`는 파일을 바꾸지 않고 확인합니다. 정리가 필요하면 `S0102`와 종료 코드 `1`을 반환합니다. `./paca fmt examples/order.paca`는 문법이 맞는 파일의 들여쓰기, 공백과 줄바꿈을 정리합니다. 명시한 괄호와 주석을 유지하고, 토큰이 달라지면 원본을 교체하지 않습니다.

## 오류 확인과 자동화

`check --syntax-only`는 문법만 검사합니다. 일반 `check`는 타입과 소유권, 서비스 계약도 검사합니다. 예를 들어 `print(42)`는 `string` 대신 `i64`를 전달해서 `E0201`을 반환합니다. `--format json`을 추가하면 표준 오류에 진단 한 개를 출력합니다. `start`와 `end`는 0부터 세는 원본 UTF-8 바이트 위치이며 끝 위치는 제외합니다.

```sh
./paca check examples/catalog.paca --format json
cargo test --frozen
python3 -B tools/check_syntax.py --style examples/*.paca
python3 -B -m unittest discover -s tests
```

[Python 문법 검사기](tools/check_syntax.py)는 Python 3 표준 라이브러리만 사용합니다. Rust 도구가 없어도 문법과 선택적인 괄호 스타일을 검사할 수 있습니다. 검사 실패는 종료 코드 `1`, 파일이나 명령 인자 오류는 `2`입니다.

[코드 수정 과제](benchmarks/edits/README.md)에는 주문 상한 추가, 결제 조건의 괄호 수정, HTTP 경로 변경 문제가 있습니다. `python3 -B benchmarks/edits/grade.py verify target/debug/paca`로 기준 답안과 오답을 대조할 수 있습니다. 채점기는 문법·타입·계약·실행 결과를 나눠서 기록합니다.

## 개발 현황

[현황 문서](docs/STATUS.md)에서 검증한 범위, 아직 남은 일과 다음 작업의 우선순위를 확인할 수 있습니다.

| 단계 | 목표와 관련 문서 |
|---|---|
| 문법 · M0 | [문법 정의](syntax/paca.ebnf), [문법 가이드](syntax/README.md), [회귀 테스트](tests/test_syntax.py) |
| 검증 완료 · M1 | [첫 컴파일러](docs/DEVELOPMENT_PLAN.md#3-첫-컴파일러)로 macOS arm64와 Linux x86-64 가상 머신에서 [오프라인 빌드와 독립 실행](docs/VERIFICATION.md) |
| 진행 중 · M2–M3 | [타입과 오류 처리](docs/DEVELOPMENT_PLAN.md#4-언어-규칙), [소유권과 동시성](docs/DEVELOPMENT_PLAN.md#6-메모리와-동시성) 검사 |
| 로컬 실행 · M4–M5 | [REST와 gRPC](docs/DEVELOPMENT_PLAN.md#7-rest와-grpc) 서비스 실행과 클라이언트 호환성 검증 |
| 진행 중 · M6–M7 | [운영과 보안](docs/DEVELOPMENT_PLAN.md#8-운영과-보안) 검증, [Go 성능 비교와 AI 코드 작성 평가](docs/DEVELOPMENT_PLAN.md#9-검증과-벤치마크), [로컬 HTTP 예비 측정](benchmarks/http/results/README.md) |

[통합 개발 문서](docs/DEVELOPMENT_PLAN.md)에서 [의존성의 범위](docs/DEVELOPMENT_PLAN.md#2-의존성과-배포)와 [단계별 완료 조건](docs/DEVELOPMENT_PLAN.md#10-개발-순서)을 확인할 수 있습니다.
