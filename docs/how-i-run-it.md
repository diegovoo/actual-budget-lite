# How I run it

This is not a weekend experiment. It runs my real budget, every day.

- **Hardware:** a Raspberry Pi Zero W, on 24/7. It sips power and never lags, which is the whole point.
- **Access:** Tailscale only. The relay binds to localhost, and a Tailscale Service gives it a stable HTTPS name on my tailnet. Nothing is exposed to the internet, no port forwarding.
- **Clients:** Actuali on my iPhone for day to day, the official web client when I want the big screen. Both sync through the Pi.
- **Logging:** I log transactions from my iPhone as I spend (Apple Wallet), they sync automatically, and I reconcile about once a month to catch anything missing.
- **Encryption:** end-to-end encryption is on, so the Pi only ever holds encrypted sync data.
- **Backups:** daily automatic backups with checksums, copied offsite. If the Pi dies, I restore onto anything Linux and carry on.
- **What I gave up:** bank sync, multi-user, OpenID, API keys. I did not use them, and not having them is what makes this small enough for a Pi Zero W.
