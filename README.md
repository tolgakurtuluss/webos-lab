# webOS Lab

A desktop app for testing LG webOS TV apps on your computer. Open an `.ipk`, pick a webOS version and a kind of TV, and the app runs in the browser engine that webOS version ships. Logs, Luna calls and version compatibility are all on one screen. Runs on Windows, macOS and Linux.

![An app running in webOS Lab](docs/screenshots/running.png)

*The Awesome webOS catalog app running on webOS 6 (Chromium 79) with the rooted profile. The TV window opens next to the lab, which keeps showing the package, logs and permissions.*

## Quick start

1. Download the package for your system from the [Releases](../../releases) page and install it.
2. Click **Open .ipk** or drag the file onto the window. An unpacked app folder works too.
3. Pick the webOS version and the kind of TV at the top: **Retail**, **Developer Mode** or **Rooted**.
4. If the engine isn't downloaded yet, click **Download engine**. Each engine is downloaded once.
5. Click **Launch**. The app opens in a TV window with a 1920×1080 viewport. Send remote keys with the on-screen buttons or the keyboard.

## Screens

### Main window

Open a package, pick the webOS version and the kind of TV, and launch. Logs fill in as the app runs.

![webOS Lab main screen](docs/screenshots/main.png)

### Engines

Each webOS version runs in its own Chromium build. Engines are downloaded from Chromium's public snapshot archive, or you can point a version at a browser you already have.

![Engines tab](docs/screenshots/engines.png)

### Compatibility scan

Parses every JavaScript file and inline script in the package and checks each language feature and API against the engine of every webOS version. Click a row to see which features cause trouble on that version, with file and line. Syntax results are exact; API results are name-based hints.

![Compatibility tab](docs/screenshots/compatibility.png)

### Permissions

For each Luna service, choose per kind of TV whether the call is allowed, denied, or the service doesn't exist. A denied call returns `Denied method call`, as on a TV. Rules are read top to bottom and the first match decides.

![Permissions tab](docs/screenshots/permissions.png)

## Features

- **Package check:** Validates `appinfo.json` fields, id format, version, icons, `disableBackHistoryAPI` and, for webOS 26, `requiredACG`. Lists services and native binaries.
- **Simulated Luna services:** `PalmServiceBridge`, `webOS.service.request` and `PalmSystem` are injected into the app. Common services (connection status, system info, device id, audio, application manager, db8, notifications, settings, time, power, input status) answer realistically. Override any response in the **Mocks** tab.
- **The app's own services:** JavaScript services in the package (`usr/palm/services/...`) really run in Node.js on your computer, so the app's calls to them reach real code. For safety, services can't start programs or signal other processes on your computer; each attempt is blocked and logged. Set `WEBOS_LAB_ALLOW_EXEC=1` to allow it. Without Node.js these calls show as "no mock".
- **TV profiles:** Retail, Developer Mode and Rooted. The rooted profile has the Homebrew Channel service (`org.webosbrew.hbchannel.service`); its `exec` commands are logged but not run on your computer.
- **ACG check:** On webOS 26, if the app declares `requiredACG`, calls in permission groups it didn't list are denied.
- **TV install path:** The app is served from its install path on a TV (`/media/developer/apps/usr/palm/applications/<id>/`, or `/media/cryptofs/...` on the retail profile), so apps that find their own folder through `location.pathname` see the same path as on a TV.
- **HDMI inputs:** TV inputs such as `ext://hdmi:1` don't exist on a computer; a colour-bar test pattern is shown in their place.
- **Remote:** Arrows, OK, Back (461), the colour keys (403–406) and relaunch parameters through `webOSRelaunch`. In the TV window, Esc and Backspace act as Back and F1–F4 as the colour keys.
- **Logs:** Console, errors, network (XHR/fetch), Luna, service, system and engine logs. Filter by level, source, webOS version and kind of TV, and export as JSON or text. The **Luna calls** tab shows each call's request and responses.
- **DevTools:** Opens Chromium's developer tools for the running app.

