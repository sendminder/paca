# Paca 코드 수정 과제

[개발 문서의 기초 과제](../../docs/DEVELOPMENT_PLAN.md#사람이-읽고-ai가-생성하기-쉬운지-먼저-확인) 세 가지를 반복해서 채점한다. 사람과 AI 모두 같은 문제 파일을 사용할 수 있다. 기준 답안과 시험은 공개되어 있다. 별도 모델을 호출하거나 모델의 작성 성공률을 측정하는 도구는 아니다.

## 시작하기

저장소 루트에서 실행한다. Python 3 표준 라이브러리와 Paca 컴파일러, 네이티브 시험용 Rust 도구가 필요하다. 웹 SDK와 네트워크 연결은 사용하지 않는다.

```sh
cargo build --frozen
python3 -B benchmarks/edits/grade.py prepare target/edits
```

새로 만든 각 디렉터리의 `TASK.md`와 `answer.paca`를 읽고 답안을 수정한다. `prepare`는 기존 디렉터리를 덮어쓰지 않는다. 답안 한 개의 크기 제한은 1 MiB다.

| 폴더 | 작업 | 확인할 동작 |
|---|---|---|
| `order` | 주문 상한을 10개로 정하고 안내 문구 수정 | 13개 입력에서 상한, 재고와 같은 수량, 검사 우선순위, 오류별 문구 |
| `checkout` | 섞여 있는 `and`와 `or`의 평가 단위를 명시 | 재고·매장 수령·배송 주소의 8개 조합과 기존 테스트 |
| `catalog` | 상품 HTTP 경로만 `/v2/items/{id}`로 교체 | 6개 입력에서 처리 결과와 오류, OpenAPI·Protobuf 계약 |

```sh
python3 -B benchmarks/edits/grade.py grade target/debug/paca order target/edits/order/answer.paca
python3 -B benchmarks/edits/grade.py grade target/debug/paca checkout target/edits/checkout/answer.paca
python3 -B benchmarks/edits/grade.py grade target/debug/paca catalog target/edits/catalog/answer.paca --release
```

초기 답안은 세 과제 모두 실패하도록 만들었다. 상품 과제에서 원래 경로를 지우면 기존 배포본과는 호환되지 않는다. 실제 배포에서는 `paca compat`로 이 변경을 확인하고 기존 경로를 사용하는 클라이언트의 이전 계획을 별도로 세운다.

## 결과 읽기

표준 출력은 답안마다 JSON 객체 한 개다. `result`는 아래 순서 중 처음 실패한 단계 또는 `pass`다. 종료 코드는 통과 0, 오답 1, 채점 도구와 환경 오류 2다.

| 값 | 판정 |
|---|---|
| `syntax` | `check --syntax-only` 실패. 진단의 `start`와 `end`는 원본 UTF-8 바이트 범위 |
| `check` | 문법을 통과했지만 타입·소유권·실패 처리 또는 서비스 계약 검사 실패 |
| `contract` | `inspect`에 나온 프로그램 종류, 패키지, 서비스 경로, 함수 선언 또는 생성한 스키마가 목표와 다름 |
| `tests` | 임시 복사본에 채점용 Paca 함수를 추가하고 `paca test`로 확인한 동작이 다르거나 테스트 실패 |
| `pass` | 선언과 시험을 모두 통과 |

`lines`는 시작 코드에 비해 추가·삭제된 줄 수다. 한 줄 교체는 추가 1줄과 삭제 1줄로 기록한다. `formatted`는 형식이 이미 정리된 상태인지를 나타내며 통과 여부에는 영향을 주지 않는다. `cases`와 `passed`는 채점용 시험만 센다. 기존 테스트도 실패하면 통과할 수 없다. 시험은 유한한 입력을 다루며 수정 범위와 동작 전체를 증명하지 않는다.

답안은 실행 가능한 코드다. 신뢰한 파일에 사용한다. 임시 폴더와 명령별 60초 제한은 보안 격리를 제공하지 않는다. 낯선 답안은 별도 격리 환경에서 검사한다.

## 채점기 검증

```sh
python3 -B benchmarks/edits/grade.py verify target/debug/paca
python3 -B benchmarks/edits/grade.py verify target/debug/paca --release
```

2026-12-23 macOS arm64에서 두 모드 모두 기준 답안의 27개 시험이 통과했다. 미수정 답안 세 개와 상한 포함 여부, 재고 비교, `try` 누락, 괄호 위치, 이름 오타, 필드 번호, RPC 이름, 상품 번호가 잘못된 답안 여덟 개가 예상 단계에서 거부됐다. 기준 답안의 줄 교체 수는 주문 2줄, 결제 조건 1줄, 상품 1줄이었다.

실제 작성 난이도를 비교하려면 새 세션에 문제 파일 두 개와 사전에 정한 자료만 제공한다. 모델·설정과 문서 제공 여부를 고정하고 첫 답안과 각 수정본을 따로 보관한다. 생성 시간·토큰·수정 횟수는 외부에서 기록해야 한다. 공개 시험과 분리한 추가 평가 자료를 준비하기 전에는 이 결과로 정식 성공률을 산출하지 않는다.
