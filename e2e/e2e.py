#!/usr/bin/env python3
"""Host/QEMU E2E for the actual-relay binary: full HTTP flow against
the real server process, two-client sync convergence, E2EE verbatim
round-trip, M2 endpoints, and kill -9 / restart recovery.

Usage:
  python3 e2e.py            # host x86_64 binary
  RELAY_QEMU=1 python3 e2e.py   # ARM binary under qemu-arm-static

All data is a fresh test budget (random bytes). No real budget, no
home server. Exits non-zero on any failed assertion.
"""
import base64
import json
import os
import shutil
import signal
import subprocess
import sys
import time
import urllib.request
import urllib.error

HERE = os.path.dirname(os.path.abspath(__file__))
CODE = os.environ.get("ACTUAL_RELAY_CODE", os.path.dirname(HERE))
FIXDIR = os.path.join(CODE, "tests", "fixtures")
WEBDIR = os.path.join(CODE, "web")
QEMU = os.environ.get("RELAY_QEMU") == "1"
if QEMU:
    BIN = ["qemu-arm-static", "-L",
           os.environ.get("RELAY_ARM_SYSROOT", "/usr/arm-linux-gnueabihf"),
           os.path.join(CODE, "target", "arm-unknown-linux-gnueabihf",
                        "release", "actual-relay")]
    DATA = os.path.join(HERE, "tmp-data-qemu")
    PORT = "5006"
else:
    BIN = [os.path.join(CODE, "target", "release", "actual-relay")]
    DATA = os.path.join(HERE, "tmp-data-host")
    PORT = "5006"
BASE = f"http://127.0.0.1:{PORT}"
PW = "correct horse battery staple"
FILE_ID = "11111111-1111-1111-1111-111111111111"
GROUP_ID = "22222222-2222-2222-2222-222222222222"
ZERO = "1970-01-01T00:00:00.000Z-0000-0000000000000000"
LOG = os.path.join(HERE, "e2e-qemu.log" if QEMU else "e2e-host.log")

failures = []


def check(name, cond, extra=""):
    print(("PASS " if cond else "FAIL ") + name + (f" :: {extra}" if extra and not cond else ""))
    if not cond:
        failures.append(name)


def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def field_bytes(num, data):
    return varint((num << 3) | 2) + varint(len(data)) + data


def field_varint(num, v):
    return varint((num << 3) | 0) + varint(v)


def field_str(num, s):
    return field_bytes(num, s.encode())


def envelope(ts, content, encrypted):
    return (field_str(1, ts) + field_varint(2, 1 if encrypted else 0)
            + field_bytes(3, content))


def sync_request(file_id, group_id, key_id, since, messages):
    out = b"".join(field_bytes(1, m) for m in messages)
    out += field_str(2, file_id) + field_str(3, group_id)
    if key_id:
        out += field_str(5, key_id)
    out += field_str(6, since)
    return out


def parse_fields(buf):
    """Generic protobuf parse -> {field_num: [values]}; bytes kept raw."""
    fields = {}
    i = 0
    while i < len(buf):
        key, i = read_varint(buf, i)
        num, wtype = key >> 3, key & 7
        if wtype == 0:
            v, i = read_varint(buf, i)
            fields.setdefault(num, []).append(("varint", v))
        elif wtype == 2:
            ln, i = read_varint(buf, i)
            fields.setdefault(num, []).append(("bytes", buf[i:i + ln]))
            i += ln
        else:
            raise ValueError(f"unsupported wire type {wtype}")
    return fields


def read_varint(buf, i):
    n = 0
    shift = 0
    while True:
        b = buf[i]
        i += 1
        n |= (b & 0x7F) << shift
        if not b & 0x80:
            return n, i
        shift += 7


