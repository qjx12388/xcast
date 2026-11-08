#!/usr/bin/env python3
"""Probe byte-name preservation and native operations in an owned directory."""
import json
import os
import sys
import tempfile


def probe(mount):
    report = {"mount": mount, "operations": {}}
    payload = b"XCAST_OWNED_BYTE_FILE"
    with tempfile.TemporaryDirectory(prefix="xcast-owned-byte-probe-", dir=mount) as directory:
        parent = os.fsencode(directory)
        for name in (b"valid-control.txt", b"invalid-\xff.txt",
                     b"invalid-\xc3\x28.txt", b"invalid-\x80.txt"):
            path = parent + b"/" + name
            result = {}
            report["operations"][name.hex()] = result
            try:
                with open(path, "xb") as stream:
                    assert stream.write(payload) == len(payload)
                names = os.listdir(parent)
                assert len(names) == 1, [value.hex() for value in names]
                result["listedNameHex"] = names[0].hex()
                result["preservesNameBytes"] = names[0] == name
                with open(path, "rb") as stream:
                    assert stream.read() == payload
                with open(parent + b"/" + names[0], "rb") as stream:
                    assert stream.read() == payload
                assert os.stat(path).st_size == len(payload)
                renamed = parent + b"/renamed-" + name
                os.rename(path, renamed)
                renamed_names = os.listdir(parent)
                assert len(renamed_names) == 1
                result["renamedNameHex"] = renamed_names[0].hex()
                result["preservesRenamedBytes"] = renamed_names[0] == b"renamed-" + name
                with open(renamed, "rb") as stream:
                    assert stream.read() == payload
                os.rename(renamed, path)
                assert os.listdir(parent) == names
                os.unlink(path)
                assert os.listdir(parent) == [], "unlink returned without deleting the file"
                result["rawPathCreateReadStatRenameUnlink"] = "passed"
                result["status"] = ("passed" if result["preservesNameBytes"]
                                    and result["preservesRenamedBytes"] else "filename-bytes-transformed")
            except OSError as error:
                result.update(status="filesystem-rejected", errno=error.errno,
                              message=error.strerror)
            finally:
                # Only this newly created directory belongs to this probe.
                for owned_name in os.listdir(parent):
                    os.unlink(parent + b"/" + owned_name)
        assert os.listdir(parent) == []
    assert report["operations"][b"valid-control.txt".hex()]["status"] == "passed"
    report["cleanup"] = "owned directory removed"
    report["status"] = ("passed" if all(value["status"] == "passed"
                                       for value in report["operations"].values())
                        else "native-byte-name-acceptance-incomplete")
    report["sdkInvalidByteFileOperations"] = "not run: no byte-preserving invalid UTF-8 entry"
    return report


if __name__ == "__main__":
    print(json.dumps(probe(sys.argv[1]), indent=2))
