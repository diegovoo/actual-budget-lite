# Actual Budget Lite

> **Unofficial community project.** Actual Budget Lite is **not**
> affiliated with, endorsed by, or supported by the Actual Budget
> project or its contributors. The name "Actual Budget" is used
> only to describe compatibility with the Actual Budget clients.
> For the official server, use
> [actualbudget/actual](https://github.com/actualbudget/actual).

A stripped-down, lightweight sync server for
[Actual Budget](https://actualbudget.org/), written in Rust, for
hardware that can't run the full Actual server. It replaces *only*
Actual's Node sync server: the official web client and mobile apps
(including third-party clients such as Actuali) work unchanged,
and all budgeting logic stays in the clients. The relay is just
the postbox they sync through.

It was built to run 24/7 on very small hardware — it is developed
and tested on a Raspberry Pi Zero W (ARMv6, 512 MB RAM), where it
uses roughly **24 MB of RAM** and a single thread — but it is plain
portable Rust and builds for any target Cargo supports.

> **Not affiliated with the Actual Budget project.** This is an
> independent, unofficial reimplementation of the sync-server side
> of Actual's protocol, and "Actual Budget" in the project name
> refers only to client compatibility. If you want the full
> Actual server, use
> [actualbudget/actual](https://github.com/actualbudget/actual).

## What it does

- **Sync**: the full Actual sync protocol (protobuf message
  envelopes, CRDT/Merkle reconciliation) — multiple devices edit
  and converge, exactly as with the official server.
- **End-to-end encryption**: encrypted budgets work; envelopes are
  stored and forwarded verbatim, the relay never sees plaintext.
- **Budget file management**: create, rename, duplicate, delete,
  reset, import/export, encryption-key registration.
- **Single-user password login** (Argon2id), session tokens,
  login rate limiting.
- **Serves the official web client** as static files, pinned at
  Actual **26.12.0** (see [INSTALL.md](INSTALL.md) for how the
  client is obtained/built and updated).
- **Daily backups** with checksums, via a systemd timer.
- **Honest UI**: features the relay doesn't implement are labelled
  in the web UI with banners, greyed-out buttons and explanatory
  notices, instead of failing with cryptic errors.

## What it deliberately does not do

- **No bank sync** (GoCardless, SimpleFIN, Pluggy.ai, Akahu,
  Enable Banking) — no credentials are ever accepted.
- **No API keys, no OpenID, no multi-user accounts.** One password,
  one user.
- No budgeting logic, no reports, no server-side anything else.
  If a feature lives in the client, it works; if it needed the
  full Node server, it doesn't.

## Security model

The relay binds to **localhost only** and expects to sit behind an
HTTPS reverse proxy you control — [Tailscale
Serve](https://tailscale.com/kb/1312/serve) is the tested setup
(tailnet-only HTTPS, no port forwarding). **Never port-forward it
to the internet.** The web client requires a secure context
(HTTPS) to start its SQLite worker, so plain HTTP on a LAN address
will not work anyway.

## Install

See **[INSTALL.md](INSTALL.md)** — build from source, obtain the
web client, install the systemd service, put HTTPS in front.

## Development

```sh
cargo test            # unit + API + sync tests
cargo clippy          # expected: no warnings
```

End-to-end checks live in [`e2e/`](e2e/). The release history is in
[CHANGELOG.md](CHANGELOG.md); detailed verification notes are in
[TEST_REPORT.md](TEST_REPORT.md).

## Provenance

This project was developed with substantial AI assistance (the
code, tests and docs were largely written by an AI agent under
human direction and review, then tested against the real clients
and real hardware). Protocol behaviour was verified against the
upstream Actual source and client behaviour, not guessed.

## Licence

MIT — see [LICENSE](LICENSE). The Actual Budget web client served
by the relay is © the Actual Budget contributors, also MIT; it is
not part of this repository.
