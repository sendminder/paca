"""Exercise schema generation and cross-check the public example contracts.

The default path uses only Python's standard library and a compiled Paca CLI.
--external also runs the installed protoc and openapi-spec-validator.
"""
import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key: {key}")
        result[key] = value
    return result


def validate_catalog(schema):
    method = schema["paths"]["/v1/items/{id}"]["get"]
    parameter, = method["parameters"]
    assert (parameter["name"], parameter["in"], parameter["required"]) == ("id", "path", True)
    assert parameter["schema"]["format"] == "int32"
    assert method["x-paca-handler"] == "getItem"
    responses = method["responses"]
    assert responses["200"]["content"]["application/json"]["schema"] == {
        "$ref": "#/components/schemas/Item"}
    for status, code in (("400", "InvalidId"), ("404", "Missing")):
        assert responses[status]["x-paca-errors"] == [code]
        problem = responses[status]["content"]["application/problem+json"]["schema"]
        assert problem == {"$ref": "#/components/schemas/_Problem"}
    types = schema["components"]["schemas"]
    assert types["Item"]["required"] == ["id", "name"]
    assert types["Item"]["properties"]["name"]["type"] == "string"
    assert types["_Problem"]["properties"]["status"]["type"] == "integer"


def validate_stock(schema):
    method = schema["paths"]["/v1/stock/preview"]["post"]
    assert method["x-paca-handler"] == "previewStock"
    body = method["requestBody"]
    assert body["required"] and body["content"]["application/json"]["schema"] == {
        "$ref": "#/components/schemas/StockRequest"}
    types = schema["components"]["schemas"]
    assert types["StockRequest"]["required"] == ["current", "delta"]
    assert types["StockReply"]["required"] == ["remaining"]
    for name in ("StockRequest", "StockReply"):
        for field in types[name]["properties"].values():
            assert field == {"type": "integer", "format": "int32",
                             "minimum": -(2**31), "maximum": 2**31-1}
    responses = method["responses"]
    assert responses["200"]["content"]["application/json"]["schema"] == {
        "$ref": "#/components/schemas/StockReply"}
    for status, code in (("400", "InvalidStock"), ("409", "InsufficientStock"), ("422", "Overflow")):
        assert responses[status]["x-paca-errors"] == [code]
        assert "application/problem+json" in responses[status]["content"]


def validate_echo(schema):
    method = schema["paths"]["/v1/echo"]["post"]
    assert method["x-paca-handler"] == "echo"
    request = method["requestBody"]["content"]["application/json"]["schema"]
    reply = method["responses"]["200"]["content"]["application/json"]["schema"]
    assert request == reply == {"$ref": "#/components/schemas/Payload"}
    fields = schema["components"]["schemas"]["Payload"]["properties"]
    assert fields["sequence"]["type"] == "string" and fields["data"]["type"] == "string"


def check_example(compiler, tmp, name, validate, rpc, message, text, external):
    source = ROOT / "examples" / f"{name}.paca"
    spec, proto = f"{name}.json", f"{name}.proto"
    for kind, filename in (("openapi", spec), ("proto", proto)):
        command = [compiler, "schema", kind, source]
        data = subprocess.check_output(command, cwd=tmp)
        subprocess.run(command + ["-o", filename], check=True, cwd=tmp)
        assert (Path(tmp) / filename).read_bytes() == data
        if kind == "openapi":
            schema = json.loads(data, object_pairs_hook=unique)
            assert schema["openapi"] == "3.1.1"
            validate(schema)
        else:
            assert rpc in data
    if external:
        subprocess.run(["openapi-spec-validator", spec], check=True, cwd=tmp)
        subprocess.run(["protoc", f"--descriptor_set_out={name}.pb", proto], check=True, cwd=tmp)
        encoded = subprocess.check_output(
            ["protoc", f"--encode={message}", proto], input=text, cwd=tmp)
        decoded = subprocess.check_output(
            ["protoc", f"--decode={message}", proto], input=encoded, cwd=tmp)
        assert decoded == text, decoded
    print(f"{name}: schemas OK")


def main():
    if not __debug__:
        raise SystemExit("Run without -O to enable schema checks.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--external", action="store_true")
    args = parser.parse_args()
    compiler = args.compiler.resolve(strict=True)
    with TemporaryDirectory() as tmp:
        check_example(compiler, tmp, "catalog", validate_catalog,
                      b"rpc GetItem (GetItemRequest) returns (Item);", "catalog.v1.Item",
                      b'id: 7\nname: "pen"\n', args.external)
        check_example(compiler, tmp, "echo", validate_echo,
                      b"rpc EchoPayload (Payload) returns (Payload);", "echo.v1.Payload",
                      b'text: "hello"\nsequence: 9223372036854775807\nactive: true\n', args.external)
        check_example(compiler, tmp, "stock", validate_stock,
                      b"rpc PreviewStock (StockRequest) returns (StockReply);", "stock.v1.StockRequest",
                      b"current: 7\ndelta: -2\n", args.external)


if __name__ == "__main__":
    main()
