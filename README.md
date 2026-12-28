# Image Smithy

**Convert, shrink and clean up many pictures at once.** For macOS, Windows and Linux, in English and German.

English · [Deutsch](README.de.md)

![Image Smithy](assets/screenshot.webp)

## What it does

- Reads PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, DNG, HEIC and JPEG XL. Writes WebP, AVIF, JPEG, PNG
  and JPEG XL (Advanced).
- Removes the place, camera and other data stored in photos, unless told to keep them.
- Fits pictures under a file size or a longest edge, and finds near-duplicates.
- **Copy text** takes the words out of a picture, ready to paste: English, German and other languages in Latin letters.
- "Auto improve" gently corrects dull, dark or color-cast pictures and leaves good ones alone.
- Advanced: before/after view, crop, rotate and straighten, hide faces and number plates, brightness, contrast, white balance and sharpness
  for all pictures or one, watermark, file name patterns, a watched folder, and what happens when
  everything is finished (sound, open the folder, sleep).
- Speaks English and German (at the top right).

Originals are never overwritten. Results go to a folder `img-forge-out` next to them, or to a folder
of your choice.

## Download

Take the file for your system from the [latest release](https://github.com/JustSomeInu/image-smithy/releases/latest). Everything the app needs is included.

| System | File |
| --- | --- |
| macOS (Apple chip) | `Image-Smithy_<version>_aarch64.dmg` |
| Windows (64-bit) | `Image-Smithy_<version>_x64-setup.exe` |
| Linux (64-bit) | `Image-Smithy_<version>_amd64.AppImage` |

[Smithy Hub](https://github.com/JustSomeInu/smithy-hub/releases/latest) installs and updates all Smithy apps in one place.

To check a download, put `SHA256SUMS.txt` from the same page next to it and run
`sha256sum -c --ignore-missing SHA256SUMS.txt` (macOS: `shasum -a 256 -c --ignore-missing SHA256SUMS.txt`).
On Windows, compare the result of `Get-FileHash <file>` in PowerShell with the list.

### First start

The apps are not signed with a paid certificate, so macOS and Windows warn once.

- **macOS:** open the app and close the warning. Then go to **System Settings → Privacy & Security**,
  scroll down to the note about Image Smithy and choose **Open Anyway**.
- **Windows:** when SmartScreen appears, choose **More info**, then **Run anyway**.
- **Linux:** make the `.AppImage` executable (file properties, or `chmod +x`) and start it.

### Updating

Install the new version over the old one: run the new `-setup.exe`, replace the app in
Applications, or swap the `.AppImage`. Settings are kept.

## How to use it

1. Add pictures or whole folders: drop them, use the buttons, or paste one from the clipboard.
2. Choose a format and a quality, or a preset. **Fit under** keeps every picture below a size in KB.
3. Leave **Remove location & camera data** on if the pictures will be shared.
4. Click the output path to choose a folder, then press **Convert batch**.
5. **Send to PDF Smithy** then opens the converted pictures there as pages. It appears for JPEG and PNG, when PDF Smithy is installed and has been opened once.

**Copy text**: click the text symbol next to a picture in the list, or use the button above the preview in
Advanced. Cropped and hidden parts are left out. The first time, the text recognition is downloaded (10 MB, shared by the Smithy apps).

**Duplicates** finds photos that are almost the same, so the extra ones can be left out.

## Settings explained

**Simple** has everything for a quick conversion. **Advanced** shows the picture before and after, with all fine settings.

### Simple

| Setting | What it means |
| --- | --- |
| Preset | Ready-made settings: **Web Optimized**, **Maximum Compression**, **Social / Email 1080p**, **Lossless PNG Shrink** and **Remove Metadata Only**. Your own can be saved too. |
| Format | **WebP** (at first) is small and opens in all current browsers. **AVIF** is smaller and slower. **JPEG** opens everywhere. **PNG** loses nothing and suits drawings and screenshots. **Original** keeps each file's format. |
| Quality | **Web** (75), **Balanced** (82), **High** (92), or any number up to 100. Lower means smaller. **Lossless** changes no pixel. |
| Fit under … KB | Lowers the quality of each picture until it is small enough. Empty means off. |
| Max Size | The longest edge in pixels. Smaller pictures are never enlarged. |
| Remove location & camera data | Removes place, date, camera and similar data. On at first. |
| Auto improve | Gently corrects dull, dark or color-cast pictures. Off at first. |
| Keep original if smaller | If converting made a file larger, the original is copied instead. On at first. |

### Duplicates

**Strict** finds only copies that look the same, **Normal** also finds more compressed or slightly changed ones,
**Loose** also stronger edits. Pictures are only taken off the list, never deleted.

### Advanced: one picture

| Setting | What it means |
| --- | --- |
| Crop | Cut to a free shape, a ratio such as 16:9, or exact pixels. |
| Rotate, flip, Straighten | Turn by 90°, mirror, or level a slanted photo by up to 15°. |
| Hide | Boxes over faces, number plates or text: **Pixelate**, **Blur** or **Black**. Black is the safest for text. |
| Copy | Passes the crop, rotation, colors or hidden areas on to other pictures. |

### Advanced: panels

| Setting | What it means |
| --- | --- |
| Re-encode pixels | For the format Original. Switched off, only the metadata is rewritten and the picture stays as it is. |
| AVIF speed, bit depth | Slower makes smaller files. **10-bit** gives smoother color gradients. |
| JPEG chroma subsampling | **4:2:0** (at first) is smallest, **4:4:4** keeps fine colored detail sharp. |
| Progressive | JPEGs appear coarse first and then sharpen while loading. |
| PNG optimization | From **0** (fast) to **6** (smallest). The picture stays the same. |
| WebP mode | **Lossy** is small, **Lossless** changes nothing. |
| JXL | JPEG XL: small and good, but few programs open it yet. |
| Resize | By longest edge, by width and height, or in percent. **Allow Upscaling** also enlarges. |
| Resampling filter | How pixels are recalculated. **Lanczos3** is the sharpest, **Nearest** suits pixel art. |
| Adjust | Brightness, contrast, warmth, tint and sharpness, for all pictures or **Only this one**. Double-click resets a slider. |
| Watermark | Text or a PNG logo on every picture, with position, size, opacity and margin. |
| Metadata policy | **Strip All**, or **Strip GPS Only** to keep the camera data. **Preserve ICC Color Profile** keeps colors right and is on at first. |
| Filename template | Builds names from `{name}`, `{ext}` (old file type), `{w}` and `{h}` (size), `{q}` (quality) and `{index}` (number). |
| If the file exists | **Rename** adds a number, **Skip** leaves it out, **Overwrite** replaces an earlier result. Originals are never overwritten. |
| Watch folder | Converts new pictures in a folder with the current settings. |
| When finished | Play a sound, open the folder, or put the computer to sleep. All off at first. |
| Updates | **Tell me about new versions** is off at first. |

## Privacy

Everything happens on the computer; nothing is uploaded. The text recognition for **Copy text** is downloaded once, after a question. If **Tell me about new versions** is turned on (it is off at first), the app asks GitHub once per start whether there is one.

## For developers

### Develop

```bash
npm install
npm run tauri dev
npm test && npm run build
cd src-tauri && cargo test && cargo clippy --all-targets -- -D warnings
```

### Releases

Set the version in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, commit, and push the tag `v<version>`.
`.github/workflows/release.yml` stops if the two do not match. It builds the three files into a draft,
adds `SHA256SUMS.txt` and publishes the release once every build has succeeded. Started by hand,
the workflow only builds and tests; it keeps nothing.

## License

Copyright © 2026 JustSomeInu. Free software under the [GNU General Public License](LICENSE), version 3 or
later. It comes without any warranty.

The models behind **Copy text** are downloaded once, on first use, and are not part of the app: `ocrs` text detection (https://github.com/robertknight/ocrs) and PaddleOCR PP-OCRv5 Latin recognition (https://github.com/PaddlePaddle/PaddleOCR, Apache License 2.0, ONNX version from https://huggingface.co/monkt/paddleocr-onnx).
