"""Verify bounded admission, cancellation, timeouts and shutdown on a private Paca server."""
import argparse
from contextlib import ExitStack, closing
import http.client
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
from tempfile import TemporaryDirectory
import time

from check_web import ROOT, read_addresses, request, server

ACTIVE = 128
WAITING = 64
PAYLOAD = b'{"text":"ok","sequence":"7","active":true,"data":"AP8B"}'
POST = (b"POST /v1/echo HTTP/1.1\r\nHost: localhost\r\nExpect: 100-continue\r\n"
        b"Connection: close\r\nContent-Type: application/json\r\nContent-Length: "
        + str(len(PAYLOAD)).encode() + b"\r\n\r\n")
PROTO = b"\x0a\x02ok"


def connect(address):
    host, port = address.split(":")
    if host != "127.0.0.1":
        raise ValueError("runtime checks only use loopback")
    return socket.create_connection((host, int(port)), timeout=1)


def start(stack, address):
    sock = stack.enter_context(connect(address))
    sock.sendall(POST)
    return sock


def expect_continue(sock):
    # Hyper sends this only when the server starts polling the request body.
    expected = b"HTTP/1.1 100 Continue\r\n\r\n"
    data = b""
    while len(data) < len(expected):
        part = sock.recv(len(expected) - len(data))
        if not part:
            break
        data += part
    if data != expected:
        raise AssertionError(f"expected active HTTP request, got {data!r}")


def finish(sock, status=200):
    if status == 200:
        sock.sendall(PAYLOAD)
    with http.client.HTTPResponse(sock) as resp:
        resp.begin()
        data = json.loads(resp.read())
        assert resp.status == status, (status, resp.status, data)
        if status == 200:
            assert data == json.loads(PAYLOAD)
        else:
            assert data["code"] == "RequestTimeout"


def readiness(address, status):
    until = time.monotonic() + 0.6
    while True:
        actual, _, body = request(address, "/readyz")
        if actual == status:
            if status == 503:
                assert body["code"] == "NotReady", body
            else:
                assert body == {"ok": True}, body
            return
        if time.monotonic() >= until:
            raise AssertionError(f"expected /readyz {status}, got {actual} {body}")
        time.sleep(0.005)


def overflow(address, call, probe):
    http = address["HTTP"]
    with ExitStack() as stack:
        started = time.monotonic()
        active = [start(stack, http) for _ in range(ACTIVE)]
        for sock in active:
            expect_continue(sock)
        if probe:
            subprocess.run([probe, "-grpc", address["gRPC"].split(":")[1], "queued"],
                           check=True, timeout=2)
        queued = [start(stack, http) for _ in range(WAITING-1)]
        if call:
            # The final place is taken by gRPC. Readiness is our admission barrier.
            pending = call.future(PROTO, timeout=2)
            readiness(http, 503)
            assert not pending.done() and pending.cancel()
            readiness(http, 200)
        queued.append(start(stack, http))
        readiness(http, 503)
        assert request(http, "/livez") == (200, "application/json", {"ok": True})
        status, _, problem = request(http, "/v1/echo", method="POST", body=PAYLOAD,
                                     headers={"Content-Type": "application/json"})
        assert status == 503 and problem["code"] == "Busy", (status, problem)
        if call:
            import grpc
            try:
                call(PROTO, timeout=1)
            except grpc.RpcError as exc:
                assert exc.code() == grpc.StatusCode.RESOURCE_EXHAUSTED and exc.details() == "Busy", exc
            else:
                raise AssertionError("queued RPC exceeded the admission limit")
        assert time.monotonic() - started < 2.5, "server timeout could have freed a slot"
        for sock in active:
            sock.close()
        for sock in queued:
            expect_continue(sock)
            finish(sock)
        readiness(http, 200)
        if call:
            assert call(PROTO, timeout=1) == PROTO
        label = "HTTP + gRPC cancellation" if call else "HTTP"
        print(f"{label} recovered after {ACTIVE} in flight and {WAITING} queued", flush=True)


