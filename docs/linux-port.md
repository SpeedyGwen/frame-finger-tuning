# Linux PC port

The headset side was already Linux (ARM64): `scripts/build-headset.sh`
builds the C++/Rust headset driver on a Steam Frame. This port covers
the **PC side** that was Windows-only: the `FrameFingerTuning` GUI /
CLI, the `FrameCurlAuto` relay, and the `driver_framecurl_link`
SteamVR driver.

## Build

```sh
# On a Steam Frame, produce the ARM64 headset package (unchanged):
sh scripts/build-headset.sh

# On the Linux PC, with that package:
sh scripts/build-linux.sh /path/to/FrameFingerTuning-ARM64.tar.gz
```

Outputs land in `build/linux/`:

- `build/linux/target/release/FrameFingerTuning` — GUI + `--cli`
- `build/linux/target/release/FrameCurlAuto` — SteamVR-launched relay
- `build/linux/driver_framecurl_link.so` — SteamVR driver

Prerequisites: Rust, Python 3, `pkg-config` (used by the GUI's
X11/Wayland backends via `eframe`), and a SteamVR installation that
has run once so `~/.config/openvr/openvrpaths.vrpath` exists.

Compile-only smoke test without a headset package (the embedded
payload is a dummy; `--check` verifies the dummy, never ship it):

```sh
FRAME_DUMMY_BUNDLE=1 sh scripts/build-linux.sh
```

## What changed, per file

| Area | Windows | Linux |
| --- | --- | --- |
| App data dir (`local()`) | `%LOCALAPPDATA%` | `$XDG_DATA_HOME` or `~/.local/share` |
| SteamVR registry | `%LOCALAPPDATA%\openvr\openvrpaths.vrpath` | `$XDG_CONFIG_HOME/openvr/openvrpaths.vrpath` or `~/.config/openvr/` (`openvr_paths()`) |
| `vrpathreg` | `bin/win64/vrpathreg.exe` | `bin/linux64/vrpathreg` |
| PC driver | `bin/win64/driver_framecurl_link.dll` | `bin/linux64/driver_framecurl_link.so` |
| Auto-sync manifest | `binary_path_windows` | `binary_path_linux` |
| `libopenvr_api` | `openvr_api.dll` | `libopenvr_api.so` |
| `vrserver` detection | ToolHelp32 `vrserver.exe` | `/proc` scan for `vrserver` |
| Pairing secret | DPAPI `CryptProtectData` | `peer.bin` with mode `0600` (no DPAPI equivalent; file permissions are the only protection) |
| Saved SSH login | Credential Manager | Per-entry JSON files, dirs `0700` / files `0600`, under the data dir (`credentials/`); no libsecret dependency |
| Pair ID randomness | BCrypt | `/dev/urandom` |
| `ssh` client | `%SystemRoot%\System32\OpenSSH\ssh.exe` | `ssh` from `PATH` |
| Fingerprint confirmation | `MessageBoxW` | Terminal `[y/N]` prompt (non-interactive stdin declines) |
| Fonts | `%SystemRoot%\Fonts` | `/usr/share/fonts/...` (Noto CJK preferred) |
| Relay timer | `winmm` `timeBeginPeriod` | No-op; 10 ms sleep loop |
| `eframe` | `glow` only | `glow` + `x11` + `wayland` (winit needs a backend on Linux) |

## PC driver hook (`src/curl/pc.rs`)

The driver replaces the `UpdateSkeleton` function pointer in the
`IVRDriverInput_005` table with a filtering wrapper, then restores it
on cleanup. Windows used `VirtualQuery`/`VirtualProtect` and required
the slot and code pages to belong to the main module with exact
access values. The Linux version preserves the same checks via
`/proc/self/maps` + `mprotect`:

- the slot page must be writable and belong to the main executable
  (`/proc/self/exe`, compared by canonical path),
- the target function must be executable code in the same file,
- the page is made writable for the single atomic swap, then
  restored to its original permissions.

Any failed check leaves the original function untouched and reports
`unsupported-layout`, exactly as on Windows. Unit tests cover the
`/proc/self/maps` parser and permission mapping.

## Verified on this machine (x86_64 Linux, real SteamVR installed)

- `sh scripts/build-linux.sh` (dummy bundle): full build passes.
- `cargo test --release`: 9 passed (FrameCurlAuto), 29 passed /
  3 ignored (FrameFingerTuning).
- `src/curl/lib.rs` tests: 33 passed. `src/curl/pc.rs` tests: 7 passed.
- `FrameFingerTuning --check` prints the embedded bundle size +
  SHA-256. The GUI launches and stays alive.
- `--auto-state` against the live `vrserver` reaches
  `VR_InitInternal`; this instance returned SteamVR error 121
  (`NoServerForBackgroundApp`), so the live application-registration
  path is still untested on a healthy SteamVR session. The offline
  path (SteamVR closed) is covered by `pc_config` unit tests.

## Not verified

- End-to-end sync against a Steam Frame headset on Linux
  (no headset was attached during the port).
- The `mprotect` hook inside a live `vrserver` — the layout checks
  fail closed (`unsupported-layout`) if the table is not in the main
  executable's mapping, as on Windows.
- Windows build: the Windows code paths are gated behind
  `#[cfg(windows)]` and were not recompiled here. `cargo check`
  for `x86_64-pc-windows-gnu` would be needed to confirm; it was
  not available in this environment.
