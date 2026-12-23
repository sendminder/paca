# Paca 문법 요약

**초안 0.4** · [기계 판독용 문법](paca.ebnf) · [전체 설계](../docs/DEVELOPMENT_PLAN.md#4-언어-규칙) · [예제 모음](../examples)

## 함수 하나를 쓰는 순서

1. `func` 다음에 함수 이름을 쓰고 괄호 안에 `이름: 타입` 순으로 인자를 적는다. 인자가 없어도 `()`를 붙인다.
2. 반환값이 있으면 `-> 타입`을 쓴다. 실패할 수 있으면 그 뒤에 `fails 오류타입`을 덧붙인다.
3. `let`으로 값을 정한다. 나중에 재대입할 지역 값만 `var`로 선언한다.
4. `if (조건)`에서 실패 조건을 먼저 처리한다. 정상 경로는 `return 값`으로 끝낸다.

```paca
enum InputError {
    InvalidId
}

func checkId(id: i32) -> i32 fails InputError {
    if (id < 1) {
        fail InputError.InvalidId
    }
    return id
}
```

호출자가 같은 오류를 전달할 때는 `let id = try checkId(rawId)`로 쓴다. `try`는 대입·초기화의 오른쪽 또는 `return` 바로 뒤에 두고 호출 하나에 적용한다. 호출을 더 큰 식 안에 숨기지 않는다. 오류를 직접 처리할 때는 [주문 예제](../examples/order.paca)처럼 `match (호출)`에서 `case Ok(value)`와 오류별 `case Err(ErrorType.Variant)`를 모두 작성한다.

## 정수 계산

음수는 `-7`처럼 쓴다. 변수의 부호를 바꾸려면 `checkedNeg(n)`을 호출한다. 다음 내장 함수는 `i32`를 받아 `Option<i32>`를, `i64`를 받아 `Option<i64>`를 반환한다.

| 계산 | 예시 | 결과 |
|---|---|---|
| 합 | `checkedAdd(7, -2)` | `Some(5)` |
| 차 | `checkedSub(1, 8)` | `Some(-7)` |
| 곱 | `checkedMul(-3, 2)` | `Some(-6)` |
| 몫 | `checkedDiv(-7, 3)` | `Some(-2)` |
| 나머지 | `checkedRem(-7, 3)` | `Some(-1)` |
| 부호 변경 | `checkedNeg(-7)` | `Some(7)` |

- 리터럴은 명시한 결과 타입이나 다른 인자의 정수 타입을 따른다. `let a: Option<i32> = checkedAdd(2147483647, 1)`의 결과는 `None`이다. 타입을 생략하면 두 리터럴이 `i64`라서 `Some(2147483648)`이 된다. 이미 타입이 정해진 변수끼리는 정수 폭이 같아야 한다.
- 이 범위를 벗어나는 리터럴은 컴파일할 때 `E0202`로 거부한다. 실행 중 계산이 범위를 벗어나거나 0으로 나누면 `None`이 된다. 정수 최솟값과 `-1`로 몫 또는 나머지를 구할 때도 `None`이다.
- 몫은 0을 향해 소수점을 버린다. 0이 아닌 나머지는 나누어지는 수와 부호가 같다. 인자는 왼쪽에서 오른쪽으로 한 번씩 평가한다.
- 결과를 [재고 예제](../examples/arithmetic.paca)처럼 `match`로 분기하거나 `Option`으로 전달한다. 결과를 버리는 호출, `try`, `a + b` 같은 중위 산술 표기는 허용하지 않는다. 위 여섯 함수 이름으로 직접 함수를 선언할 수 없다.

## 값을 넘길 때 선택하는 세 가지 방식

소유권이 필요한 함수에는 값을 넘기고, 원본을 잠시 읽거나 수정할 함수에는 호출 동안만 대여한다. 함수 선언과 호출을 함께 읽으면 원본을 계속 쓸 수 있는지 알 수 있다.

| 목적 | 인자 선언 | 호출 | 호출 후 |
|---|---|---|---|
| 문자열을 함수로 이동 | `name: string` | `save(name)` | `name`을 다시 읽으면 `E0401` |
| 원본 읽기 | `name: &string` | `show(&name)` | 같은 원본을 계속 사용 |
| 원본 수정 | `name: &var string` | `rename(&var name, "pen")` | 변경된 원본을 사용 |

```paca
func sameName(left: &string, right: &string) -> bool {
    return left == right
}

func testSharedReads() -> bool {
    let name = "pen"
    return sameName(&name, &name) and name == "pen"
}
```

- `&`는 여러 인자에 같은 값을 전달할 수 있다. `&var`에는 `var` 지역 변수, 수정 대여로 받은 인자 또는 그 필드만 쓴다. 수정 대여 하나가 살아 있으면 같은 값에 대한 다른 읽기와 수정을 거부한다.
- `rename(&var item.name, "pencil")`처럼 필드를 대여할 수 있다. 한 호출에서 같은 레코드의 서로 다른 필드도 같은 원본으로 취급한다. 두 문자열 필드 `name`과 `category`를 가진 레코드에서 `rename(&var item.name, item.category)`는 `E0402`다.
- 대여하는 대상은 변수나 필드다. 대여를 변수, 레코드 또는 반환 타입에 저장할 수 없다. 원본에서 가져온 `i32`처럼 복사되는 값을 반환할 수 있다. 빌린 문자열의 소유권을 가져오려 하면 `E0404`다.
- `&var`에서 `var`는 기존 키워드다. `&`와 `var`를 붙여 쓴다. 대여 방식을 빠뜨리거나 잘못 쓰면 `E0405`다. `print(name)`과 비교식은 기존처럼 원본을 읽는다.
- 서비스 처리 함수는 요청 메시지를 값으로 받는다. 처리 함수 안에서 다른 함수에 요청을 대여할 수 있다. [실행 가능한 예제](../examples/borrow.paca)를 `./paca test examples/borrow.paca`로 확인한다.

## 소괄호는 언제 쓸까

| 목적 | 권장 표기 | 피할 표기와 이유 |
|---|---|---|
| 함수 호출 | `refresh()` | `refresh`는 이름만 가리킨다. |
| 조건 | `if (count > stock)` | `if count > stock`은 조건 괄호가 빠졌다. |
| 값 분해 | `match (getItem(request))` | 바깥은 분기 대상이고 안쪽은 호출 인자다. 둘 다 필요하다. |
| 값 생성 | `Item(id: 7, name: "pen")` | `Item(7, "pen")`은 필드 이름이 없다. |
| 논리식 | `a and (b or c)` 또는 `(a and b) or c` | `a and b or c`는 묶음이 모호해 거부한다. 두 괄호 배치는 의미가 다르다. |
| 단순 값 | `return value` | `return (value)`는 허용하지만 괄호를 생략하는 편이 읽기 쉽다. |

```paca
func canCheckout(inStock: bool, pickup: bool, hasAddress: bool) -> bool {
    return inStock and (pickup or hasAddress)
}
```

`and`와 `or`는 같은 종류끼리만 괄호 없이 이어 쓴다. `if (a and b or c)`에서 바깥 괄호는 조건의 경계만 표시한다. 안쪽에서 어느 두 항을 먼저 판단하는지 `if (a and (b or c))`처럼 밝혀야 한다. `not`으로 비교를 뒤집을 때는 `not (a == b)`로 쓴다.

긴 조건은 아래처럼 소괄호 안에서 줄을 바꾼다. 바깥은 `if`가 검사할 조건이고 안쪽은 방문 수령 또는 주소 확인이다.

```paca
func checkoutMessage(inStock: bool, pickup: bool, hasAddress: bool) -> string {
    if (
        inStock and
        (pickup or hasAddress)
    ) {
        return "결제 가능"
    }
    return "재고와 수령 방법을 확인하세요."
}
```

## 헷갈리기 쉬운 경계

- **일반 값과 실패** — 선택 값은 `Option<T>`이고 `Some(value)`와 `None`으로 나눈다. 실패하는 함수는 `fails`로 선언한다. 오류를 빈 값으로 몰래 바꾸지 않는다.
- **같은 값의 분기** — 한 `match` 안에서는 `Ok`와 `Err`, `Some`과 `None`, 열거형의 항목 중 한 종류만 쓴다. 예를 들어 `case Ok(_)` 다음에는 `case Err(OrderError.OutOfStock)`를 쓴다. `case OrderError.OutOfStock`은 오류 열거형 자체를 검사할 때 쓴다.
- **함수와 데이터** — 일반 함수는 위치 인자를 받고 `record`와 `message`는 필드 이름으로 생성한다. `case Ok(_)`의 밑줄은 성공 값을 쓰지 않는다는 뜻이다.
- **서비스와 처리 함수** — [상품 예제](../examples/catalog.paca)의 `http GET "/v1/items/{id}" calls getItem`과 `grpc GetItem calls getItem`은 같은 함수를 가리킨다. `on ItemError.Missing http 404 grpc NOT_FOUND`는 오류 하나에 대한 외부 응답이다. `tag 1`은 필드 번호다.
- **구문과 의미** — `print(42)`는 구문상 호출이다. `paca check`는 문자열만 받는 `print`의 타입 오류, 처리하지 않은 실패와 불완전한 `match`를 검사한다. `--syntax-only`를 지정하면 문법만 검사한다.

## 문법표를 읽는 법

[paca.ebnf](paca.ebnf)의 시작 규칙은 `file`이다. 따옴표는 실제 토큰, `[ ]`는 생략 가능, `{ }`는 0회 이상 반복, `( )`는 문법의 묶음이다. 따옴표 안의 `"("`와 `")"`는 소스에 쓰는 실제 괄호다. 각 규칙 끝의 세미콜론은 EBNF에서만 사용한다.

| 토큰 | 입력 규칙 |
|---|---|
| `NAME` | 영문 소문자로 시작하고 이후 영문자와 숫자를 허용한다. 권장 표기는 `lowerCamelCase`다. |
| `TYPE` | 영문 대문자로 시작하고 이후 영문자, 숫자, 밑줄을 허용한다. 보통 `UpperCamelCase`를 쓰고 gRPC 상태에는 `NOT_FOUND` 같은 원래 이름을 보존한다. |
| `INT` | 십진 숫자 한 개 이상이다. 식의 정수 리터럴 앞에만 `-`를 붙일 수 있다. 필드 번호와 HTTP 상태는 부호를 받지 않는다. |
| `STRING` | UTF-8 큰따옴표 문자열이다. `\"`, `\\`, `\n`, `\r`, `\t`만 이스케이프로 허용한다. |
| `NL` | 문장과 선언을 구분한다. LF와 CRLF를 허용한다. 소괄호 안, `{` 바로 뒤, `}` 바로 앞, 파일 양 끝의 줄바꿈을 무시하고 연속된 빈 줄은 합친다. |

따옴표로 정의한 단어는 예약어다. `//` 주석은 문자열 밖에서만 줄 끝까지 이어진다. `} else {`는 같은 줄에 쓴다. 블록에는 문장이 하나 이상 필요하다. 들여쓰기는 공백 4칸을 권장한다. 인자 사이에만 쉼표를 두고 마지막 인자 뒤에는 붙이지 않는다.

## 검사하기

프로젝트 루트에서 실행한다. 별도 패키지 설치가 필요 없다.

```sh
python3 tools/check_syntax.py examples/*.paca
python3 tools/check_syntax.py --style examples/*.paca
python3 tools/check_syntax.py --format json examples/catalog.paca
python3 -B -m unittest discover -s tests
```

Rust 컴파일러의 `./paca check --syntax-only examples/catalog.paca`로 같은 문법을 검사할 수 있다. `cargo build --frozen` 후 `python3 -B tools/compare_parsers.py target/debug/paca`를 실행하면 두 파서의 판정을 비교한다. 원본과 CRLF 변형을 확인하고 토큰을 하나씩 지우거나 짝이 맞는 괄호를 한 쌍씩 지운 입력도 검사한다. Rust 파서는 파일 크기, 토큰 수와 중첩 깊이에 제한을 둔다.

Python 검사기는 EBNF로부터 다음 토큰을 보고 규칙을 고르는 표를 만든다. 같은 자리에서 규칙 두 개가 경쟁하면 검사를 중단한다. 정상 파일은 출력 없이 0, 문법 또는 선택한 스타일 검사 실패는 1, 파일이나 인자 오류는 2로 끝난다.

`--style`은 `if ((ready))`처럼 한 쌍이 다른 쌍을 그대로 감싸거나 `return (value)`처럼 한 줄의 반환값·대입값 전체를 감싸는 경우 `S0101`을 표시한다. 여러 줄에 걸친 값, 논리식의 부분 묶음, `match (find(id))`의 두 쌍은 유지한다. 원본 파일을 바꾸지 않는다.

`./paca fmt --check examples/checkout.paca`로 컴파일러의 공백 규칙을 검사하고 `./paca fmt examples/checkout.paca`로 적용한다. 들여쓰기는 4칸, 줄바꿈은 LF이며 선언을 빈 줄로 구분한다. 문자열과 괄호는 보존한다. 괄호에 대한 스타일 조언은 Python 검사기의 `--style`에서 별도로 받는다.

일반 출력은 파일과 줄·열을 보여 준다. JSON 모드는 표준 오류에 파일별 첫 진단을 한 줄로 출력한다. `line`과 `column`은 1부터 세고, 열은 유니코드 코드 포인트 기준이다. `start`와 `end`는 0부터 세는 UTF-8 바이트 범위로 끝 위치는 제외한다. `expectedTokens`는 문법상 가능한 다음 토큰의 후보다.
