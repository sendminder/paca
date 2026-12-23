"""Exercise schema generation and cross-check the catalog contract.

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


def validate_catalog(data):
    schema = json.loads(data, object_pairs_hook=unique)
    assert schema["openapi"] == "3.1.1"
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--external", action="store_true")
    args = parser.parse_args()
    compiler = args.compiler.resolve(strict=True)
    catalog = ROOT / "examples/catalog.paca"
    with TemporaryDirectory() as tmp:
        for kind, filename in (("openapi", "openapi.json"), ("proto", "catalog.proto")):
            command = [compiler, "schema", kind, catalog]
            source = subprocess.check_output(command, cwd=tmp)
            subprocess.run(command + ["-o", filename], check=True, cwd=tmp)
            assert (Path(tmp) / filename).read_bytes() == source
            if kind == "openapi":
                validate_catalog(source)
            else:
                assert b"rpc GetItem (GetItemRequest) returns (Item);" in source

        if args.external:
            subprocess.run(["openapi-spec-validator", "openapi.json"], check=True, cwd=tmp)
            subprocess.run(["protoc", "--descriptor_set_out=catalog.pb", "catalog.proto"],
                           check=True, cwd=tmp)
            item = b'id: 7\nname: "pen"\n'
            encoded = subprocess.check_output(
                ["protoc", "--encode=catalog.v1.Item", "catalog.proto"], input=item, cwd=tmp)
            decoded = subprocess.check_output(
                ["protoc", "--decode=catalog.v1.Item", "catalog.proto"], input=encoded, cwd=tmp)
            assert decoded == item
    print("Catalog schemas OK")


if __name__ == "__main__":
    main()
