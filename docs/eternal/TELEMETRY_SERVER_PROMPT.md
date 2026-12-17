# Prompt: telemetry receiver for Eternal Client

Paste everything below the line into Gemini.

---

Build a small telemetry receiver for Eternal Client and deploy it on the VPS
that already runs `eternal-friends` and `eternal-relay`, in the same style:
Rust (axum + tokio), SQLite through the same approach as `eternal-friends`,
a hardened systemd unit like the existing two (aim for the same
`systemd-analyze security` rating), behind the same reverse proxy with TLS,
at `https://telemetry.eterneon.net`. Put it in the `eternal-services`
repository as a new crate, `eternal-telemetry`, and don't change the other
two crates.

## What the client sends (fixed, already shipped)

`POST /v1/events` with `Content-Type: application/json` and this body:

```json
{
  "schema": 1,
  "install_id": "random UUID v4, one per install, not a player id",
  "client_version": "0.1.0",
  "build": "release",
  "os": "linux | windows | macos",
  "arch": "x86_64 | aarch64",
  "kind": "crash | performance | hardware",
  "sent_at": 1765900000,
  "data": { }
}
```

`data` by kind:

- `crash`: `{ "file": "crash-2026-12-16_18.30.00-client.txt", "summary": "the panicked-at line", "report": "full text, at most 256 KiB" }`
- `performance`: `{ "minutes": 12.5, "frames": 90000, "avg_fps": 120.0, "low1_fps": 60.0, "peak_ram_mb": 900, "resolution": [1920, 1080], "render_distance": 12, "shader_pack": false, "distant_terrain": true, "mode": "singleplayer | multiplayer" }`
- `hardware`: `{ "os_version": "Fedora Linux 45", "cpu": "AMD Ryzen 7 ...", "cpu_threads": 16, "ram_mb": 32000, "gpu": "AMD Radeon RX 7900 XTX", "gpu_vendor": "AMD", "gpu_driver": "Vulkan 1.3.x", "vram_mb": 24000, "display": [3840, 2160], "refresh_hz": 144 }`

Any 2xx answer means received (204 is fine); the client retries a crash
report at its next start until it gets one. Answer quickly; the client
waits at most 15 s. Unknown `kind` or a `schema` other than 1: answer 2xx
and drop it, so old and future clients never error.

## Requirements

1. **Validate and cap:** body at most 300 KiB (refuse larger with 413);
   `install_id` must parse as a UUID; strings capped (e.g. 200 chars except
   `report`); numbers sane (fps 0–100000, minutes 0–1440). Reject anything
   malformed with 400, cheaply.
2. **Privacy:** never log or store client IPs (not in the database, not in
   access logs, and configure the proxy not to log this host's IPs). Store
   only what the client sends. Keep raw crash reports 90 days, other events
   180 days; a daily cleanup task deletes older rows.
3. **Abuse limits:** rate-limit per `install_id` (e.g. 30 events/hour, 10
   crash reports/day) and a global cap; over the limit answer 2xx and drop,
   so the client doesn't retry forever. Limit connections per IP in memory
   only, never persisted.
4. **Storage:** SQLite in WAL mode, tables `crash`, `performance`,
   `hardware`, each with `install_id`, `client_version`, `build`, `os`,
   `arch`, `received_at`, plus the kind's fields as columns (and the crash
   report text). Index on `received_at` and `client_version`. Group crashes
   by a signature: the `summary` line with numbers and addresses stripped.
5. **Reading it:** a small read-only admin endpoint behind a bearer token
   from an env var / file (not in git): `GET /v1/admin/summary` with crash
   counts by signature and version for the last 7 days, the top 20 crash
   signatures with one sample report each, fps percentiles by GPU vendor and
   render distance, and counts of OS / GPU / RAM buckets. JSON is enough.
6. **Ops:** `/health` returns `ok`; graceful shutdown; config by env vars
   (`ETERNAL_TELEMETRY_LISTEN`, `ETERNAL_TELEMETRY_DB`,
   `ETERNAL_TELEMETRY_ADMIN_TOKEN_FILE`); a release binary under ~5 MB;
   tests for validation, rate limits, the cleanup and one end-to-end POST.
7. **Deploy:** add DNS for `telemetry.eterneon.net`, the proxy site with
   TLS, the systemd unit with the same sandboxing as the friends server,
   and a deploy script like the existing ones. Then check it from outside:

   ```sh
   curl -i -X POST https://telemetry.eterneon.net/v1/events \
     -H 'content-type: application/json' \
     -d '{"schema":1,"install_id":"00000000-0000-4000-8000-000000000000","client_version":"0.1.0","build":"release","os":"linux","arch":"x86_64","kind":"hardware","sent_at":1765900000,"data":{"gpu":"Test"}}'
   ```

   should answer 2xx, and `GET /health` should answer `ok`.

Report back the commit, the deployed URL, and the admin token's location
(not the token itself).
