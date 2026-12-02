# BELAWO Desk branding checklist

BELAWO Desk is a rebranded RustDesk 1.5.3 (AGPL-3.0, see `LICENSE`). The first iteration only changes
names, server and updater behaviour; **all icons and logos are still the stock RustDesk placeholders**.
This file lists every asset that has to be replaced once the BELAWO logo exists.

## Names (already applied)

| What | Value | Where |
| --- | --- | --- |
| Internal app name (`APP_NAME`) | `BELAWO-Desk` | `libs/hbb_common/src/config.rs` |
| Executable | `BELAWO-Desk.exe` | renamed from `rustdesk.exe` in `.github/workflows/belawo-windows.yml` |
| Display name in file properties | `BELAWO Desk` | `flutter/windows/runner/Runner.rc`, `Cargo.toml`, `libs/portable/Cargo.toml` |

The internal name must not contain spaces (service name, `taskkill /IM`, `reg add HKCR\.<name>` and
`sc create <name>` are built as unquoted cmd strings, and `validate_install_app_name()` in
`src/platform/mod.rs` rejects anything except letters, digits, `-` and `_`).
UI texts replace the word "RustDesk" with the internal name at runtime (`src/lang.rs`), so the UI shows
`BELAWO-Desk` until a separate display-name mapping is added.

## Windows icons (needed for the current build)

| Path | Format / size | Used for |
| --- | --- | --- |
| `flutter/windows/runner/resources/app_icon.ico` | ICO, currently 1 image 48x48 (PNG). Provide 16, 24, 32, 48, 64, 128, 256 | Icon of the Flutter runner exe (`BELAWO-Desk.exe`, taskbar, Explorer) via `Runner.rc` |
| `res/icon.ico` | ICO, currently 16, 32, 48, 64, 128 (add 256) | Icon of `librustdesk.dll`/`build.rs`, **the portable single-file exe** (`libs/portable/build.rs`), MSI product icon (`res/msi/preprocess.py` copies it to `Package/Resources/icon.ico`; shown in Add/Remove Programs) |
| `res/tray-icon.ico` | ICO, 32x32 | System tray icon (`src/tray.rs`, `include_bytes!`) |
| `flutter/assets/icon.svg` | SVG | In-app logo fallback (`loadIcon()` in `flutter/lib/common.dart`) |
| `res/icon.png` | PNG 1024x1024 | Master source for the generated icons (`res/gen_icon.sh`) |
| `res/32x32.png`, `res/64x64.png`, `res/128x128.png`, `res/128x128@2x.png` (256x256) | PNG | Linux/deb/rpm icons and `Cargo.toml` `[package.metadata.bundle]` |

Optional runtime overrides that need **no rebuild** (custom-client mechanism; files are placed in
`data/flutter_assets/assets/` next to the exe, `is_custom_client()` is true for BELAWO-Desk):

| File | Size | Used for |
| --- | --- | --- |
| `icon.ico` | multi-size ICO | Shortcut / uninstall-entry icon (`get_custom_icon()` in `src/platform/windows.rs`) |
| `icon.png` | 128x128 or larger PNG | In-app icon, tray dialogs (`src/tray.rs`, `loadIcon()`) |
| `logo.png`, `logo_light.png`, `logo_dark.png` | max 300x60 px PNG | Logo banner on the main window (`loadLogo()` in `flutter/lib/common.dart`) |

## Installer (MSI) artwork

Optional files in `res/msi/Package/Resources/` (picked up automatically by `res/msi/preprocess.py`,
`gen_custom_dialog_bitmaps()`):

| File | Size |
| --- | --- |
| `WixUIBannerBmp.bmp` | 493x58 BMP |
| `WixUIDialogBmp.bmp` | 493x312 BMP |
| `WixUIExclamationIco.bmp`, `WixUIInfoIco.bmp`, `WixUINewIco.bmp`, `WixUIUpIco.bmp` | 32x32 (optional) |

`res/msi/Package/License.rtf` is rewritten by `preprocess.py` for non-stock app names; keep the AGPL
text and upstream copyright notices.

## Other platforms (not built in this iteration, listed for completeness)

| Path | Format / size |
| --- | --- |
| `flutter/macos/Runner/AppIcon.icns` | ICNS (16-1024) |
| `res/mac-icon.png` | PNG 1024x1024 |
| `res/mac-tray-dark-x2.png`, `res/mac-tray-light-x2.png` | PNG 60x60 / 48x48 (template images) |
| `flutter/android/app/src/main/res/mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher.png`, `ic_launcher_round.png`, `ic_launcher_foreground.png`, `ic_stat_logo.png` | PNG 48/72/96/144/192 (launcher), notification icon per density |
| `fastlane/metadata/android/en-US/images/icon.png` | PNG 512x512 |
| `flutter/ios/Runner/Assets.xcassets/AppIcon.appiconset/*.png` | PNG 20-1024 (see `Contents.json`) |
| `flutter/ios/Runner/Assets.xcassets/LaunchImage.imageset/LaunchImage*.png` | PNG @1x/@2x/@3x |
| `res/logo.svg`, `res/logo-header.svg`, `res/scalable.svg`, `res/design.svg`, `res/rustdesk-banner.svg` | SVG (Linux/web/readme artwork) |
| `src/ui/*` (Sciter UI, not used by the Flutter build) | SVG/PNG inline assets |

## Texts that still say RustDesk (decide later)

* `flutter/lib/**`: links to `https://rustdesk.com/...` (privacy policy, pricing, download, website) in
  `common.dart`, `desktop/pages/{connection_page,desktop_home_page,desktop_setting_page,install_page}.dart`,
  `mobile/pages/*`.
* `libs/hbb_common/src/config.rs`: `LINK_DOCS_HOME`, `LINK_DOCS_X11_REQUIRED` (docs links).
* `src/lang/*.rs`: texts containing "RustDesk" are auto-replaced by the app name at runtime.
* File names that stay `rustdesk`: `librustdesk.dll` (loaded by the runner), `RuntimeBroker_rustdesk.exe`
  (privacy-mode helper), `rustdesk-portable-packer.exe` (intermediate build artifact).
* Publisher in the MSI (`--manufacturer`, default "Purslane Tech Pte. Ltd.") is overridden to "BELAWO" in CI.