## webOS versions and engines

| webOS TV | Model year | Engine | Windows | macOS | Linux |
| --- | --- | --- | --- | --- | --- |
| 1.x, 2.x | 2014–2015 | WebKit | scan | scan | scan |
| 3.x | 2016–2017 | Chromium 38 | ✓ | scan | scan |
| 4.x | 2018 | Chromium 53 | ✓ | ✓ | scan |
| 5.x | 2020 | Chromium 68 | ✓ | ✓ | ✓ |
| 6.x | 2021 | Chromium 79 | ✓ | ✓ | ✓ |
| 22 | 2022 | Chromium 87 | ✓ | ✓ | ✓ |
| 23 | 2023 | Chromium 94 | ✓ | ✓ | ✓ |
| 24 | 2024 | Chromium 108 | ✓ | ✓ | ✓ |
| 25 | 2025 | Chromium 120 | ✓ | ✓ | ✓ |
| 26 | 2026 | Chromium 132 | ✓ | ✓ | ✓ |

"scan": the version can't run on that system, but the compatibility scan covers it. The Windows and Linux columns are checked in CI by starting every engine; the macOS column hasn't been tried on a Mac yet.

- The WebKit engines of webOS 1.x and 2.x have no desktop build.
- Chromium 38 doesn't run on macOS. On Apple Silicon, engines older than Chromium 92 run through Rosetta.
- On current Linux distributions (tested on Ubuntu 24.04), Chromium 38 and 53 don't start: `libgconf-2` is gone, and even with it they crash against the system's GTK and HarfBuzz.

## Command line

To open a package at start-up, launch it and write the logs as JSON lines:

```sh
webos-lab --version 24 --profile root --launch --log-file logs.jsonl app.ipk
```

- `--version`: `3`, `4`, `5`, `6`, or `22` to `26`
- `--profile`: `retail`, `devmode` or `root`
- `--params`: launch parameters (JSON)

To write a package summary (apps, appinfo check, services, architecture and libraries of native binaries) as JSON and exit:

```sh
webos-lab --report report.json app.ipk
```

## Limits

- This is a simulation, not a TV. DRM, hardware video decoders, TV performance and memory limits are not simulated.
- Native (ARM) apps and native services don't run; only their architecture and library dependencies are reported.
- If the app navigates to an address outside its package (for example `http://127.0.0.1:8088/host`), that page has no webOS bridge and logging stops there.
- Luna responses and the permission table are based on documentation and community knowledge, and may differ from real firmware.
- The macOS build is not signed. On first launch macOS blocks it: choose **Open Anyway** in System Settings > Privacy & Security.

## Development

Requirements: Node 22, stable Rust and [Tauri's system packages](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri dev      # development
npx vitest run         # UI and service tests
cd src-tauri && cargo test
npm run tauri build    # package
```

To check that engines download and start:

```sh
cd src-tauri
WEBOS_LAB_ENGINE_SMOKE=5,6,26 cargo test engine_smoke -- --ignored --nocapture
```

Bumping the version in `src-tauri/tauri.conf.json` on `main` makes GitHub Actions publish a release for all three systems. The same workflow downloads every engine on Windows and Linux and checks that it starts.

## Layout

- `src-tauri/src/ipk.rs`: opening .ipk files and checking `appinfo.json`
- `src-tauri/src/elf.rs`: native binary analysis
- `src-tauri/src/profiles.rs`: webOS versions and TV profiles
- `src-tauri/src/luna.rs`: permission rules, ACG and simulated Luna services
- `src-tauri/src/services.rs`, `src-tauri/resources/service-host.cjs`: running the app's JS services in Node.js
- `src-tauri/src/chromium.rs`: engine download and launch
- `src-tauri/src/server.rs`: local server that serves the app and injects the bridge
- `src-tauri/resources/bridge.js`: ES5 bridge that runs in the TV window
- `src/compat.ts`: compatibility scan
- `src/main.ts`: user interface

## License

MIT
