"""Three public editing tasks. Produce separate prompts, starters and behavior checks."""
from pathlib import Path

EXAMPLES = Path(__file__).resolve().parents[2] / "examples"
PROMPTS = {
    "order": """# 주문 수량 제한

주문 한 번에 1개부터 10개까지 받도록 checkQuantity를 고치세요.
범위 밖이면 재고와 무관하게 OrderError.InvalidQuantity를 먼저 반환하세요.
유효한 수량이 재고보다 크면 OrderError.OutOfStock을 반환합니다.
재고와 수량이 같을 때는 주문을 허용하고 주문에 해당 수량을 담으세요.
orderStatus의 수량 오류 문구를 "수량은 1~10개여야 합니다."로 바꾸세요.
나머지 두 결과 문구, 기존 함수 선언과 진입점은 유지하세요.
""",
    "checkout": """# 결제 조건 복구

canCheckout의 조건식을 고치세요. 재고가 있고, 매장 수령을 선택했거나
배송 주소가 있어야 결제할 수 있습니다. 나머지 함수와 시험은 유지하세요.

| 재고 | 매장 수령 | 배송 주소 | 결제 |
|---|---|---|---|
| false | false | false | false |
| false | false | true | false |
| false | true | false | false |
| false | true | true | false |
| true | false | false | false |
| true | false | true | true |
| true | true | false | true |
| true | true | true | true |
""",
    "catalog": """# 상품 HTTP 경로 교체

상품을 조회하는 GET 경로를 /v1/items/{id}에서 /v2/items/{id}로 바꾸세요.
이 과제의 계약에서는 이전 HTTP 경로를 제거합니다. gRPC 이름, 패키지,
메시지 이름과 필드 번호, 처리 함수, 오류 매핑과 기존 동작은 유지하세요.
""",
}


def replace_once(text, before, after):
    if text.count(before) != 1:
        raise ValueError(f"task fixture changed at {before!r}")
    return text.replace(before, after)


def fixture(name):
    source = (EXAMPLES / f"{name}.paca").read_text(encoding="utf-8")
    if name == "order":
        answer = replace_once(source, "quantity < 1", "quantity < 1 or quantity > 10")
        return source, replace_once(answer, "1개 이상이어야", "1~10개여야")
    if name == "checkout":
        starter = replace_once(source, "(pickup or hasAddress)", "pickup or hasAddress")
        return starter, source
    if name == "catalog":
        return source, replace_once(source, "/v1/items/{id}", "/v2/items/{id}")
    raise ValueError(name)


def order_cases():
    for quantity, stock in [(-1, 10), (0, 0), (0, 5), (1, 0), (1, 1), (5, 4), (5, 6),
                            (10, 9), (10, 10), (10, 11), (11, 0), (11, 11), (2147483647, 1)]:
        valid = 1 <= quantity <= 10
        enough = quantity <= stock
        invalid, short = not valid, valid and not enough
        message = ("수량은 1~10개여야 합니다." if invalid else
                   "재고가 부족합니다." if short else "주문 가능")
        yield f'''    match (checkQuantity({quantity})) {{
        case Ok(n) {{ if (n != {quantity} or {str(invalid).lower()}) {{ return false }} }}
        case Err(OrderError.InvalidQuantity) {{ if ({str(valid).lower()}) {{ return false }} }}
        case Err(OrderError.OutOfStock) {{ return false }}
    }}
    if (orderStatus({quantity}, {stock}) != "{message}") {{ return false }}
    match (createOrder({quantity}, {stock})) {{
        case Ok(order) {{ return order.quantity == {quantity} and {str(valid and enough).lower()} }}
        case Err(OrderError.InvalidQuantity) {{ return {str(invalid).lower()} }}
        case Err(OrderError.OutOfStock) {{ return {str(short).lower()} }}
    }}'''


def checkout_cases():
    for stock in (False, True):
        for pickup in (False, True):
            for address in (False, True):
                args = ", ".join(str(x).lower() for x in (stock, pickup, address))
                expected = stock and (pickup or address)
                yield f"    return canCheckout({args}) == {str(expected).lower()}"


def catalog_cases():
    for item in (-1, 0, 1, 7, 8, 2147483647):
        yield f'''    match (getItem(GetItemRequest(id: {item}))) {{
        case Ok(item) {{ return {str(item == 7).lower()} and item.id == 7 and item.name == "pen" }}
        case Err(ItemError.InvalidId) {{ return {str(item < 1).lower()} }}
        case Err(ItemError.Missing) {{ return {str(item >= 1 and item != 7).lower()} }}
    }}'''


def cases(name):
    generate = {"order": order_cases, "checkout": checkout_cases, "catalog": catalog_cases}[name]
    return {f"testEditCase{i}": f"func testEditCase{i}() -> bool {{\n{body}\n}}\n"
            for i, body in enumerate(generate(), 1)}
