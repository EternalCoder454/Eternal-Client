<p align="center">
  <h1 align="center">Eternal Client</h1>
  <p align="center">Minecraft: Java Edition 26.4, rebuilt in Rust and Vulkan</p>
  <p align="center">
    <a href="https://github.com/EternalCoder454/Eternal-Client/actions/workflows/ci.yml"><img src="https://github.com/EternalCoder454/Eternal-Client/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
    <img src="https://img.shields.io/badge/Minecraft-1.20%20to%2026.4-5D9C3F" alt="Minecraft 1.20 to 26.4">
    <img src="https://img.shields.io/badge/platform-Linux%20x64%20%7C%20Windows%20x64-2A2470" alt="Linux x64 and Windows x64">
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue" alt="GPL-3.0-or-later license"></a>
  </p>
  <p align="center">
    <a href="#download"><b>Download</b></a> ·
    <a href="https://eterneon.net"><b>Website</b></a> ·
    <a href="https://eterneon.net/benchmarks"><b>Benchmarks</b></a> ·
    <a href="https://discord.gg/BFFUNSGaKT"><b>Discord</b></a> ·
    <a href="./BUILDING.md"><b>Build from source</b></a> ·
    <a href="./ETERNAL.md"><b>Docs</b></a> ·
    <a href="./SECURITY.md"><b>Security</b></a>
  </p>
</p>

---