def check_stalled_connections(address):
    # Do not consume the echo until the gRPC connection with no first request
    # has expired. Keep the TCP window small so the HTTP write can stall.
    host, port = address["HTTP"].split(":")
    assert host == "127.0.0.1"
    data = PAYLOAD.replace(b'"ok"', b'"' + b'a' * (1024 * 1024 - len(PAYLOAD)) + b'"')
    with socket.socket() as slow:
        slow.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 1024)
        slow.settimeout(5)
        slow.connect((host, int(port)))
        slow.sendall(b"POST /v1/echo HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n"
                     b"Content-Type: application/json\r\nContent-Length: "
                     + str(len(data)).encode() + b"\r\n\r\n" + data)
        with http.client.HTTPResponse(slow) as response:
            response.begin()
            assert response.status == 200 and response.length == len(data)
            assert request(address["HTTP"], "/livez")[0] == 200
            with connect(address["gRPC"]) as idle:
                idle.settimeout(5)
                started = time.monotonic()
                try:
                    while idle.recv(4096):
                        if time.monotonic() - started > 5:
                            raise AssertionError("connection with no gRPC request stayed open")
                except ConnectionResetError:
                    pass
                elapsed = time.monotonic() - started
                assert 2.5 <= elapsed < 5, elapsed
            print(f"No initial gRPC request, connection closed after {elapsed:.2f}s")
            try:
                complete = response.read()
            except (http.client.IncompleteRead, ConnectionResetError):
                print("Stalled HTTP transfer ended before the full payload was delivered")
            else:
                # A kernel with a large send buffer may absorb the entire
                # payload immediately. In that case the application is unblocked.
                assert complete == data
                print("Full response buffered by the transport, write stall not reproduced")
    status, _, echoed = request(address["HTTP"], "/v1/echo", method="POST", body=PAYLOAD,
                                 headers={"Content-Type": "application/json"})
    assert status == 200 and echoed == json.loads(PAYLOAD)


def check_timeout(address):
    with ExitStack() as stack:
        sock = start(stack, address)
        expect_continue(sock)
        sock.settimeout(5)
        started = time.monotonic()
        finish(sock, 408)
        elapsed = time.monotonic() - started
        assert 2.5 <= elapsed < 5, elapsed
    readiness(address, 200)
    print(f"Incomplete body timed out after {elapsed:.2f}s and the next request succeeded")


def check_drain(address, pid):
    with ExitStack() as stack:
        sock = start(stack, address)
        expect_continue(sock)
        os.kill(pid, signal.SIGTERM)
        until = time.monotonic() + 1
        while True:
            try:
                with closing(connect(address)):
                    pass
            except ConnectionRefusedError:
                break
            if time.monotonic() >= until:
                raise AssertionError("listener was not closed")
            time.sleep(0.005)
        finish(sock)
        print("Closed the listener and finished the accepted request on SIGTERM")


def check_cli_shutdown(compiler, temp, release):
    # Send the signal only to the original CLI PID. An orphaned service
    # would otherwise keep the pipes and ports open after the CLI exited.
    flags = ["--release"] if release else []
    env = dict(os.environ, PACA_HTTP_PORT="0", PACA_GRPC_PORT="0",
               PACA_OBSERVE="off", TMPDIR=str(temp))
    proc = subprocess.Popen([compiler, "run", "examples/echo.paca", *flags], cwd=ROOT,
                            env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            start_new_session=True, bufsize=0)
    try:
        addresses = read_addresses(proc, ["HTTP", "gRPC"], timeout=60)
        if release:
            check_drain(addresses["HTTP"], proc.pid)
        else:
            os.kill(proc.pid, signal.SIGINT)
        out, err = proc.communicate(timeout=12)
        assert proc.returncode == 0 and not out and not err, (proc.returncode, out, err)
        assert not list(temp.glob(".paca-build-*")), "run left a private build directory"
        for address in addresses.values():
            try:
                with closing(connect(address)):
                    raise AssertionError(f"{address} still listening after CLI exit")
            except ConnectionRefusedError:
                pass
        print(f"paca run {'release' if release else 'debug'} stopped by PID with no scratch files")
    except BaseException:
        # The group is private to this test. On a regression the CLI may
        # already have exited while its former child is still running.
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.communicate(timeout=3)
        raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--grpc", action="store_true", help="also test cancellation with grpcio")
    parser.add_argument("--probe", type=Path, help="also test server-side gRPC queue deadlines")
    args = parser.parse_args()
    if not __debug__:
        parser.error("run Python without -O to enable assertions")
    with TemporaryDirectory(prefix="paca runtime ") as tmp:
        compiler = args.compiler.resolve(strict=True)
        if os.name == "posix":
            for release in (False, True):
                check_cli_shutdown(compiler, Path(tmp).resolve(), release)
        exe = Path(tmp) / "echo"
        subprocess.run([compiler, "build", ROOT / "examples/echo.paca",
                        "--release", "-o", exe], check=True)
        with server(exe, with_pid=True) as (address, pid), ExitStack() as stack:
            check_stalled_connections(address)
            # Run the standalone H2 probe before grpcio creates its background threads.
            if args.probe:
                overflow(address, None, args.probe.resolve(strict=True))
            call = None
            if args.grpc:
                import grpc
                channel = stack.enter_context(grpc.insecure_channel(address["gRPC"]))
                grpc.channel_ready_future(channel).result(timeout=3)
                call = channel.unary_unary("/echo.v1.Echo/EchoPayload")
                assert call(PROTO, timeout=1) == PROTO
            for _ in range(2):
                overflow(address, call, None)
            check_timeout(address["HTTP"])
            check_drain(address["HTTP"], pid)
    print("Clean shutdown OK")


if __name__ == "__main__":
    main()
