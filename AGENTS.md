# Repository instructions

Keep this file to rules that change how work is performed. Design rules,
design explanations, protocol details, measurements, and operational guides
belong in the linked documentation.

## Priorities

- zDesk is for one person reaching their own machines remotely, not remote
  assistance software for sharing a desktop with others. This is settled, while
  the rest of the [direction](docs/architecture.md#direction) is not: do not
  design or propose anything for a second person, such as invitations, guest or
  view-only access, several viewers of one session, or handing over control.
- The project prioritizes integration with the native remote desktop servers
  of Windows and macOS: Windows' own Remote Desktop over RDP, and macOS's
  built-in Screen Sharing in both of its modes (`ard`, `ard-high-performance`).
  On Linux it prioritizes [wlshare](https://github.com/andrewtheguy/wlshare), our
  own wlroots VNC server (`../wlshare`), reached as `subtype = "wlshare"`.
- Design, QA and optimization start from these three. Behavior specific to one
  of them is welcome, and when work for them competes with work for other
  servers, they come first. A plain VNC server is reached through the RFB
  baseline; another RDP server may work but is not tested against.
- Among the three, Windows and macOS come first: most people connect to them,
  so features are designed and tested on them first. wlshare follows, even
  where it integrates more seamlessly.
- Because wlshare is ours, what RFB lacks can be added to it as an
  extension a `wlshare` target lists, as density, outputs, audio, camera,
  microphone and its video stream were, or as a message of its own, as the
  scroll distance the gateway sends and the beat wlshare sends were. A plain
  `vnc` target lists none of them and
  reads any server, wlshare included, through the RFB baseline.

## Workflow

- Strict no backward-compatibility or legacy paths.
- Rust is kept as `cargo fmt` formats it under `rustfmt.toml`, the two wasm
  modules outside the workspace through `--manifest-path`. No GitHub check runs
  on its own: each is started by hand.
- No squash merges.
- After Rust changes, run `cargo clippy --all-targets -- -D warnings` and
  `cargo test --lib`, once each. Run `cargo test --tests` only when the change
  reaches what those tests drive, and a test marked `#[ignore = "slow: …"]` only
  when it reaches what that test checks. Mark a test that waits seconds that way.
  A change to Rust comments alone runs `cargo test --doc` instead, and a
  `cargo fmt` reformat alone runs neither.
- After frontend JS/TS changes, run the Biome checks in `frontend/`.
- Before browser QA of a frontend change, rebuild the gateway and say so: the
  bundle is compiled into the binary, and the gateway is the only thing that
  serves it. Do not put a dev server in front of it.
- After Playwright changes, run `bun run typecheck` in `tests/playwright/`.
- Translate Simplified (`zh-CN`) and Traditional (`zh-TW`) Chinese each from the
  English, never one by converting the other's characters: their technical terms
  differ (网关/閘道, 配置/設定, 软件包/套件, 会话/工作階段, 文件/檔案), so each
  keeps its own vocabulary.
- Text a user reads in the page, the TUI or the command line's help goes into
  the string tables in all three languages in the same change: the page's are
  `frontend/src/i18n/`, the Rust side's `locales/*.toml`. See
  [Languages](docs/architecture.md#languages).
- The user guide and the home and demo pages live on
  [zdesk.dev](https://zdesk.dev), in
  [zdesk-website](https://github.com/andrewtheguy/zdesk-website), not in this
  repo. After a change to what a user sees, chooses or configures (a picker
  choice, a config key, a feature, a supported server or browser, a command),
  check whether the site needs updating too, and update it there in all three
  locales following that repository's own instructions.
- Put temporary files and test configuration under `tmp/`. Always run local
  Python through `uv` (GitHub Actions excluded).
- Errors are `anyhow` by default, and `thiserror` wherever a caller branches on
  the kind. Carry the cause: add `.context()` on the way up, keep an error typed
  rather than flattening it to a `String`, and drop a source only when it says
  nothing the message does not.
- Keep end-to-end tests under `tests/`; dummy RDP/VNC servers may use Docker or
  Podman.
- For an RDP protocol detail, read the Microsoft specification in
  [ms-rdp-specs](https://github.com/andrewtheguy/ms-rdp-specs) (`../ms-rdp-specs`)
  rather than recalling it: search the `MS-XXX.md` copy and cite the PDF. When
  the work needs a spec that is not kept there, add it as that repository's
  README describes, PDF, Markdown copy and table row together, before relying
  on it.

## Design rules

The rules live in [Constraints](docs/architecture.md#constraints). Read an
area's section before changing what it covers. A rule is the design as it stands,
not a reason to rule out a better approach: where one conflicts with a rule,
propose it as an exception with its trade-off, and once agreed, list it under the
rule as an exception, rather than refusing it or bending the rule unlisted.

- [The client and its bundle](docs/architecture.md#the-client-and-its-bundle):
  one client, the browser SPA; one frontend build compiled into the gateway; its
  WebAssembly modules and run-time assets; no fallback browser paths.
- [Sessions](docs/architecture.md#sessions): one active session per gateway,
  with takeover, and a fresh engine for every `connect`; what a session is
  started with, chosen at the picker and held for the session's life.
- [Input and display](docs/architecture.md#input-and-display): touch as a
  trackpad, the display picker as the remote's, presentation at 100%, density as
  the wire's word, and rescaling.
- [Media paths](docs/architecture.md#media-paths): passed untouched or the
  gateway's own tiles, a desktop past the ceiling, audio, camera and microphone.

## Packaging and platforms

- The native `tui` feature is the `zdesk tui` control plane and
  its hidden `serve-worker` workers, on Unix and Windows alike, each worker's
  private endpoint a Unix socket or an owner-only named pipe behind
  `src/worker/transport.rs`. Containers must be built through
  `packaging/build-container-binary.sh`, with default features disabled (release
  CI adds `wlshare` back through `ZDESK_CONTAINER_FEATURES`), and must
  never expose `tui`, `serve-worker`, or `check-config --worker`.
- The Windows MSI ships the native binary, `tui` included. Build it with
  `packaging/build-windows-msi.ps1` on `windows-ci-build` through
  `ci/windows/remote.ps1 ci -Package` only when packaging changes: release CI
  builds and install-tests the MSI itself. Do not add a service or
  package-owned live config to it.
- Follow [Packaging](packaging/README.md) for native layouts, prebuilt dependency
  rules, and release workflow.

## Testing and interactive QA

- Follow [Stable headless browser tests](tests/playwright/README.md). Assert
  deterministic system decisions, not pixels, paint timing, frame rate, latency,
  cursor rendering, or layout-dependent synthetic input. Run headless with one
  worker, use accessible locators and web-first assertions, give wire-format
  specs an independent parser, and leave every spec through `leaveSession`,
  which returns to the picker.
- Use `tests/ws_probe.py` to inspect the control messages a browser sees.
- Do not use AppleScript, synthetic clicks, or screenshot loops to inspect a
  browser. Ask the client through deterministic interfaces, and ask the user for
  observations only eyes can provide.
- A virtual Mac (an Apple Virtualization guest) is for smoke tests only: that a
  session connects, shows its picture, starts its sound and survives a resize.
  It lags with sound, and its High Performance sound fails after a minute under
  Apple's own viewer too. Judge performance, sound quality and long sessions on
  a physical Mac, or against Apple's viewer on the same machine first. See
  [The sound](docs/apple-vnc-889.md#the-sound).
- The iOS Simulator is not an iPhone. Its Safari cannot start an RDP host's
  pipeline compositor (`startPool` traps out of bounds on a fresh page, iOS 26.2)
  where an iPhone composes it, and it runs WebKit as processes of the Mac,
  without iOS's memory limits, so nothing it shows of memory holds for a device.
  QA the pipeline, and any question of memory, on a real iPhone or iPad. Measure
  a device's memory with `xcrun xctrace record --template "Activity Monitor"`,
  reading the tab's WebContent physical footprint against the gateway log's
  session lines, with the device on USB and Auto-Lock off, since a lock ends the
  recording, and read it with `tests/xctrace_memory.py` as
  [Memory in the browser](docs/browser-memory.md#how-it-was-measured) describes.
- When a test on a Mac needs a still screen, do not rely on the desktop or the
  lock screen for one: something not yet identified keeps them sending changes
  that do not show or are hard to see, which inflates a measured bitrate or picture rate. Put up
  something that is still, such as a full-screen image or a full-screen Chrome
  window.
- Do not infer GUI or network capabilities from an SSH attachment. A tmux server
  retains the environment and access of the user that started it. Test a
  capability once and read its error; being able to drive the GUI is still not
  permission to do so.
- Do not use Windows Server for ordinary camera QA; without the Remote Desktop
  Session Host role it does not offer the enumeration channel. Camera redirection
  is not required in the normal QA flow.
