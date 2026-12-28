# Image Smithy

## Project Overview
Image Smithy is a high-speed, offline-first batch image converter, compressor, resizer, and metadata stripper built with **Rust + Tauri v2** and **React + TypeScript**. It follows an industrial dark-mode desktop design with a persistent **`SIMPLE | ADVANCED`** mode switch, pure-Rust multi-core encoding (zero external CLI dependencies), live visual before/after compression previews, and automated cross-platform release builds.

## Tech Stack
- **Backend (Rust 2021 + Tauri v2):**
  - `image`: Decoding (PNG, JPEG, WebP, GIF, BMP, TIFF, ICO; HEIC via `heifer`) and high-quality resampling (`Lanczos3`, `CatmullRom`, `Triangle`, `Nearest`).
  - `rawloader` + `imagepipe`: Pure-Rust DNG raw decoding and development (demosaic, white balance, color matrix); the raw's own orientation is applied during development, so DNGs skip the EXIF orientation bake. DNG is read-only: `Original` output for DNG is JPEG.
  - `heifer`: Pure-Rust HEIC decoding (iPhone photos). The decoder applies the HEIF rotation/mirror boxes, so HEICs skip the EXIF orientation bake; EXIF and the ICC profile (Display P3) are read from the container. HEIC is read-only: `Original` output for HEIC is JPEG.
  - `jxl-oxide` (reading) + `jixel` (writing): Pure-Rust JPEG XL (`imaging/jxl.rs`). EXIF and ICC are handed to the encoder instead of being embedded afterwards; with a profile the values are coded as they are (YCbCr), not as sRGB. The encoder is young, so every result is decoded again and compared before it is used (`jxl::verify`). `Remove Metadata Only` keeps only the boxes that hold the picture. `jixel` needs Rust 1.94.
  - `ravif` + `rgb`: Pure-Rust multi-threaded AVIF encoding (`8-bit` and `10-bit`).
  - `webp`: WebP lossy and lossless encoding.
  - `jpeg-encoder`: Pure-Rust JPEG encoding with configurable chroma subsampling (`4:4:4`, `4:2:2`, `4:2:0`) and progressive scans.
  - `oxipng`: Pure-Rust lossless PNG optimization.
  - `img-parts` + `kamadak-exif`: Reading and selectively preserving/stripping EXIF, GPS, XMP, and ICC color profiles without unnecessary re-decoding.
  - `rayon` + `walkdir`: Parallel batch execution across all CPU cores and recursive folder ingestion.
  - `serde` / `serde_json`: Typed IPC payloads.
  - `arboard`: Reading copied pictures and files from the clipboard (X11, Wayland, macOS, Windows). The webview's own paste event gives no file paths.
- **Frontend (React 18 + TypeScript + Vite + Tailwind CSS):**
  - `@tanstack/react-virtual`: Virtualized queue table capable of handling 5,000+ dropped images smoothly.
  - `lucide-react`: Crisp 1.5px stroke monochrome icons.

## Architecture & Image Pipeline Constraints
1. **Zero External Dependencies:** Use pure-Rust / statically linked crates only (`ravif`, `oxipng`, `jpeg-encoder`, `webp`). Do not shell out to `ffmpeg`, `magick`, or `cwebp`.
2. **Mandatory EXIF Orientation Baking:** Smartphone photos often store rotation in EXIF Orientation tags (`2`–`8`). Always inspect EXIF orientation on decode and apply the pixel rotation/flip *before* stripping EXIF metadata so portrait images never save sideways. Per-image edits (hide, then straighten, then crop, then rotate, then mirror) apply to those upright pixels, before the resize. The order is: orientation, hide, straighten, crop/rotate/mirror, resize, adjust, watermark, encode.
3. **Non-Blocking Parallel Execution:** Run batch conversions inside `tokio::task::spawn_blocking` backed by a `rayon` thread pool. Emit throttled progress updates (`batch://progress`, max every `80ms`) and support clean cancellation via an `AtomicBool` abort flag.
4. **Live Debounced Single-Image Preview:** Provide an IPC command `preview_encode(path, edit, settings, watermark_text)` that encodes a single selected image in memory and returns the encoded buffer/base64, exact output byte count, and encoding duration (`ms`) so the UI can render an interactive before/after split preview.
5. **Non-Destructive Output Defaults:** Never overwrite source files silently. Default output to a sibling subfolder (`./img-forge-out/`) or user-chosen destination directory, with explicit collision policy (`Rename`, `Skip`, `Overwrite`).
6. **Pasted Pictures:** A picture on the clipboard is saved as `pasted-<local time>.png` in the app's cache folder (`clipboard.rs`), as everything downstream reads files. Without a chosen output folder it is converted into `Pictures/img-forge-out/` (`BatchItem.out_dir`). Working copies are removed when the app closes or, after a crash, at the next start; a lock file per running app protects those in use. Only `pasted-*.png` files in those folders may ever be deleted.
7. **Colour Profiles:** An ICC profile is embedded only when its colour space matches the pixels written (`metadata::icc_matches`): RGB, or grey for greyscale PNGs.

