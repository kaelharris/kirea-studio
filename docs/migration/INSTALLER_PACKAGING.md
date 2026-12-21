# Installer packaging (Tauri NSIS) — local verification + documented CI feed

Status (2026-12-21): the NSIS bundle configuration in `src-tauri/tauri.conf.json`
and the `latest.yml` generator (`scripts/make-update-feed.mjs`) are in place and
locally verified. **Nothing about GitHub release publication is active** — the CI
steps below are a documented runbook to execute when the maintainer decides to
ship, per the milestone decision that no release asset gets pushed without an
explicit human trigger.

## What the bundle config mirrors

The shipping Electron installer is `electron-builder.yml`'s NSIS target: per-user
x64, assistant-style, Desktop + Start Menu shortcuts named `Kirea Studio`, and
`deleteAppDataOnUninstall: false`. The Tauri side reaches the same user-visible
behavior through the embedded Tauri 2.13.1 NSIS template (verified by extracting
the template from the pinned `@tauri-apps/cli-win32-x64-msvc` binary):

| Electron setting | Tauri 2.13 reality |
| --- | --- |
| `perMachine: false` | `installMode: "currentUser"` → `%LOCALAPPDATA%\Kirea Studio Preview`; HKCU metadata, uninstall entry keyed by **productName** (`HKCU\...\Uninstall\Kirea Studio Preview` — the template defines `UNINSTKEY "${WINDOWSUNINSTKEY}\${PRODUCTNAME}"`, not the identifier) with `InstallLocation` stored quoted |
| `createDesktopShortcut: always` / `createStartMenuShortcut: true` | always created on fresh installs (no config toggle; `/NS` skips). Live finding: `/UPDATE` never re-creates or retargets a shortcut, but the template's `MainBinaryName` migration branch re-`SetShortcutTarget`s the existing `.lnk` to the *same* target on every update, so the files' mtimes change — target identity is the invariant |
| `deleteAppDataOnUninstall: false` | uninstall deletes only the identifier-scoped dirs (`%APPDATA%\|%\LOCALAPPDATA%\com.kaellabsstudio.kirea.rust-preview`); the legacy shared profile `%APPDATA%\ai-image-studio-desktop` survives untouched |
| `artifactName` template | **no equivalent** — `bundle.artifactName` does not exist in the pinned schema; the installer is always `{productName}_{version}_{arch}-setup.exe` (rename before publishing if the Electron file-name convention matters) |
| `runAfterFinish: true` | silent/update modes auto-close; no restart flag exists for the Tauri template |
| icon `build/icon.ico` | `bundle.icon: ["icons/icon.ico"]` |

Preview identity is deliberately separate (`productName: "Kirea Studio Preview"`,
`mainBinaryName: "kirea-studio-tauri-preview"`, identifier
`com.kaellabsstudio.kirea.rust-preview`) so a test install can never clobber the
packaged Electron install that lives on this machine (`%LOCALAPPDATA%\Programs\Kirea
Studio` + `Kirea Studio.lnk` + a GUID-keyed HKCU uninstall entry — electron-builder
does NOT key it by `com.kireastudio.desktop`; the cycle harness discovers it by
DisplayName). At cutover, flipping `productName` to `Kirea Studio` is the intended
path — the template then overwrites the Electron `.lnk` files on its first fresh
install.

## NSIS flags the updater uses

`spawn_installer` in `src-tauri/src/update_service.rs` runs
`Setup.exe /UPDATE /S`:

- `/S` is the NSIS engine's built-in silent switch — honored by both the
  electron-builder template and Tauri's template regardless of script content.
  (`/SILENT` is understood by neither; the first mirror revision used it and was
  corrected from the template evidence.)
- `/UPDATE` is parsed in Tauri's `.onInit` (`GetOptions $InstallerArgs "/UPDATE"`)
  and natively by electron-builder's template. In Tauri's template update mode
  suppresses shortcut (re)creation and auto-closes, matching the intended
  silent-upgrade UX.

## Building + verifying locally

```
cd src-tauri
node ../node_modules/@tauri-apps/cli/tauri.js build --bundles nsis ^
  --config "{\"build\":{\"beforeBuildCommand\":\"node ./node_modules/vite/bin/vite.js build\"}}"
# second, newer build for the upgrade-cycle proof:
node ../node_modules/@tauri-apps/cli/tauri.js build --bundles nsis ^
  --config "{\"version\":\"1.1.2\",\"build\":{\"beforeBuildCommand\":\"node ./node_modules/vite/bin/vite.js build\"}}"
```

(space/`&` paths break npm shims on this machine, hence the direct CLI path.)

Then:

- `node scripts/verify-installer-native.mjs` — 22 checks, all passing on the real
  installers (2026-12-21): silent install → layout asserts (install dir, the
  productName-keyed HKCU entry, shortcut targets, bundled training adapter) →
  launch installed exe over CDP (bridge idle at 1.1.1) → replay the exact updater
  spawn `/UPDATE /S` with v1.1.2 (registry version bump in place with the quoted
  `InstallLocation`, shortcut targets preserved — mtimes legitimately change, see
  the table — preference bytes preserved, GUID-keyed Electron registry entry,
  desktop `.lnk` and install dir untouched) → silent uninstall → the install dir
  is polled until gone (the WebView2 `EBWebView` tree the launched app creates
  can outlive the uninstaller's return) → app-data retention + zero residue. The
  script refuses to run if a preview install pre-exists.
- `node scripts/verify-update-native.mjs` (31 checks, all passing 2026-12-21) —
  pass D now proves the updater
  success path end to end against a loopback feed seam
  (`KIREA_UPDATE_FEED_BASE_URL`, honored only for bare http(s) loopback origins):
  `latest.yml` produced by the real generator → `available` → streamed download
  of the real installer bytes → sha512 verify → `downloaded` at 100 %, plus the
  tampered-hash arm landing in the integrity bucket with the payload discarded.

## Feed generation

```
node scripts/make-update-feed.mjs --file "src-tauri/target/release/bundle/nsis/Kirea Studio Preview_1.1.1_x64-setup.exe" --out latest.yml
```

Emits electron-builder's exact shape (flat `version`/`path`/`sha512` +
`files:[{url,sha512,size}]` + quoted `releaseDate`, base64 sha512) which
`parse_latest_yml` consumes; names with spaces are percent-encoded when a
`--base-url` is supplied (relative `path:` values are encoded at join time in
Rust). Pass D round-trips the real generated file through the real parser.

## Documented CI runbook (NOT activated)

Intended flow when shipping a Tauri release — nothing here runs automatically:

1. Build the installer on a Windows runner with the commands above.
2. `gh release create v<version> --draft --repo kaelharris/kirea-studio` and
   upload **both** the renamed Setup exe and a generated `latest.yml`
   (`--base-url` omitted so `path:` stays a bare asset name).
3. A maintainer reviews the draft and publishes (or marks prerelease) — the
   existing GitHub draft gate mirrors `electron-builder.yml`'s
   `publish.releaseType: draft`.
4. From then on the shipped updater finds the feed automatically; old
   Electron-installed users keep receiving Electron `latest.yml` feeds until
   the cutover release, which must carry a higher version than both lines.

Remaining known limits after this slice: the `/UPDATE /S` success path is proven
against a loopback feed, not a real GitHub release (no asset was ever uploaded);
the WebView2 bootstrapper is embedded but the Evergreen runtime itself is only
exercised on this dev box; `--force-run` (electron-builder) has no Tauri
counterpart, so an updated Tauri build does not relaunch itself.
