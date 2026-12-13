# Installing Actual Budget Lite

> **Unofficial community project.** Actual Budget Lite is **not**
> affiliated with, endorsed by, or supported by the Actual Budget
> project or its contributors. The name "Actual Budget" is used
> only to describe compatibility with the Actual Budget clients.
> For the official server, see
> [actualbudget/actual](https://github.com/actualbudget/actual).

The relay is a single static-ish Rust binary plus a directory of
static web-client files. There are no prebuilt binaries in this
repository — you build it yourself, which also means it runs on
whatever machine you build it for (tested on a Raspberry Pi Zero W,
ARMv6; any Linux with systemd should work).

## 1. Build the relay

Requirements: Rust (stable, recent) and `protoc` (the build script
compiles `proto/sync.proto`; on Debian/Ubuntu:
`sudo apt install protobuf-compiler`).

```sh
git clone <this-repo> actual-budget-lite
cd actual-budget-lite
cargo build --release
# binary: target/release/actual-relay
```

### Cross-compiling for a Raspberry Pi Zero W (ARMv6)

Build on a bigger machine, not on the Pi. The tested recipe uses
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) with
a glibc pin so the binary runs on older Raspberry Pi OS releases:

```sh
rustup target add arm-unknown-linux-gnueabihf
cargo install cargo-zigbuild   # plus zig on PATH
./build.sh                     # assembles dist/ (binary + web/ + scripts)
```

`build.sh` pins glibc 2.31 and refuses to package a binary that
needs anything newer. For other targets, plain
`cargo build --release --target <triple>` works; adjust the glibc
pin to your target's libc.

## 2. Get the web client

The relay serves the **official Actual web client**, pinned at
**26.12.0**, as static files from a `web/` directory. The client
is not in this repository (54 MB of minified assets); build it
from upstream source:

```sh
# On a machine with Node + Yarn 4:
git clone https://github.com/actualbudget/actual
cd actual
git checkout v26.12.0        # the pinned, tested version
yarn install
./bin/package-browser --skip-translations
# copy the built browser package output into the relay's web/ dir
```

The client is MIT-licensed by the Actual Budget contributors.
Upgrading the client is manual and deliberate: build the new
version, replace `web/`, restart the relay, and check the Bank
Sync / Security pages still behave (the relay's UI notices match
on button labels, so a relabelled client fails safe to stock
behaviour rather than breaking). The sync protocol changes rarely;
skipping client releases is fine.

If you only use mobile clients (e.g. Actuali), the web client is
optional — the relay syncs without it.

## 3. Install (systemd)

Assemble a package directory containing `actual-relay` (the
binary), `web/`, `install.sh`, `backup.sh`,
`actual-relay.service`, `actual-relay-backup.service`,
`actual-relay-backup.timer` and a `VERSION` file with the relay
version, copy it to the target machine, then:

```sh
sudo ./install.sh
curl http://127.0.0.1:5006/health
```

`install.sh`:

- installs to `/opt/actual-relay/`, keeps the previous version as
  `.prev` copies and **rolls back automatically** if the new
  version fails its health/version check;
- creates the `actual` system user and `/data` (budget data lives
  there, never in the install directory; installs never touch
  `/data` or your password);
- enables the service plus a daily 03:00 backup timer (7 backups
  kept in `/data/backups`, each with a `.sha256`);
- waits for NTP time sync at boot where supported (small boards
  have no RTC, and sync rejects badly-drifted clocks).

The relay listens on `127.0.0.1:5006` only.

## 4. Put HTTPS in front (required)

The web client needs a secure context. The tested setup is
[Tailscale Serve](https://tailscale.com/kb/1312/serve) — HTTPS on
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
Enable end-to-end encryption in the client if you want it — and
store the key somewhere safe; the relay cannot recover it.

## Backups and restore

Daily automatic backups land in `/data/backups` (archive +
`.sha256`). Manual backup: `sudo /opt/actual-relay/backup.sh`.
Copy both files offsite together. To restore: stop the service,
verify the checksum, extract into an empty `/data` (delete any
stale `*.sqlite-wal`/`*.sqlite-shm` first), start the service.

## Upgrading

Build the new version, assemble the package as in step 3, run
`sudo ./install.sh` again. Data and password are untouched, and a
failed upgrade rolls back to the previous version automatically.
Reload the web client normally once or twice afterwards so the
service worker picks up the new page.
