# Image Smithy

**Convert, shrink and clean up many pictures at once.** For macOS, Windows and Linux, in English and German.

![Image Smithy](assets/screenshot.webp)

## What it does

- Reads PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, DNG, HEIC and JPEG XL. Writes WebP, AVIF, JPEG, PNG
  and JPEG XL (Advanced).
- Removes the place, camera and other data stored in photos, unless told to keep them.
- Fits pictures under a file size or a longest edge, and finds near-duplicates.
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

**Duplicates** finds photos that are almost the same, so the extra ones can be left out.

## Privacy

Everything happens on the computer; nothing is uploaded. If **Tell me about new versions** is turned on (it is off at first), the app asks GitHub once per start whether there is one.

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
the workflow only builds and keeps the files for a few days, without a release.

## License

Copyright © 2026 JustSomeInu. Free software under the [GNU General Public License](LICENSE), version 3 or
later. It comes without any warranty.
