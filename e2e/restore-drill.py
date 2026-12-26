#!/usr/bin/env python3
"""Restore drill (round-2 audit §7, fixed in v0.1.5): the documented
restore procedure must actually roll back.

Scenario (the audit's real-world case):
  1. Start the relay on a fresh temp data dir, bootstrap + login,
     upload budget A, sync one envelope.
  2. Run backup.sh (ACTUAL_DATA_DIR=<temp dir>) -> T0 backup.
  3. Upload budget B (after the backup), sync once, then SIGKILL
     the relay, leaving account.sqlite-wal / -shm behind, exactly
     what a crash / power cut does.
  4. Restore EXACTLY per the fixed procedure in backup.sh's header:
     stop (already dead), delete *-wal / *-shm sidecars in
     server-files/ and user-files/, extract the T0 backup over the
     data dir, start the relay.
  5. Verify: login still works with the original password, only
     budget A is listed (B is gone, no WAL resurrection), A's
     info/download/sync data are intact, B's download fails.

Without step 4's WAL deletion the restore does NOT roll back: the
stale WAL replays over the restored account.sqlite and B reappears.
That is what this drill guards against.

Usage: python3 restore-drill.py   (host x86_64 binary)
All data is test budgets (random bytes). No real budget, no home
server. Exits non-zero on any failed assertion.
"""
import glob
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
BIN = os.path.join(CODE, "target", "release", "actual-relay")
if not os.path.exists(BIN):
    BIN = os.path.join(CODE, "target", "debug", "actual-relay")
BACKUP_SH = os.path.join(CODE, "backup.sh")
WEBDIR = os.path.join(CODE, "web")
DATA = os.path.join(HERE, "tmp-restore-host")
PORT = "5007"
BASE = f"http://127.0.0.1:{PORT}"
PW = "correct horse battery staple"
FILE_A = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
GROUP_A = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"
FILE_B = "cccccccc-cccc-cccc-cccc-cccccccccccc"
GROUP_B = "dddddddd-dddd-dddd-dddd-dddddddddddd"
ZERO = "1970-01-01T00:00:00.000Z-0000-0000000000000000"
LOG = os.path.join(HERE, "restore-drill-host.log")
BLOB_A = b"fake-test-budget-A-sqlite-bytes"
BLOB_B = b"fake-test-budget-B-sqlite-bytes"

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


def envelope(ts, content, encrypted=False):
    return (field_str(1, ts) + field_varint(2, 1 if encrypted else 0)
            + field_bytes(3, content))


def sync_request(file_id, group_id, since, messages):
    out = b"".join(field_bytes(1, m) for m in messages)
    out += field_str(2, file_id) + field_str(3, group_id)
    out += field_str(6, since)
    return out


def parse_fields(buf):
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


def wait_up(timeout=30):
    for _ in range(int(timeout * 10)):
        try:
            s, _ = http("GET", "/health")
            if s == 200:
                return True
        except Exception:
            pass
        time.sleep(0.1)
    return False


def start_server():
    proc = subprocess.Popen(
        [BIN, "--data-dir", DATA, "--web-dir", WEBDIR,
         "--host", "127.0.0.1", "--port", PORT],
        stdout=open(LOG, "ab"),
        stderr=subprocess.STDOUT)
    if not wait_up():
        print("server did not come up; log:")
        print(open(LOG).read()[-3000:])
        sys.exit(1)
    return proc


def upload(token, file_id, group_id, name, blob):
    s, raw = http("POST", "/sync/upload-user-file", blob,
                  {"X-Actual-Token": token, "X-Actual-Name": name,
                   "X-Actual-File-Id": file_id, "X-Actual-Format": "2",
                   "X-Actual-Group-Id": group_id})
    return s, json.loads(raw)


def login():
    s, body = j("POST", "/account/login", {"password": PW})
    check("login", s == 200 and "token" in body.get("data", {}), str(body))
    return body["data"]["token"]


