# Rust Migration Rollback Plan

**Status:** Phase 0 policy; rollback and upgrade behavior have not yet been implemented or tested.

## Non-negotiable safety rule

Until Tauri data compatibility is proven, the Tauri build must not open the user's live SQLite database or write into the existing Kirea profile. Use disposable profiles and verified copies for development and qualification. Do not delete, rename, move, or overwrite existing model directories, generated images, runtime installs, or the Electron profile.

## Rollback levels

1. **Development/test failure:** stop the Tauri build and return to the Electron app on the migration branch or baseline `main`. Keep the Electron source, its build scripts, and release pipeline intact.
2. **Tauri preview failure before data cutover:** uninstall/close only the Tauri preview and relaunch the existing Electron 1.1.1 installation. Do not alter `%APPDATA%\ai-image-studio-desktop`.
3. **Failure after an approved data migration:** stop both app processes; preserve the failed Tauri database and logs for diagnosis; restore the pre-migration SQLite backup using SQLite's backup/restore procedure; verify `PRAGMA quick_check`; then launch Electron and verify settings, library records, jobs, and expected files. Never restore only the main database file while an uncheckpointed WAL exists.
4. **Installer/updater failure:** use the explicitly tested rollback installer/package path. Preserve the existing user-data directory and downloaded models. Do not assume Electron and Tauri updater feeds or signatures are compatible.

## Required safeguards before any real-user cutover

- Record the exact source app version, database schema version, and file hashes without exposing credentials.
- Close the application and active downloads/training/generation jobs cleanly.
- Create a SQLite-consistent backup with the SQLite backup API (or an equivalent verified checkpoint-and-backup procedure); include required non-database state only after inventorying it.
- Run integrity checks and migration tests on a copy, including reopen with Electron 1.1.1.
- Keep the original data untouched until migrated behavior, rollback, and application upgrade are qualified.
- Use an explicit, reviewed migration consent/UX if credentials or settings cannot be carried forward. Never silently erase or decrypt credentials.
- Test install, upgrade, uninstall, update signature verification, and rollback in disposable Windows profiles before touching a user's normal installation.
- Document which application owns the common install path and update feed; prevent accidental parallel installs. This requires a tested transition design, not just a changed product name.

## Current recovery reference

The verified baseline is commit `3d336a9` on `main`, and the published Electron release is [Kirea Studio v1.1.1](https://github.com/kaelharris/kirea-studio/releases/tag/v1.1.1). Its installer SHA-256 is `749ac1fdbdb7c8b22944c89c946eb930436e50f7aa86e940e0c2caf64193c338`. This identifies the known baseline artifact; no Tauri rollback package exists yet.

Keep the original MIT and third-party license notices with both applications. Do not publish a release or change the existing updater channel as part of development qualification.