**Eternal Client** is an independent, open-source Minecraft: Java Edition client written in native Rust on Vulkan for 64-bit Linux and Windows, paired with its own desktop launcher and open-source backend ([eternal-services](https://github.com/EternalCoder454/eternal-services)).

It contains no Mojang code, targets Minecraft 26.4 natively (joining servers back to 1.20 through protocol translation), and is built for performance, visual quality, and vanilla parity. It is **not a cheat client** and **not a PvP advantage client**.

<p align="center">
  <img width="100%" alt="Eternal Client desktop launcher" src="https://eterneon.net/assets/launcher.jpg" />
</p>

> [!WARNING]
> Eternal Client is in active early development. Releases are not code-signed yet (Windows SmartScreen will show an "Unknown publisher" warning on first run), and macOS is not supported yet. Please report bugs in [Issues](https://github.com/EternalCoder454/Eternal-Client/issues) or on [Discord](https://discord.gg/BFFUNSGaKT).

## Download

Requires a Vulkan-capable GPU and an official Minecraft: Java Edition account.

### Quick Install

**Linux (any x86_64 distro, no root required):**
```sh
curl -fsSL https://eterneon.net/install.sh | sh
```
Fetches the latest release from GitHub, verifies its SHA-256 checksum, and installs `~/.local/bin/eternal-client` along with an application menu entry and icon. Uninstall anytime with `curl -fsSL https://eterneon.net/install.sh | sh -s -- --uninstall`.

**Windows (PowerShell):**
```powershell
irm https://eterneon.net/install.ps1 | iex
```

### Direct Packages

Grab packages and `sha256sums.txt` from the [latest GitHub release](https://github.com/EternalCoder454/Eternal-Client/releases/latest) or [eterneon.net/#download](https://eterneon.net/#download):

- **Linux (Debian / Ubuntu / Mint / Pop!_OS)**: `eternal-client_*_amd64.deb`
- **Linux (Fedora / openSUSE / RHEL-based)**: `eternal-client-*.x86_64.rpm`
- **Linux (Any distro, glibc 2.31+)**: `eternal-client-linux-x64.tar.gz`
- **Windows x64**: `EternalClient-Setup.msi` (or portable `eternal-client-windows-x64.zip`)

See the [Installation & Vulkan Troubleshooting Guide](https://eterneon.net/install) for checksum verification, SmartScreen guidance, and driver setup.

## Performance (v0.1.7)

Measured headless at 1920×1080 on an Intel Core i9-14900KF, 32 GB RAM, and AMD Radeon RX 7900 XTX (Vulkan 1.4.354 radv, Fedora 45), Minecraft 26.4, Render Distance 16, Simulation Distance 12, VSync Off, Unlimited FPS, with `ComplementaryReimagined_r5.10.1.zip` (default High profile) for shader runs:

| Scene | Shaders | FPS (avg) | 1% Low | GPU Time | Process RAM (OS RSS) |
| --- | --- | ---: | ---: | ---: | ---: |
| Singleplayer (seed `202604`, built-in server) | Off | **2,609** | 371 | 0.19 ms | **724 MB** |
| Singleplayer (seed `202604`, built-in server) | Complementary | **576** | 234 | 1.61 ms | **972 MB** |
| Hypixel BedWars lobby (~300 entities) | Off | **1,053** | 322 | 0.49 ms | **458 MB** |
| Hypixel BedWars lobby (~300 entities) | Complementary | **769** | 258 | 0.93 ms | **717 MB** |
| Minehut lobby (server resource pack) | Off | **1,527** | 411 | 0.40 ms | **1,239 MB** |
| Minehut lobby (server resource pack) | Complementary | **531** | 200 | 1.78 ms | **1,251 MB** |
| Minekeep | Off | **1,814** | 467 | 0.33 ms | **843 MB** |
| Minekeep | Complementary | **914** | 391 | 1.00 ms | **854 MB** |

Full head-to-head comparisons against Vanilla 26.4 and Fabric 26.4 (Sodium + Iris + FerriteCore + ImmediatelyFast + ModernFix) with all 14 F3 screenshots are published at [eterneon.net/benchmarks](https://eterneon.net/benchmarks).

## What Changed Over PommeMC

Eternal Client started as a fork of [Pomme](https://github.com/PommeMC/Client) and became an independent project on December 15, 2026. Below is what Eternal Client built and changed on top of upstream Pomme:

### Minecraft 26.4 & Networking
- **Native 26.4 protocol support**: added the 26.4 protocol layer, login key exchange, and `v777.rs` translation lift for joining older servers (1.20 through 26.3), with per-server version selection, server transfers, and cookies.
- **Networking optimizations**: reused packet compressors, tuned socket buffers, faster relay bridge framing, and compressed LAN guest connections.

### Desktop Launcher, Packaging & Vulkan Resilience
- **GPUI desktop launcher (`eternal-launcher`)**: dedicated standalone launcher with Microsoft OAuth sign-in, one-click game install and automatic updates, and a virtualized searchable game log viewer.
- **Native installers & distribution**: `.deb`, `.rpm`, and portable `.tar.gz` Linux packages (targeting glibc 2.31+ distros from 2020 onward), Windows `.msi` installer, one-line curl/PowerShell installers, and automated atomic release pipelines.
- **Bundled Mesa fallback drivers on Windows**: ships Mesa Dozen (D3D12) and Lavapipe (CPU Vulkan) and probes drivers safely in a child process, automatically falling back if a system Vulkan driver is missing or crashes.

### Shaders, Distant Terrain & Rendering
- **Native OptiFine / Iris shader pack pipeline (`eternal-shaderpack`)**: runs real Modrinth/Iris/OptiFine shader packs on Vulkan with shadow maps, deferred and composite passes, LabPBR materials, compute programs, custom images, storage buffers, solid depth pre-pass, in-game shader option screens, and shader switching without remeshing terrain.
- **Distant Terrain (horizon LODs)**: built-in level-of-detail horizon rendering that blends beyond loaded chunks and feeds shader packs' `dh_terrain` programs.
- **Rendering & culling upgrades**: dynamic lights, More Culling options, batched indirect entity and armour draws, cached HUD/world text/sign/name-tag glyph layouts, and deep CPU/memory optimization passes (see [docs/eternal/PERF_DECISIONS.md](./docs/eternal/PERF_DECISIONS.md)).

### Resource Packs, Entities & Items
- **OptiFine resource pack features (`eternal-resources`, `eternal-models`)**: Custom Entity Models (CEM / ETF / EMF), data-driven entity rigs (`*.jpm`) and keyframe Fresh Animations with multi-threaded crowd posing, Connected Textures (CTM), Better Grass, custom animations, TTF fonts, and Custom Item Textures (CIT).
- **Async pack loading & Modrinth browser**: in-game Modrinth search and download, remembered and asynchronously reloaded packs, automatic zip repair for malformed server packs, and on-demand composite item models.

### Multi-Backend Singleplayer (`eternal-localserver`)
- **Real local server engines per world**: run singleplayer worlds on downloaded **Fabric** (default, with `/mods` support, Modrinth add-ons, and automatic Java downloads), **Paper**, **Pumpkin**, or the embedded **SteelMC** engine.

### E2EE Friends, P2P World Sharing & Opt-In Telemetry
- **True end-to-end encrypted chat**: built-in direct messages and group chats (up to 10 players) encrypted client-side with X25519 key agreement, HKDF-SHA256, and AES-256-GCM through [eternal-services](https://github.com/EternalCoder454/eternal-services). Live-switchable between Eternal Friends, Microsoft, and Off.
- **One-click P2P world sharing**: share local singleplayer worlds directly with friends over peer-to-peer connections with automatic fallback to Eterneon Relay (no port forwarding required).
- **Simple Voice Chat & Discord Rich Presence**: compatible with servers running Simple Voice Chat, plus configurable Discord presence.
- **Strictly opt-in zero-IP telemetry**: first-start prompt and Settings toggle for anonymous crash, performance, and hardware reports with no IP logging.

### UI, Quality of Life & Plugin Systems
- **Modernized settings & HUD**: sidebar Settings with search, profiles, and vanilla config import; card-based F3 debug screen; server list search and pins; chat mentions; advancements, statistics, and book screens.
- **Built-in quality of life**: smooth camera Zoom, Always Sprint, server-friendly Inventory Movement, inventory sorting, and Mouse Tweaks while keeping movement, physics, and combat strictly faithful to vanilla.
- **Native & WebAssembly plugins**: extensible via a native C-ABI plugin API (`eternal-plugin-api`) and sandboxed WebAssembly plugins (`eternal-wasm`, `eternal-wasm-sdk`) with UI hooks, plus per-world server plugins.

### Modular Workspace Architecture
- **Crate decomposition**: refactored the monolithic ~350k-line `pomme-client` crate into 25+ focused workspace crates (`eternal-rhi`, `eternal-render`, `eternal-terrain`, `eternal-shaderpack`, `eternal-world`, `eternal-models`, `eternal-net`, `eternal-gui`, `eternal-audio`, `eternal-resources`, `eternal-localserver`, `eternal-client-core`, etc.) for fast incremental compilation, workspace lints, thin-LTO release builds, and PGO build support (`just pgo`).

## Upstream Credit

Eternal Client began as a fork of **[Pomme](https://github.com/PommeMC/Client)** (GPL-3.0-or-later, created by **Purdze**) and became an independent project on December 15, 2026.

We gratefully credit Purdze and Pomme's contributors for the original clean-room Rust and Vulkan Minecraft client foundation, vanilla physics/protocol/UI groundwork, the `pomme-gpu-allocator` port, and initial SteelMC integration.

## Documentation & Building from Source

- **[ETERNAL.md](./ETERNAL.md)** — Topic index covering the launcher, UI, gameplay, rendering, shader packs, entities, items, resources, protocol, singleplayer, online services, plugins, and crate layout.
- **[BUILDING.md](./BUILDING.md)** — Linux and Windows build dependencies, running standalone, PGO builds, and development commands.
- **[docs/eternal/performance.md](./docs/eternal/performance.md)** & **[PERF_DECISIONS.md](./docs/eternal/PERF_DECISIONS.md)** — Performance audits, reproducible headless benchmarks (`just bench`, `just chunk-bench 16`), and measured trade-offs.
- **[CONTRIBUTING.md](./CONTRIBUTING.md)** — Contribution workflow and guidelines.
- **[SECURITY.md](./SECURITY.md)** — Private vulnerability reporting (`zachary@eterneon.net`).

### Quick Build (Linux)

```sh
git clone --recurse-submodules https://github.com/EternalCoder454/Eternal-Client.git
cd Eternal-Client
./scripts/install.sh
```

## License

Eternal Client is licensed under the [GNU General Public License v3.0 or later](./LICENSE) (`GPL-3.0-or-later`).
Upstream Pomme foundation Copyright (C) 2026 Purdze; Eternal Client additions and modifications Copyright (C) 2026 Eterneon contributors.

- `pomme-singleplayer` links [SteelMC](./third_party/SteelMC) and is licensed under `AGPL-3.0-or-later`.
- [pomme-gpu-allocator](./pomme-gpu-allocator) is MIT, ported from [gpu-allocator](https://github.com/Traverse-Research/gpu-allocator) by Traverse Research.
- See [THIRD_PARTY_LICENSES.md](./THIRD_PARTY_LICENSES.md) for all other third-party components.

Eternal Client is an independent open-source project by Eterneon. **NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG AB OR MICROSOFT.** Minecraft is a trademark of Mojang Synergies AB.

## Community & Related Repositories

- **Website**: [eterneon.net](https://eterneon.net)
- **Discord**: [discord.gg/BFFUNSGaKT](https://discord.gg/BFFUNSGaKT)
- **Backend Services (E2EE Friends, Relay, Telemetry)**: [EternalCoder454/eternal-services](https://github.com/EternalCoder454/eternal-services)
- **Source Mirror (Forgejo)**: [repository.eterneon.net/eterneon/Eternal-Client](https://repository.eterneon.net/eterneon/Eternal-Client)
