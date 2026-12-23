"""Build a Paca service and check real loopback responses without fixed ports."""
import argparse
from contextlib import contextmanager
import http.client
import json
from pathlib import Path
import re
import selectors
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]


def read_addresses(proc, protocols, label="Paca", timeout=10):
    addresses = {}
    with selectors.DefaultSelector() as selector:
        selector.register(proc.stderr, selectors.EVENT_READ)
        for name in protocols:
            if not selector.select(timeout=timeout):
                raise TimeoutError(f"waiting for {name} listener")
            line = proc.stderr.readline().decode().strip()
            match = re.fullmatch(rf"{label} {name} listening on (127\.0\.0\.1:\d+)", line)
            if not match:
                raise RuntimeError(f"unexpected server output: {line!r}")
            addresses[name] = match[1]
    return addresses


@contextmanager
def server(exe, protocols=("HTTP", "gRPC"), prefix=(), label="Paca", with_pid=False):
    env = {"PACA_HTTP_PORT": "0", "PACA_GRPC_PORT": "0"}
    proc = subprocess.Popen([*prefix, exe], cwd=exe.parent, env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, bufsize=0)
    try:
        addresses = read_addresses(proc, protocols, label)
        yield (addresses, proc.pid) if with_pid else addresses
    finally:
        proc.terminate()
        try:
            output, errors = proc.communicate(timeout=12)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            raise
        if proc.returncode or output or errors:
            raise RuntimeError(f"server exit {proc.returncode}: {output!r} {errors!r}")


def request(address, path, *, method="GET", body=None, headers=None):
    client = http.client.HTTPConnection(address, timeout=6)
    try:
        client.request(method, path, body=body, headers=headers or {})
        response = client.getresponse()
        return response.status, response.getheader("Content-Type"), json.loads(response.read())
    finally:
        client.close()


def check_http(address):
    for path in ("/livez", "/readyz"):
        assert request(address, path) == (200, "application/json", {"ok": True})
    for item, status, code in (("7", 200, None), ("0", 400, "InvalidId"), ("8", 404, "Missing"),
                               ("abc", 400, "InvalidRequest"), ("2147483648", 400, "InvalidRequest"),
                               ("%37", 200, None), ("7", 200, None)):
        actual, media, data = request(address, f"/v1/items/{item}")
        assert status == actual, (item, actual, data)
        if status == 200:
            assert media == "application/json" and data == {"id": 7, "name": "pen"}
        else:
            assert media == "application/problem+json"
            title = "Bad Request" if status == 400 else "Not Found"
            assert data == {"type": "about:blank", "title": title, "status": status, "code": code}
    assert request(address, "/no-such-route")[0] == 404
    assert request(address, "/v1/items/7", method="POST")[0] == 405
    print("HTTP catalog OK")


def check_grpc(address):
    import grpc
    import catalog_pb2 as types
    import catalog_pb2_grpc as services

    with grpc.insecure_channel(address) as channel:
        stub = services.CatalogStub(channel)
        for item, status, detail in ((7, None, None), (0, grpc.StatusCode.INVALID_ARGUMENT, "InvalidId"),
                                     (8, grpc.StatusCode.NOT_FOUND, "Missing"), (7, None, None)):
            try:
                reply = stub.GetItem(types.GetItemRequest(id=item), timeout=3)
                assert status is None and (reply.id, reply.name) == (7, "pen")
            except grpc.RpcError as exc:
                assert (exc.code(), exc.details()) == (status, detail), exc
    print("gRPC catalog OK")


LIMIT = 1024 * 1024


def check_post(address):
    payload = dict(text="파카 🦙", sequence=str(2**63-1), active=False, data="AP8B")
    encoded = json.dumps(payload, ensure_ascii=False).encode()

    def post(body, media="application/json"):
        return request(address, "/v1/echo", method="POST", body=body,
                       headers={"Content-Type": media})

    assert post(encoded) == (200, "application/json", payload)
    assert post(encoded, "text/plain")[0] == 415
    for body in (b"{", b"{}", json.dumps(list(payload.values())),
                 json.dumps(dict(payload, unknown=True)), json.dumps(dict(payload, sequence=1)),
                 json.dumps(dict(payload, data="?")), json.dumps(dict(payload, sequence=str(2**63)))):
        assert post(body) == (400, "application/problem+json",
                              {"type": "about:blank", "title": "Bad Request",
                               "status": 400, "code": "InvalidRequest"})
    boundary = encoded.ljust(LIMIT, b" ")
    assert post(boundary)[0] == 200
    assert post(boundary + b" ")[0] == 413
    # Passing an iterable makes http.client issue a chunked request without Content-Length.
    assert post(iter((encoded, b" " * LIMIT)))[0] == 413
    assert post(encoded) == (200, "application/json", payload)
    print("POST JSON, chunked input, 1 MiB boundary and recovery OK")