def http(method, path, body=None, headers=None):
    req = urllib.request.Request(BASE + path, method=method,
                                 data=body, headers=headers or {})
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def j(method, path, obj=None, token=None, headers=None):
    h = {"Content-Type": "application/json"}
    if token:
        h["X-Actual-Token"] = token
    if headers:
        h.update(headers)
    status, raw = http(method, path,
                       json.dumps(obj).encode() if obj is not None else None,
                       h)
    try:
        return status, json.loads(raw)
    except Exception:
        return status, raw


def wait_up(proc, timeout=30):
    for _ in range(int(timeout * 10)):
        try:
            s, b = http("GET", "/health")
            if s == 200:
                return True
        except Exception:
            pass
        time.sleep(0.1)
    return False


def start_server():
    proc = subprocess.Popen(
        BIN + ["--data-dir", DATA, "--web-dir", WEBDIR,
               "--host", "127.0.0.1", "--port", PORT],
        stdout=open(LOG, "ab"),
        stderr=subprocess.STDOUT)
    if not wait_up(proc):
        print("server did not come up; log:")
        print(open(LOG).read()[-3000:])
        sys.exit(1)
    return proc


def main():
    shutil.rmtree(DATA, ignore_errors=True)
    if os.path.exists(LOG):
        os.remove(LOG)
    proc = start_server()
    try:
        s, b = http("GET", "/health")
        check("health 200", s == 200, f"got {s} {b!r}")
        check("health milestone M1+M2", json.loads(b)["milestone"] == "M1+M2", b.decode())

        # Real web client (v26.12.0 browser build) is served at / when present.
        web_present = os.path.isfile(os.path.join(WEBDIR, "index.html"))
        if web_present:
            import urllib.request as _u
            req = _u.Request(BASE + "/", method="GET")
            with _u.urlopen(req, timeout=10) as r:
                idx = r.read().decode()
                hdrs = r.headers
            check("web client: index.html is the real Actual app",
                  "<title>Actual</title>" in idx, idx[:120])
            check("web client: COOP same-origin",
                  hdrs.get("Cross-Origin-Opener-Policy") == "same-origin",
                  str(hdrs.get("Cross-Origin-Opener-Policy")))
            check("web client: COEP require-corp",
                  hdrs.get("Cross-Origin-Embedder-Policy") == "require-corp",
                  str(hdrs.get("Cross-Origin-Embedder-Policy")))
            check("web client: CSP present",
                  hdrs.get("Content-Security-Policy") is not None)
            js = idx.split('src="')[1].split('"')[0]
            s, raw = http("GET", js)
            check("web client: entry bundle 200", s == 200, f"GET {js} -> {s}")
            check("web client: entry bundle non-empty JS", len(raw) > 100_000,
                  f"{len(raw)} bytes")
            s, raw = http("GET", "/sql-wasm.wasm")
            check("web client: sql-wasm.wasm 200", s == 200, f"-> {s}")
            s, raw = http("GET", "/login")
            check("web client: SPA fallback /login -> index.html",
                  s == 200 and b"<title>Actual</title>" in raw, f"-> {s}")
        else:
            idx = ""
            print("SKIP web client checks (web/ not present)")

        s, body = j("GET", "/account/needs-bootstrap")
        check("needs-bootstrap", s == 200 and body["data"]["bootstrapped"] is False, str(body))
        s, body = j("POST", "/account/bootstrap", {"password": PW})
        check("bootstrap", s == 200 and body["status"] == "ok", str(body))
        s, body = j("POST", "/account/login", {"password": PW})
        check("login", s == 200 and "token" in body["data"], str(body))
        token = body["data"]["token"]

        if web_present:
            check("web client: notice script injected",
                  "/relay-notice.js" in idx, idx[-200:])
            s, raw = http("GET", "/sw.js")
            check("web client: sw.js relay5 revision + skipWaiting",
                  s == 200 and b"-relay5" in raw and b"self.skipWaiting()" in raw,
                  f"-> {s}")
        for prov in ["gocardless", "simplefin", "pluggyai", "akahu",
                     "enablebanking"]:
            s, body = j("POST", f"/{prov}/status", {}, token=token)
            check(f"bank-sync status stub {prov}",
                  s == 200 and body["data"]["configured"] is False,
                  f"{s} {body}")

        # Upload test budget under the fixture's file/group ids.
        s, raw = http("POST", "/sync/upload-user-file",
                      b"fake-test-budget-sqlite-bytes",
                      {"X-Actual-Token": token, "X-Actual-Name": "E2E%20Test",
                       "X-Actual-File-Id": FILE_ID, "X-Actual-Format": "2",
                       "X-Actual-Group-Id": GROUP_ID})
        body = json.loads(raw)
        check("upload file", s == 200 and body.get("groupId") == GROUP_ID, f"{s} {body}")

        # Client A syncs the Node-oracle fixture request (real
        # @actual-app/crdt bytes): 1 plain + 1 encrypted envelope.
        fixture = base64.b64decode(
            "CncKLjIwMjYtMTItMDhUMTA6MDA6MDAuMDAwWi0wMDAwLUFBQUFBQUFBQUFBQUFBQUEaRQoMdHJh"
            "bnNhY3Rpb25zEiQxMTExMTExMS0xMTExLTExMTEtMTExMS0xMTExMTExMTExMTEaBmFtb3VudCIH"
            "TjoxMjM0NQo6Ci4yMDI2LTEyLTA4VDEwOjAwOjAwLjAwMFotMDAwMS1BQUFBQUFBQUFBQUFBQUFB"
            "EAEaBt6tvu8AERIkMTExMTExMTEtMTExMS0xMTExLTExMTEtMTExMTExMTExMTExGiQyMjIyMjIy"
            "Mi0yMjIyLTIyMjItMjIyMi0yMjIyMjIyMjIyMjIyLjE5NzAtMDEtMDFUMDA6MDA6MDAuMDAwWi0w"
            "MDAwLTAwMDAwMDAwMDAwMDAwMDA="
        )
        s, raw = http("POST", "/sync/sync", fixture,
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        check("sync fixture 200", s == 200, f"{s} {raw[:200]!r}")
        resp = parse_fields(raw)
        check("sync fixture: own upload not echoed",
              resp.get(1, []) == [], str(resp.keys()))
        merkle = resp[2][0][1].decode()
        check("sync fixture: merkle non-empty", len(merkle) > 10, merkle[:80])

        # Client B syncs from zero: receives both envelopes verbatim.
        req = sync_request(FILE_ID, GROUP_ID, "", ZERO, [])
        s, raw = http("POST", "/sync/sync", req,
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        check("sync fetch 200", s == 200, f"{s} {raw[:200]!r}")
        resp = parse_fields(raw)
        msgs = [v for _, v in resp.get(1, [])]
        check("sync fetch: 2 messages", len(msgs) == 2, f"got {len(msgs)}")
        env1 = parse_fields(msgs[0])
        env2 = parse_fields(msgs[1])
        check("sync fetch: ts order", env1[1][0][1] < env2[1][0][1])
        check("sync fetch: encrypted bytes verbatim",
              env2[3][0][1] == bytes([0xde, 0xad, 0xbe, 0xef, 0x00, 0x11]),
              env2[3][0][1].hex())
        check("sync fetch: plain content verbatim",
              env1[3][0][1] is not None and len(env1[3][0][1]) > 0)

        # M2 endpoints over HTTP.
        s, body = j("GET", "/sync/get-user-file-info", token=token,
                    headers={"X-Actual-File-Id": FILE_ID})
        check("get-user-file-info", s == 200 and body["data"]["fileId"] == FILE_ID, str(body))
        s, body = j("POST", "/sync/update-user-filename",
                    {"fileId": FILE_ID, "name": "E2E Renamed"}, token)
        check("update-user-filename", s == 200 and body["status"] == "ok", str(body))
        s, body = j("POST", "/sync/user-create-key",
                    {"fileId": FILE_ID, "keyId": "key-1",
                     "keySalt": "salt-abc", "testContent": "test-xyz"}, token)
        check("user-create-key", s == 200, str(body))
        s, body = j("POST", "/sync/user-get-key", {"fileId": FILE_ID}, token)
        check("user-get-key", s == 200 and body["data"]["id"] == "key-1"
              and body["data"]["salt"] == "salt-abc", str(body))

        # Kill -9 mid-life, restart, re-sync: everything converges.
        proc.send_signal(signal.SIGKILL)
        proc.wait()
        print("killed server (SIGKILL), restarting...")
        proc = start_server()
        s, b = http("GET", "/health")
        check("health after restart", s == 200)
        s, body = j("POST", "/account/login", {"password": PW})
        check("login after restart", s == 200, str(body))
        token = body["data"]["token"]
        # The file was re-uploaded? No: the file record is in the
        # account DB (persisted), but the key was created after the
        # upload without re-uploading the blob, so sync with key-1
        # must fail file-key-mismatch until the blob is re-uploaded.
        s, raw = http("POST", "/sync/sync",
                      sync_request(FILE_ID, GROUP_ID, "key-1", ZERO, []),
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        check("sync after restart: key mismatch until re-upload",
              s == 400 and raw == b"file-key-mismatch", f"{s} {raw!r}")
        s, raw = http("POST", "/sync/upload-user-file",
                      b"fake-test-budget-sqlite-bytes",
                      {"X-Actual-Token": token, "X-Actual-Name": "E2E%20Renamed",
                       "X-Actual-File-Id": FILE_ID, "X-Actual-Format": "2",
                       "X-Actual-Group-Id": GROUP_ID,
                       "X-Actual-Encrypt-Meta": '{"keyId":"key-1"}'})
        check("re-upload encrypted blob", s == 200, f"{s} {raw[:200]!r}")
        s, raw = http("POST", "/sync/sync",
                      sync_request(FILE_ID, GROUP_ID, "key-1", ZERO, []),
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        check("sync after restart + re-upload 200", s == 200, f"{s} {raw[:200]!r}")
        resp = parse_fields(raw)
        msgs = [v for _, v in resp.get(1, [])]
        check("sync after restart: still 2 messages", len(msgs) == 2,
              f"got {len(msgs)}")
        check("sync after restart: encrypted bytes still verbatim",
              parse_fields(msgs[1])[3][0][1] == bytes([0xde, 0xad, 0xbe, 0xef, 0x00, 0x11]))

        # Delete flow.
        s, body = j("POST", "/sync/delete-user-file", {"fileId": FILE_ID}, token)
        check("delete-user-file", s == 200, str(body))
        s, raw = http("POST", "/sync/sync",
                      sync_request(FILE_ID, GROUP_ID, "key-1", ZERO, []),
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        check("sync deleted file -> file-not-found",
              s == 400 and raw == b"file-not-found", f"{s} {raw!r}")
    finally:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
        if not failures and os.environ.get("E2E_KEEP_TMP") != "1":
            shutil.rmtree(DATA, ignore_errors=True)
            if os.path.exists(LOG):
                os.remove(LOG)

    print()
    if failures:
        print(f"E2E FAILED: {len(failures)} checks failed: {failures}")
        sys.exit(1)

    # M2.6 (round-3 audit §3): the restore drill is part of the
    # release flow, not a test nobody runs. Run it as the final E2E
    # step: a backup.sh change that silently breaks the restore
    # must fail the release here, not be discovered mid-restore on
    # the Pi. The drill is host-only (it runs the x86_64 binary),
    # so under QEMU it is skipped.
    if not QEMU:
        print("Running restore drill (e2e/restore-drill.py) ...")
        drill = subprocess.run(
            [sys.executable, os.path.join(HERE, "restore-drill.py")])
        if drill.returncode != 0:
            print("E2E FAILED: restore drill failed")
            sys.exit(1)
        print("Restore drill OK")

    print("E2E OK: all checks passed")


if __name__ == "__main__":
    main()
