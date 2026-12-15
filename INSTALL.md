# Installing Actual Budget Lite

> **Unofficial community project.** Actual Budget Lite is **not**
> affiliated with, endorsed by, or supported by the Actual Budget
> project or its contributors. The name "Actual Budget" is used
> only to describe compatibility with the Actual Budget clients.
> For the official server, see
> [actualbudget/actual](https://github.com/actualbudget/actual).

The relay is a single Rust binary plus, optionally, a directory
of static web-client files. It runs on any Linux machine,
x86_64, aarch64, or ARMv6 (Raspberry Pi Zero W). Pick whichever
route suits you; they all end at the same `install.sh`.

## Quickstart (prebuilt package)

Download the package for your CPU from the
[GitHub Releases](https://github.com/diegovoo/actual-budget-lite/releases)
page (`linux-x86_64`, `linux-aarch64`, or `linux-armv6` for a
Pi Zero W; check with `uname -m`), then on the target machine:

```sh
tar -xzf actual-budget-lite-*-linux-*.tar.gz
cd actual-budget-lite-*/
sudo ./install.sh
curl http://127.0.0.1:5006/health
```

That installs the systemd service + daily backup timer and
prompts for the server password. Then put HTTPS in front
(step 4 below). Release packages don't bundle the web client,
mobile clients work immediately; for the browser UI, add the
client first (step 2) or any time later by copying `web/` into
`/opt/actual-relay/web/` and restarting the service.

## 1. Build it yourself (alternative)

Requirements: Rust (stable, recent) and `protoc`
(`sudo apt install protobuf-compiler` on Debian/Ubuntu).

```sh
git clone https://github.com/diegovoo/actual-budget-lite
cd actual-budget-lite
sh ./build.sh            # native build + package in dist/
```

Cross-compiling from a bigger machine (e.g. for a Pi Zero W)
uses [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild)
with a glibc 2.31 pin so binaries run on older distros:

```sh
rustup target add arm-unknown-linux-gnueabihf
cargo install cargo-zigbuild   # plus zig on PATH
TARGET=arm-unknown-linux-gnueabihf sh ./build.sh
# TARGET=aarch64-unknown-linux-gnu / x86_64-unknown-linux-gnu likewise
```

## 2. Get the web client (optional)

The relay serves the **official Actual web client**, pinned at
**26.12.0**, as static files from a `web/` directory. It isn't
in this repository (54 MB of minified assets) or in release
packages. One command builds it from upstream source (needs
git, Node and Yarn 4 on the build machine):

```sh
sh ./scripts/fetch-web-client.sh          # pinned 26.12.0 -> ./web
sh ./build.sh                             # repackage including web/
```

The client is MIT-licensed by the Actual Budget contributors.
Upgrading it is manual and deliberate: fetch the new version,
replace `web/`, restart the relay, and check the Bank Sync /
Security pages still behave (the relay's UI notices match on
button labels, so a relabelled client fails safe to stock
behaviour rather than breaking). Skipping client releases is
fine; the sync protocol changes rarely.

If you only use mobile clients (e.g. Actuali), skip this,
the relay syncs without a web client.

## 3. Install (systemd)

From a package directory (release tarball or `dist/`), on the
target machine:

```sh
sudo ./install.sh
curl http://127.0.0.1:5006/health
```

`install.sh` works on any systemd Linux and:

- refuses a binary built for the wrong CPU, with a clear error;
- installs to `/opt/actual-relay/`, keeps the previous version
  as `.prev` copies and **rolls back automatically** if the new
  version fails its health/version check;
- creates the `actual` system user and `/data` (budget data
  lives there, never in the install directory; installs never
  touch existing data or your password);
- enables the service plus a daily 03:00 backup timer (7
  backups kept in `/data/backups`, each with a `.sha256`);
- waits for NTP time sync at boot where supported (small
  boards have no RTC, and sync rejects badly-drifted clocks).

Overrides: `ACTUAL_INSTALL_DIR`, `ACTUAL_DATA_DIR`,
`ACTUAL_SERVICE_USER`, `ACTUAL_SYSTEMD_DIR`. The relay listens
on `127.0.0.1:5006` only.

### No systemd / just trying it

The binary runs standalone, no install needed:

```sh
./actual-relay --data-dir ./data --web-dir ./web --host 127.0.0.1 --port 5006
# env equivalents: ACTUAL_DATA_DIR, ACTUAL_WEB_DIR, ACTUAL_HOST, ACTUAL_PORT
curl http://127.0.0.1:5006/health
```

Data lands in `<data-dir>/server-files` + `user-files`. You
still need HTTPS in front for real clients (next step).

## 4. Put HTTPS in front (required)

The web client needs a secure context. The tested setup is
[Tailscale Serve](https://tailscale.com/kb/1312/serve), HTTPS on
your tailnet, nothing exposed to the internet:

```sh
sudo tailscale serve --bg 5006
# → https://<your-host>.<tailnet>.ts.net
```

Or use a Tailscale Service for a stable name independent of the
host. Any HTTPS reverse proxy you control works too.
**Do not port-forward port 5006 on your router.**

## 5. First run

Open the HTTPS URL, set a server password (8+ characters), create
or import a budget, and point your other clients at the same URL.
Enable end-to-end encryption in the client if you want it, and
store the key somewhere safe; the relay cannot recover it.

## Backups and restore

Daily automatic backups land in `/data/backups` (archive +
`.sha256`). Manual backup: `sudo /opt/actual-relay/backup.sh`.
Copy both files offsite together. To restore: stop the service,
verify the checksum, extract into an empty `/data` (delete any
stale `*.sqlite-wal`/`*.sqlite-shm` first), start the service.

## Upgrading

Download/build the new package, run
`sudo ./install.sh` again. Data and password are untouched, and a
failed upgrade rolls back to the previous version automatically.
Reload the web client normally once or twice afterwards so the
service worker picks up the new page.
