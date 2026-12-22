# Paca

A simple, fast language for AI.

사람이 읽고 AI가 작성하기 쉬운 네이티브 웹 서비스 언어를 설계하고 있습니다. 목표는 앱에 외부 패키지를 추가하지 않고 REST와 gRPC 서비스를 하나의 실행 파일로 배포하는 것입니다.

**문법 초안 0.2** · [문법 요약](syntax/README.md) · [통합 개발 문서](DEVELOPMENT_PLAN.md)

```paca
func main() {
    print("Hello, Paca!")
}
```

## 코드를 읽는 법

[주문 예제](examples/order.paca)의 한 함수입니다. 수량 검사가 실패하면 그 오류를 전달합니다. 재고가 부족하면 함수가 직접 실패하고, 두 검사를 통과하면 주문을 돌려줍니다.

```paca
func createOrder(quantity: i32, stock: i32) -> Order fails OrderError {
    let count = try checkQuantity(quantity)
    if (count > stock) {
        fail OrderError.OutOfStock
    }
    return Order(quantity: count)
}
```

- `fails`는 가능한 오류 타입을, `try`는 오류를 전달하는 호출을, `fail`은 실패로 끝나는 지점을 표시합니다.
- 함수는 `name(…)`, 조건은 `if (…)`, 경우를 나누는 코드는 `match (…)`로 씁니다. [여러 조건이 섞인 예제](examples/checkout.paca)에서는 괄호로 판단 순서를 드러냅니다.
- [상품 조회 서비스](examples/catalog.paca)는 `service` 안에서 HTTP 경로와 gRPC 호출을 같은 함수에 연결합니다.

## 지금 확인할 수 있는 것

Python 3 표준 라이브러리만 사용하는 [문법 검사기](tools/check_syntax.py)로 예제를 확인할 수 있습니다. `--style`을 붙이면 불필요한 소괄호도 찾습니다. Paca 프로그램을 빌드하거나 실행하는 기능은 아직 구현 전입니다.

```sh
python3 tools/check_syntax.py --style examples/*.paca
python3 -B -m unittest discover -s tests
```

[첫 컴파일러](DEVELOPMENT_PLAN.md#3-첫-컴파일러) · [언어 규칙](DEVELOPMENT_PLAN.md#4-언어-규칙) · [REST와 gRPC](DEVELOPMENT_PLAN.md#7-rest와-grpc) · [검증 계획](DEVELOPMENT_PLAN.md#9-검증과-벤치마크) · [개발 순서](DEVELOPMENT_PLAN.md#10-개발-순서)