def check_rpc_limits(address):
    import grpc
    import echo_pb2 as types
    import echo_pb2_grpc as services

    with grpc.insecure_channel(address) as channel:
        call = services.EchoStub(channel).EchoPayload
        item = types.Payload(text="파카 🦙", sequence=2**63-1, active=False, data=b"\x00\xff\x01")
        assert call(item, timeout=3) == item
        # One field tag and a three-byte length prefix precede the data.
        exact = types.Payload(data=b"a" * (LIMIT-4))
        assert exact.ByteSize() == LIMIT
        assert call(exact, timeout=3) == exact
        try:
            call(types.Payload(data=exact.data + b"b"), timeout=3)
        except grpc.RpcError as exc:
            assert exc.code() == grpc.StatusCode.RESOURCE_EXHAUSTED, exc
        else:
            raise AssertionError("accepted oversized RPC")
        assert call(item, timeout=3) == item
    print("gRPC scalars, 1 MiB boundary and recovery OK")


# Current stock, signed change, HTTP status, gRPC status name, reply value or error.
STOCK = (
    (7, -2, 200, "OK", 5),
    (7, -7, 200, "OK", 0),
    (0, 7, 200, "OK", 7),
    (7, -8, 409, "FAILED_PRECONDITION", "InsufficientStock"),
    (-1, 1, 400, "INVALID_ARGUMENT", "InvalidStock"),
    (-2**31, -1, 400, "INVALID_ARGUMENT", "InvalidStock"),
    (2**31 - 1, 1, 422, "OUT_OF_RANGE", "Overflow"),
    (2**31 - 1, -2**31, 409, "FAILED_PRECONDITION", "InsufficientStock"),
    (2**31 - 1, 0, 200, "OK", 2**31 - 1),
    (0, 0, 200, "OK", 0),
    (7, -2, 200, "OK", 5),
)


def check_stock_http(address):
    def post(**values):
        return request(address, "/v1/stock/preview", method="POST",
                       body=json.dumps(values), headers={"Content-Type": "application/json"})

    for bad in (dict(current=2**31, delta=0), dict(current=0, delta=-2**31-1),
                dict(current=True, delta=1), dict(current=1), dict(delta=1)):
        status, media, problem = post(**bad)
        assert (status, media, problem["code"]) == (400, "application/problem+json", "InvalidRequest")
    for current, delta, status, _, want in STOCK:
        actual, media, data = post(current=current, delta=delta)
        assert actual == status, (current, delta, actual, data)
        if status == 200:
            assert media == "application/json" and data == {"remaining": want}, data
        else:
            assert media == "application/problem+json"
            assert (data["status"], data["code"], data["type"]) == (status, want, "about:blank"), data
    assert request(address, "/readyz")[0] == 200
    print("HTTP stock range, error mapping and recovery OK")


def check_stock_grpc(address):
    import grpc
    import stock_pb2 as types
    import stock_pb2_grpc as services

    with grpc.insecure_channel(address) as channel:
        call = services.InventoryStub(channel).PreviewStock
        for current, delta, _, status, want in STOCK:
            try:
                reply = call(types.StockRequest(current=current, delta=delta), timeout=3)
            except grpc.RpcError as exc:
                assert (exc.code(), exc.details()) == (grpc.StatusCode[status], want), exc
            else:
                assert status == "OK" and reply.remaining == want, (current, delta, reply)
    print("gRPC stock range, error mapping and recovery OK")


def main():
    if not __debug__:
        raise SystemExit("Run without -O to enable protocol checks.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--grpc", action="store_true", help="requires grpcio and grpcio-tools")
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--probe", type=Path, help="also run the Go probe against each service")
    args = parser.parse_args()
    compiler = args.compiler.resolve(strict=True)
    with TemporaryDirectory(prefix="paca service ") as tmp:
        flags = ["--release"] if args.release else []
        if args.grpc:
            sys.path.insert(0, tmp)
        for name, http_test, rpc_test in [("catalog", check_http, check_grpc),
                                          ("echo", check_post, check_rpc_limits),
                                          ("stock", check_stock_http, check_stock_grpc)]:
            source = ROOT / "examples" / f"{name}.paca"
            exe = Path(tmp) / name
            subprocess.run([compiler, "build", source, *flags, "-o", exe], cwd=tmp, check=True)
            if args.grpc:
                schema = name + ".proto"
                subprocess.run([compiler, "schema", "proto", source, "-o", schema],
                               cwd=tmp, check=True)
                subprocess.run([sys.executable, "-m", "grpc_tools.protoc", "-I.", "--python_out=.",
                                "--grpc_python_out=.", schema], cwd=tmp, check=True)
            with server(exe) as addresses:
                http_test(addresses["HTTP"])
                if args.grpc:
                    rpc_test(addresses["gRPC"])
                if args.probe:
                    subprocess.run([args.probe.resolve(strict=True), "-http", addresses["HTTP"].split(":")[1],
                                    "-grpc", addresses["gRPC"].split(":")[1], name], check=True, timeout=60)
    print("Clean server shutdown OK")


if __name__ == "__main__":
    main()
