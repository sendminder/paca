# HTTP 예비 비교

[Paca 상품 조회](../../examples/catalog.paca)와 [에코 서비스](../../examples/echo.paca)를 [Go 기준 서버](reference/main.go)와 비교한다. 두 서버는 개발 기기의 `127.0.0.1`에만 바인드한다. 성능 비교용 기준 구현과 부하 발생기는 Go 표준 라이브러리를 사용하며 Paca 컴파일러, SDK와 앱에는 링크되지 않는다.

## 실행 방법

Rust 도구, Paca 웹 SDK, Go 1.22 이상과 Python 3가 필요하다. 다음 명령은 저장소 루트에서 실행한다. 결과 파일은 매번 새 경로를 지정한다.

```sh
./tools/build-web-sdk
cargo build --frozen --release
python3 -B benchmarks/http/compare.py target/release/paca --output target/measurements.jsonl
```

- [실행기](compare.py)가 두 구현을 최적화해 빌드한다. Go는 `CGO_ENABLED=0`, `GOPROXY=off`, `-trimpath`, 기본 GC 설정을 사용한다. Paca는 `build --release`를 사용한다.
- 같은 정상·오류 사례를 통과한 뒤에만 측정을 시작한다. `GET /v1/items/7`, `POST /v1/echo`의 1 KiB, 64 KiB JSON 왕복을 각각 측정한다. Go와 Paca 모두 JSON을 타입으로 읽고 다시 인코딩한다.
- [부하 발생기](load/main.go)는 별도 프로세스에서 같은 기기의 서버로 HTTP/1.1 요청을 보낸다. TLS와 압축을 사용하지 않고 연결을 재사용한다. POST 입력의 `sequence` 값은 요청마다 달라진다. 모든 응답의 상태, 미디어 타입과 본문을 대조한다.
- 기본값은 처리 작업 16개, 예열 2초, 측정 5초, 5회 반복이다. 두 서버를 실행하는 순서를 매 회차 바꾼다. 상품과 작은 JSON은 초당 1000건, 큰 JSON은 초당 250건을 예약한다. `--workers`, `--warmup`, `--seconds`, `--repeats`, `--rate`와 `--large-rate`로 조절할 수 있다.

## 지표의 범위

JSON Lines의 첫 줄은 환경, 이후 줄은 회차별 표본이다. 지연 시간은 요청 예정 시각부터 응답 검증이 끝날 때까지 잰다. 성공한 요청의 지연 분포를 마이크로초 단위로 기록하고 실패한 요청과 작업 대기열이 차서 보내지 못한 요청을 따로 집계한다. `started_p99_ms`는 작업 시작 후의 지연, `dispatch_p99_ms`는 예정 시각부터 작업 시작까지의 지연이다. 백분위수끼리 더하거나 빼지 않는다.

서버 CPU는 예열 직후와 측정 종료 시점의 프로세스 CPU 시간 차이다. 측정 직후의 RSS는 최대 사용량과 다르다. macOS의 `ps` 값은 시간 해상도에 제한이 있으므로 짧은 실험의 CPU 추정치는 오차가 클 수 있다.

같은 호스트의 부하 발생기와 서버가 CPU를 공유하는 단기 실험이다. 이 결과는 지정한 요청률에서 처리와 지연을 확인한다. 최대 처리량, 장시간 안정성과 [정식 성능 판정](../../docs/DEVELOPMENT_PLAN.md#go와-서비스-성능-비교)은 별도 환경에서 측정해야 한다.

## 원자료와 재집계

[2026-12-23 측정 기록](results/README.md)에는 작업 16개와 64개의 초기 실험, 전송 제한 추가 후 재측정과 짧은 확인 시험의 모든 회차가 있다. 이후 실행의 `modified_sources`는 측정 시작 시 관련 소스에 미커밋 변경이 있었는지를 나타낸다. 실행 파일과 SDK가 해당 소스에서 빌드됐는지는 별도로 확인한다. 표는 Python 표준 라이브러리만으로 재생성할 수 있다.

```sh
python3 -B benchmarks/http/report.py benchmarks/http/results/*.jsonl
```

[집계기](report.py)는 표본 누락과 중복을 거부하고 같은 사례에서 요청률이 일치하는지 확인한다. 예약 수를 성공, 전송 후 오류, 미전송 합계와 대조한다. 성공한 요청의 분포에서 p50·p95·p99를 다시 구해 기록된 값과 같은 마이크로초 구간인지 확인한다. 전송 오류나 누락이 있으면 측정 명령은 실패로 끝나며 자료는 보존한다. 집계 명령은 온전하게 기록된 실패 사례도 표에 포함한다.
