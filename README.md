<img src="assets/branding/combat.png" width="104" alt="Aurora Combat emblem">

# Aurora Combat

Aurora Combat is an independent Second Life viewer for the Second Life military community (SLMC). It is built on [Aurora Viewer](https://github.com/Aurora-Viewer/Aurora-Viewer) with a separate application icon, installation, settings, account storage and cache.

[Download for Windows x64](https://github.com/samr9200/Aurora-Combat/releases/latest) · [Combat guide](docs/COMBAT.md) · [Report an issue](https://github.com/samr9200/Aurora-Combat/issues)

## Getting started

Download the Windows setup ZIP from Releases. Extract it, close any running copy of Aurora Combat, then run `Aurora-Combat-Setup.exe`. Version 1.0.0 is unsigned. Each ZIP has a SHA-256 checksum on the release page. On first launch Combat can import supported preferences from an older shared profile. Sign in again to save an account in the new profile.

Open **Preferences → World and rendering → Combat**.

| Tab | Controls |
| --- | --- |
| Aiming | Shoulder camera with an animated preview, aim-down-sights zoom and sensitivity |
| Feedback | Combat2 hitmarkers, damage reports, movable kill feed and rez queue warnings |
| Factions | Group-based colours, priority rules and a preview of how names appear |
| Performance | Smooth bullet travel, enabled by default, and the optional battle profiler |

The [Combat guide](docs/COMBAT.md) explains bridge setup, requirements and privacy. Recording is off by default. Hardware details are a separate opt-in. Recordings stay local until you choose to share them.

## Building on Windows

Install the Rust toolchain pinned by [rust-toolchain.toml](rust-toolchain.toml), Visual Studio C++ Build Tools, the Windows SDK and CMake. From the repository root in PowerShell, run

```powershell
./scripts/build-combat.ps1 -Release
./scripts/package-combat.ps1 -Exe target/release/aurora-combat.exe -Out .scratch/windows-package
```

The packaging step also requires NSIS and a new output directory. Use a tagged checkout for the release version. For a source archive of this release, set `$env:AURORA_VERSION_TAG = 'v1.0.0'` before building.

## Credits and licence

Aurora Combat is a modified distribution maintained independently of the Aurora Viewer team. See [notices](NOTICE.md), [GPLv3 or later](LICENSE), [third-party licences](THIRD-PARTY-LICENSES.md) and the [upstream trademark policy](TRADEMARKS.md).

This software is not provided or supported by Linden Lab, the makers of Second Life. Second Life and SL are trademarks of Linden Research, Inc. Aurora Combat is not affiliated with or sponsored by Linden Research.