def main():
    shutil.rmtree(DATA, ignore_errors=True)
    if os.path.exists(LOG):
        os.remove(LOG)
    proc = start_server()
    try:
        s, body = j("POST", "/account/bootstrap", {"password": PW})
        check("bootstrap", s == 200 and body["status"] == "ok", str(body))
        token = login()

        # Budget A + one sync envelope, then back it up (T0).
        s, body = upload(token, FILE_A, GROUP_A, "Restore%20A", BLOB_A)
        check("upload budget A", s == 200 and body.get("groupId") == GROUP_A,
              f"{s} {body}")
        env = envelope("2026-12-09T10:00:00.000Z-0000-0000000000000001",
                       b"restore-drill-message-A")
        s, raw = http("POST", "/sync/sync",
                      sync_request(FILE_A, GROUP_A, ZERO, [env]),
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        check("sync budget A", s == 200, f"{s} {raw[:100]!r}")

        env = dict(os.environ, ACTUAL_DATA_DIR=DATA)
        out = subprocess.run(["sh", BACKUP_SH], env=env, capture_output=True,
                             text=True, timeout=60)
        check("backup.sh exits 0", out.returncode == 0, out.stderr[-500:])
        archive = None
        for line in out.stdout.splitlines():
            if line.startswith("backup written: "):
                archive = line.split("backup written: ", 1)[1].split(" (")[0]
        check("backup archive produced", archive and os.path.exists(archive),
              out.stdout[-500:])
        print(f"  T0 backup: {archive}")

        # M2.6 (round-3 audit §2): every archive has a .sha256, and
        # the restore procedure verifies it before extracting.
        # The good checksum must pass, and a tampered copy must fail.
        sha_file = archive + ".sha256"
        check(".sha256 file written next to the archive",
              os.path.exists(sha_file), sha_file)
        out = subprocess.run(
            ["sha256sum", "-c", os.path.basename(sha_file)],
            cwd=os.path.dirname(archive), capture_output=True, text=True)
        check("sha256sum -c passes for the untouched archive",
              out.returncode == 0, out.stdout + out.stderr)
        tampered = archive + ".tampered-test"
        shutil.copyfile(archive, tampered)
        with open(tampered, "ab") as f:
            f.write(b"tampered")
        # The checksum file as written at backup time names the
        # archive; a tampered archive must fail against the hash
        # recorded for it: so write the recorded hash against the
        # tampered filename, exactly as a bit-rotted archive would
        # present itself at restore time.
        with open(sha_file) as f:
            recorded_hash = f.read().split()[0]
        tampered_sha = tampered + ".sha256"
        with open(tampered_sha, "w") as f:
            f.write(f"{recorded_hash}  {os.path.basename(tampered)}\n")
        out = subprocess.run(
            ["sha256sum", "-c", os.path.basename(tampered_sha)],
            cwd=os.path.dirname(archive), capture_output=True, text=True)
        check("sha256sum -c FAILS for a tampered archive",
              out.returncode != 0, out.stdout + out.stderr)
        os.remove(tampered)
        os.remove(tampered_sha)

        # Budget B AFTER the backup, then kill -9 (unclean shutdown).
        s, body = upload(token, FILE_B, GROUP_B, "Restore%20B", BLOB_B)
        check("upload budget B (post-backup)", s == 200, f"{s} {body}")
        env_b = envelope("2026-12-09T10:01:00.000Z-0000-0000000000000001",
                         b"restore-drill-message-B")
        s, raw = http("POST", "/sync/sync",
                      sync_request(FILE_B, GROUP_B, ZERO, [env_b]),
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        check("sync budget B", s == 200, f"{s} {raw[:100]!r}")
        s, body = j("GET", "/sync/list-user-files", token=token)
        check("two budgets listed before kill",
              s == 200 and len(body["data"]) == 2, str(body))
        proc.send_signal(signal.SIGKILL)
        proc.wait()
        print("killed server (SIGKILL), unclean shutdown, WAL left behind")
        wal = glob.glob(os.path.join(DATA, "**", "*.sqlite-wal"),
                        recursive=True)
        check("stale WAL sidecar present after SIGKILL",
              len(wal) >= 1, f"found: {wal}")

        # --- Restore, EXACTLY per the fixed procedure in
        # backup.sh's header: verify the checksum FIRST (so a
        # corrupt archive never wipes live WAL), then delete WAL
        # sidecars and extract. ---
        out = subprocess.run(
            ["sha256sum", "-c", os.path.basename(archive + ".sha256")],
            cwd=os.path.dirname(archive), capture_output=True, text=True)
        check("sha256sum -c passes before deleting WAL (restore procedure)",
              out.returncode == 0, out.stdout + out.stderr)
        for pat in ("server-files/*.sqlite-wal", "server-files/*.sqlite-shm",
                    "user-files/*.sqlite-wal", "user-files/*.sqlite-shm"):
            for f in glob.glob(os.path.join(DATA, pat)):
                os.remove(f)
        check("WAL sidecars deleted before extract",
              not glob.glob(os.path.join(DATA, "**", "*.sqlite-wal"),
                            recursive=True))
        out = subprocess.run(["tar", "-xzf", archive, "-C", DATA],
                             capture_output=True, text=True, timeout=60)
        check("extract backup over data dir", out.returncode == 0,
              out.stderr[-500:])

        proc = start_server()
        token = login()  # original password must still work

        s, body = j("GET", "/sync/list-user-files", token=token)
        listed = [f["fileId"] for f in body.get("data", [])] if s == 200 else []
        check("after restore: only budget A listed",
              s == 200 and listed == [FILE_A], f"{s} {listed}")
        check("after restore: budget B is gone (no WAL resurrection)",
              FILE_B not in listed, str(listed))
        s, body = j("GET", "/sync/get-user-file-info", token=token,
                    headers={"X-Actual-File-Id": FILE_A})
        check("after restore: get-user-file-info for A",
              s == 200 and body["data"]["fileId"] == FILE_A, str(body))
        s, raw = http("GET", "/sync/download-user-file",
                      headers={"X-Actual-Token": token,
                               "X-Actual-File-Id": FILE_A})
        check("after restore: download A byte-identical",
              s == 200 and raw == BLOB_A, f"{s} {len(raw)} bytes")
        s, raw = http("POST", "/sync/sync",
                      sync_request(FILE_A, GROUP_A, ZERO, []),
                      {"X-Actual-Token": token,
                       "Content-Type": "application/actual-sync"})
        resp = parse_fields(raw) if s == 200 else {}
        msgs = [v for _, v in resp.get(1, [])]
        check("after restore: sync fetch for A returns its envelope",
              s == 200 and len(msgs) == 1
              and parse_fields(msgs[0])[3][0][1] == b"restore-drill-message-A",
              f"{s} {len(msgs)} msgs")
        s, raw = http("GET", "/sync/download-user-file",
                      headers={"X-Actual-Token": token,
                               "X-Actual-File-Id": FILE_B})
        check("after restore: download B fails (file-not-found)",
              s == 400, f"{s} {raw[:100]!r}")
    finally:
        try:
            proc.send_signal(signal.SIGTERM)
            proc.wait(timeout=5)
        except Exception:
            try:
                proc.kill()
            except Exception:
                pass
        if not failures and os.environ.get("E2E_KEEP_TMP") != "1":
            shutil.rmtree(DATA, ignore_errors=True)
            if os.path.exists(LOG):
                os.remove(LOG)

    print()
    if failures:
        print(f"RESTORE DRILL FAILED: {len(failures)} checks failed: {failures}")
        sys.exit(1)
    print("RESTORE DRILL OK: all checks passed")


if __name__ == "__main__":
    main()
