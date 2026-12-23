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


@contextmanager
def server(exe, protocols=("HTTP", "gRPC"), prefix=()):
    env = {"PACA_HTTP_PORT": "0", "PACA_GRPC_PORT": "0"}
    proc = subprocess.Popen([*prefix, exe], cwd=exe.parent, env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, bufsize=0)
    try:
        addresses = {}
        with selectors.DefaultSelector() as selector:
            selector.register(proc.stderr, selectors.EVENT_READ)
            for name in protocols:
                if not selector.select(timeout=10):
                    raise TimeoutError(f"waiting for {name} listener")
                line = proc.stderr.readline().decode().strip()
                match = re.fullmatch(rf"Paca {name} listening on (127\.0\.0\.1:\d+)", line)
                if not match:
                    raise RuntimeError(f"unexpected server output: {line!r}")
                addresses[name] = match[1]
        yield addresses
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--grpc", action="store_true", help="requires grpcio and grpcio-tools")
    parser.add_argument("--release", action="store_true")
    args = parser.parse_args()
    compiler = args.compiler.resolve(strict=True)
    source = ROOT / "examples/catalog.paca"
    with TemporaryDirectory(prefix="paca service ") as tmp:
        exe = Path(tmp) / "catalog"
        flags = ["--release"] if args.release else []
        subprocess.run([compiler, "build", source, *flags, "-o", exe], cwd=tmp, check=True)
        if args.grpc:
            subprocess.run([compiler, "schema", "proto", source, "-o", "catalog.proto"],
                           cwd=tmp, check=True)
            subprocess.run([sys.executable, "-m", "grpc_tools.protoc", "-I.", "--python_out=.",
                            "--grpc_python_out=.", "catalog.proto"], cwd=tmp, check=True)
            sys.path.insert(0, tmp)
        with server(exe) as addresses:
            check_http(addresses["HTTP"])
            if args.grpc:
                check_grpc(addresses["gRPC"])
    print("Clean server shutdown OK")


if __name__ == "__main__":
    main()
