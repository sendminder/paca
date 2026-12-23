"""Check optional server observations using only loopback test data."""
import argparse
from contextlib import contextmanager
import http.client
import json
from pathlib import Path
import selectors
import subprocess
from tempfile import TemporaryDirectory

from check_runtime import overflow
from check_web import ROOT, read_addresses, request

MARKER = "private-test-value"


@contextmanager
def recording(exe, mode, *, stalled=False):
    env = dict(PACA_HTTP_PORT="0", PACA_GRPC_PORT="0", PACA_OBSERVE=mode)
    proc = subprocess.Popen([exe], env=env, cwd=exe.parent, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, bufsize=0)
    events = []
    try:
        addresses = read_addresses(proc, ["HTTP", "gRPC"])
        yield addresses, events, proc.stderr
        proc.terminate()
        if stalled:
            # Keep the log pipe blocked until the server has actually exited.
            proc.wait(timeout=4)
        out, err = proc.communicate(timeout=12)
        assert proc.returncode == 0 and not out, (proc.returncode, out)
        assert MARKER.encode() not in err
        if not stalled:
            events.extend(json.loads(line) for line in err.splitlines())
            final = events[-1]
            assert final["event"] == "summary" and final["shutdown"], final
            assert final["active"] == final["waiting"] == final["connections"] == 0, final
            counts = final["totals"]
            assert counts["eventsDropped"] == 0
            assert counts["http"] + counts["grpc"] == counts["responses"] + counts["cancelled"]
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.communicate(timeout=3)


def catalog(exe, probe):
    with recording(exe, "requests") as (a, events, _):
        headers = {"Authorization": f"Bearer {MARKER}", "Cookie": MARKER, "X-Request-ID": MARKER}
        assert request(a["HTTP"], f"/v1/items/7?q={MARKER}", headers=headers)[0] == 200
        assert request(a["HTTP"], f"/v1/items/{MARKER}")[0] == 400
        assert request(a["HTTP"], f"/unknown/{MARKER}")[0] == 404
        if probe:
            subprocess.run([probe, "-http", a["HTTP"].split(":")[1],
                            "-grpc", a["gRPC"].split(":")[1], "catalog"],
                           check=True, timeout=30, stdout=subprocess.DEVNULL)
    requests = [item for item in events if item["event"] == "request"]
    assert [item["id"] for item in requests] == list(range(1, len(requests)+1))
    assert [item["httpStatus"] for item in requests[:3]] == [200, 400, 404]
    assert [item["route"] for item in requests[:3]] == ["/v1/items/{id}", "/v1/items/{id}", None]
    assert all(item["elapsedUs"] >= 0 for item in requests)
    counts = events[-1]["totals"]
    assert counts["responses"] == len(requests) == (13 if probe else 3)
    if probe:
        rpc = [item for item in requests if item["protocol"] == "grpc"]
        assert [item["grpcStatus"] for item in rpc] == [0, 3, 5, 4, 4, 3, 0]
        assert counts["grpc"] == 7 and counts["errors"] == 9 and counts["expired"] == 2
    print("Request IDs, route templates, response codes and private metadata OK")


def summary(exe, grpc_enabled, probe):
    with recording(exe, "summary") as (a, events, stream):
        # Launch the independent probe before grpcio starts background threads.
        if probe or not grpc_enabled:
            overflow(a, None, probe)
        if grpc_enabled:
            import grpc
            with grpc.insecure_channel(a["gRPC"]) as channel:
                grpc.channel_ready_future(channel).result(timeout=3)
                overflow(a, channel.unary_unary("/echo.v1.Echo/EchoPayload"), None)
        with selectors.DefaultSelector() as selector:
            selector.register(stream, selectors.EVENT_READ)
            if not selector.select(timeout=7):
                raise TimeoutError("missing periodic summary")
            events.append(json.loads(stream.readline()))
    assert all(item["event"] == "summary" for item in events)
    assert not events[0]["shutdown"]
    counts = events[-1]["totals"]
    assert counts["busy"] >= (2 if grpc_enabled else 1)
    if grpc_enabled:
        assert counts["cancelled"] >= 1, counts
    if probe:
        assert counts["expired"] >= 1, counts
    print("Summary-only mode, saturation and recovery OK", counts)


def echo(exe):
    with recording(exe, "requests") as (a, events, _):
        data = dict(text=MARKER, sequence="1", active=True, data="YQ==")
        assert request(a["HTTP"], "/v1/echo", method="POST", body=json.dumps(data),
                       headers={"Content-Type": "application/json"}) == (200, "application/json", data)
    assert events[0]["route"] == "/v1/echo" and events[-1]["totals"]["http"] == 1
    with recording(exe, "requests", stalled=True) as (a, _, _):
        client = http.client.HTTPConnection(a["HTTP"], timeout=3)
        try:
            for _ in range(2048):
                client.request("GET", "/livez")
                response = client.getresponse()
                assert response.status == 200 and json.loads(response.read()) == {"ok": True}
        finally:
            client.close()
    print("Private body, unread log pipe and bounded shutdown OK")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--probe", type=Path)
    parser.add_argument("--grpc", action="store_true")
    if not __debug__:
        parser.error("run Python without -O to enable assertions")
    args = parser.parse_args()
    compiler = args.compiler.resolve(strict=True)
    probe = args.probe.resolve(strict=True) if args.probe else None
    with TemporaryDirectory(prefix="paca observer ") as tmp:
        for name in ("catalog", "echo"):
            exe = Path(tmp) / name
            subprocess.run([compiler, "build", ROOT / "examples" / f"{name}.paca",
                            "--release", "-o", exe], check=True)
            if name == "catalog":
                invalid = subprocess.run([exe], env=dict(PACA_OBSERVE=MARKER, PACA_HTTP_PORT="0",
                                         PACA_GRPC_PORT="0"), capture_output=True, timeout=5)
                assert invalid.returncode == 1 and MARKER.encode() not in invalid.stderr
                assert b"PACA_OBSERVE" in invalid.stderr and b"listening" not in invalid.stderr
                catalog(exe, probe)
            else:
                echo(exe)
                summary(exe, args.grpc, probe)


if __name__ == "__main__":
    main()