8. **Adjustments (`imaging/adjust.rs`):** `EncodeSettings.adjust` for the batch, `Edit.adjust` for one image instead of it. With everything neutral the output bytes are the same as without the feature. Lookup tables with a shoulder never clip pixels that were not clipped before; alpha is untouched. `auto` measures first and does nothing to good pictures, drawings and screenshots; it corrects a colour cast by 5% at most and only when near-grey pixels agree on it.
9. **Watch Folder (`watch.rs`, off until chosen):** looks every 2 s, takes a file after 10 s without change, skips what was there at the start and everything the app wrote itself. The folder may vanish and return. Such batches wait for a running one and never trigger the "When finished" actions.
10. **When Finished (`lib/finish.ts`):** the decision is pure and tested; sleep only after a batch without failures or cancelled images, after a 30 s countdown that ends as soon as anything new starts. Never call `suite::sleep_now` in a test.
11. **Error Reports (`report.rs`):** English, made locally, only copied by the user. Paths and file names are replaced; the facts in `lib/report.ts` hold no names, folders or watermark text.
12. **Languages (`lib/i18n.ts`):** every text the user sees goes through `t("English")`, `tn` for one/many, or `msg` for constants translated later. German is in `lib/de.ts`; backend messages stay English in Rust and are recognized in `lib/messages.ts`. `npm test` fails on missing, unused or mismatching entries. Numbers and dates go through `lib/format.ts`; stored settings and error reports do not depend on the language.
13. **Opened Files (`desktop.rs`):** from the file manager, the command line or a second start; they wait while a batch runs. `fileAssociations` in `tauri.conf.json` must match `SUPPORTED_EXTENSIONS` (tested). `suite.rs` is shared between several apps and copied unchanged: do not edit it here. `send_to` passes on only files this app converted (`AppState.made`), only to PDF Smithy, and only if it opens all of them.

14. **Copy Text (`ocr.rs`, the same file in Record Smithy; keep both the same):** the models of PDF Smithy, downloaded into the cache folder `forge-suite/ocr` for all apps and checked by SHA-256, and only after the user agreed (`copy_text` fails with code `download` until then). Only the operators the two models need are linked (`op_registry!`): a new model may need more. The picture is read with its edits, so hidden and cropped parts are left out. `cargo test --release --lib -- --ignored reads_a_real_picture` tries it on the file in `OCR_PICTURE`.

## UI / UX Design System (Strict Industrial Dark Mode)
- **Color Palette:**
  - App Background: `#0B0D10`
  - Panel / Surface: `#12151B`
  - Hover / Selected Row: `#1A1F29`
  - Borders: `#1F242E` (`1px solid`)
  - Primary Text: `#E6EAF0`
  - Secondary / Muted Text: `#98A2B1`, hints `#717C8C`
  - Accent (Active Controls): `#38BDF8`
  - Status Healthy / Size Saved: `#10B981`
  - Status Warning (Size Increased / GPS Detected): `#F59E0B`
  - Status Error: `#EF4444`
- **Typography & Density:**
  - Use `JetBrains Mono` / monospace with `font-variant-numeric: tabular-nums` for dimensions (`3840×2160`), file sizes (`4.82 MB → 412 KB`), savings percentages (`-91.4%`), quality numbers, and encoding timers.
  - Use `Inter` / system-ui for labels and controls.
  - `4px` border radii for controls and `6px` for panels, no text under `11px`, zero decorative gradients, zero drop shadows, compact `36px` queue rows with crisp `28×28` square thumbnails.

## Functional Modes (`SIMPLE` vs `ADVANCED`)
The top toolbar includes a persistent segmented toggle switching between **`SIMPLE`** and **`ADVANCED`** views while preserving the active file queue.

### Top Toolbar (Always Visible)
- `Add Files`, `Add Folder`, `Paste`, `Duplicates`, `Clear Queue` buttons (plus full-window drag-and-drop support for files and nested directories).
- Quick Preset dropdown (`Web Optimized (WebP 80)`, `Maximum Compression (AVIF 65)`, `Social / Email 1080p (JPEG 82)`, `Lossless PNG Shrink`, `Remove Metadata Only`), plus the user's own named presets (saved encoder and resize settings, stored in `config.json` as `user_presets`) with inline save / replace / delete.
- Output Directory selector + `Open Output Folder` button.
- `SIMPLE | ADVANCED` segmented toggle.
- Keyboard shortcuts (`lib/shortcuts.ts`): `Ctrl/Cmd+O` add files, `Ctrl/Cmd+Shift+O` add folder, `Ctrl/Cmd+V` paste a picture or copied files (text fields still get text), `Ctrl/Cmd+Enter` convert, `↑`/`↓` move the queue selection, `Ctrl/Cmd+A` select every image, `Delete` remove the selected images from the queue, `Ctrl/Cmd+Z` undo the last crop or rotation.

### Near-Duplicates
- `Duplicates` compares the queued files (not their queue edits) and shows groups of copies: resized, re-compressed, converted, slightly brighter, turned by EXIF. Each group suggests the best one (most pixels, then format, then compression); every other member matches that one directly.
- It never touches files and removes nothing by itself: the user takes the marked images out of the queue, with undo.
- `imaging/duplicates.rs` compares block by block at `Strict` / `Normal` / `Loose`; changing the sensitivity reuses the signatures. Nearly blank images match only when their pixels are identical. Another shot of the same scene, a crop, or a copy turned without EXIF is not a match.

### 1. Simple Mode (Default — Fast Batch Conversion)
- **Dropzone & Virtualized Batch Queue:** Displays thumbnail, filename, source format + dimensions, metadata privacy badge (`GPS`, `EXIF`, `Clean`), original size → output size (`-XX%`), and status pill. Clicking a column title sorts the queue (reverse, then back to added order); `{index}` follows the visible order. `Ctrl/Cmd`-click and `Shift`-click select more rows; edited images carry a crop mark.
- **Streamlined Control Strip:**
  - **Format:** `WebP` | `AVIF` | `JPEG` | `PNG` | `Original` (`JXL` only in Advanced)
  - **Quality:** Segmented quick-picks (`Web 75`, `Balanced 82`, `High 92`, `Lossless`) + `1–100` slider, plus a `Fit under … KB` target file size (off by default): lossy WebP / AVIF / JPEG outputs binary-search the highest quality, up to the chosen one, that stays under the limit (metadata included, never below quality 10). Files that still don't fit are written and flagged.
  - **Max Size:** `Original` | `3840px` | `2560px` | `1920px` | `1280px` | custom max edge (preserves aspect ratio, never upscales).
  - **Privacy Toggle:** `Remove location & camera data` (enabled by default; displays count of queued images containing GPS coordinates).
  - **Auto improve:** off by default.
- **Action Footer:** Aggregate size counter (`Input Total → Output Total | Saved XX MB`), **`Convert Batch`** / **`Cancel`** button, and a `Keep original if smaller` toggle (copies original if re-encoding increases file size).

### 2. Advanced Mode (Visual Inspector & Fine Tuning)
- **Interactive Before / After Split-Screen Viewer:**
  - Selecting any queued image renders a draggable vertical comparison slider (`Original` vs. `Encoded Preview`) with zoom controls (`Fit`, `100%`, `200%`, `400%`), pan support, and real-time byte-size + encode-time readout.
- **Crop & Rotate (per image, never saved to disk):**
  - Tools above the viewer: crop (`Free`, original ratio, `1:1`, `4:3`, `3:2`, `16:9`, either way up, or typed pixels), rotate in 90° steps, flip, straighten (±15° in tenths, cut to the largest area of the same shape without empty corners; `straighten.rs`, mirrored by `straightSize`), hide (boxes made squares, blur or black), undo and reset. A crop or rotation can be copied to the selected images or to all; hidden areas only when ticked, and they are added to those already there.
  - Hidden areas (`hide.rs`, `HideOverlay.tsx`) must stay unrecoverable: at most 6×3 averages per box and none under 8 px, blur is made from the same averages. They are stored on the upright source as fractions plus an angle, so they stay put under crop, rotation, flips and straightening; `frontend/tests/hidden.json` checks both sides against the same boxes. An image with one is always re-encoded, never replaced by its original, and loses EXIF previews, maker notes and XMP (`hidden_areas_never_leak`).
  - Preview, resize, target file size, `{w}`/`{h}` and the batch all work on the edited image. `Remove Metadata Only` re-encodes edited files (quality 95 or higher) and `Keep original if smaller` never swaps an edited or watermarked image for its original. Kept EXIF loses its thumbnail and maker note, which would show the uncropped picture.
- **Granular Encoder Parameters:**
  - **AVIF:** Speed/effort (`1` slowest/smallest – `10` fastest), bit depth (`8-bit` / `10-bit`).
  - **JPEG:** Chroma subsampling (`4:4:4`, `4:2:2`, `4:2:0`), progressive scan toggle.
  - **PNG:** `oxipng` optimization preset (`0` fast – `6` max compression).
  - **WebP:** Lossy vs. Lossless mode.
- **Watermark (off by default, saved with presets):**
  - One line of text or a PNG logo on every output, with a 3×3 position grid, size (% of the width), opacity and margin (% of the shorter side), blended in after the resize. Once set up, Simple mode shows a chip to turn it on or off.
  - The frontend draws the text to a PNG (`lib/watermark.ts`, bundled Inter plus the system's fallback fonts); Rust only scales and blends. A missing or unreadable logo stops the batch before anything is written. The `Remove Metadata Only` preset turns the watermark off.
- **Metadata & Color Profile Inspector:**
  - Collapsible panel listing detected EXIF tags (Camera, Lens, GPS coordinates, Software) and ICC profile name.
  - Granular toggles: `Preserve ICC Color Profile`, `Strip GPS Only` vs. `Strip All Metadata`.
- **Resize & Output Naming Engine:**
  - Resampling filter (`Lanczos3`, `CatmullRom`, `Triangle`, `Nearest`), `Allow Upscaling` checkbox, exact `Width × Height` or `Scale %` modes.
  - Filename template builder supporting `{name}`, `{ext}`, `{w}`, `{h}`, `{q}`, `{index}` (`{q}` is the quality actually used) with live preview of the resulting filename, plus collision behavior (`Rename _1`, `Skip`, `Overwrite`).

## Repository & CI Standards
- **File windows and questions:** `tauri-plugin-dialog` is built with `xdg-portal`, so Linux shows the desktop's own file window (KDE, GNOME…); give each one a `title`. Never ask questions with the plugin's `ask`/`message`: on Linux they need `zenity` and answer Cancel without it.
- Structure Rust modules cleanly under `src-tauri/src/`:
  - `imaging/` (`probe.rs`, `orientation.rs`, `edit.rs`, `hide.rs`, `straighten.rs`, `duplicates.rs`, `metadata.rs`, `encoder.rs`, `watermark.rs`, `adjust.rs`, `heic.rs`, `jxl.rs`, `raw.rs`, `pipeline.rs`)
  - `commands.rs` (Tauri IPC commands)
  - `clipboard.rs` (pasting, working copies of pasted pictures)
- Releases (`.github/workflows/release.yml`): pushing a tag `v<version>` that equals the version in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml` builds exactly one file per system into a draft: `Image-Smithy_<version>_aarch64.dmg`, `Image-Smithy_<version>_x64-setup.exe` (NSIS, per user) and `Image-Smithy_<version>_amd64.AppImage`. The publish job adds `SHA256SUMS.txt` and publishes only when every build succeeded. Smithy Hub finds the files by the ends of these names, so do not change them or add other kinds of installers. A manual run only builds and tests; it keeps nothing.
- Verify zero compiler warnings and clean TypeScript builds (`cargo check` and `npm run build`) and passing tests (`cargo test` and `npm test`) at every milestone.
- `update.rs` is the same file in all seven apps: it asks GitHub once per start for the newest release (setting `update_notice`) and only shows a button that opens the download page. Errors stay silent; nothing is downloaded. It is off by default here, because this app works offline.
- The accent color is the one of the icon (`assets/icon.svg`). Every app has its own color; the icon style is shared.
- The app was called `img-forge` before 1.0. That name stays inside: package and program name, identifier, settings folder, stored keys and the id in `forge-suite`. Changing any of them loses people's settings or breaks "Send to" and Smithy Hub.
- `NEWS.md` says what is new in the next version, in English under "New" and in German under "Neu", one short line each, for people who are not technical. It becomes the start of the release notes, and Smithy Hub shows it before an update, up to the "end of news" line. Empty both lists after a release.
