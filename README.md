# CODRAR

[Português](README.pt-BR.md)

A native Windows archive manager for **Call of Duty: World at War, Black Ops and Black Ops II** packages. It browses, previews, extracts and edits `.ff`, `.iwd`, `.ipak`, `.sabs` and `.sabl` files, and also handles common archives. It is written in Rust, ships as a single executable, and uses no WebView2 or embedded browser.

> **Before you edit:** package editing has been tested on copies, by checking the written files, and not yet inside the games. Work on copies and mods, never on the original game files.

## Download

The Releases page has two options for 64-bit Windows:

| File | Contents |
| --- | --- |
| `CODRAR-0.10.2-windows-x64.zip` | Portable `CODRAR.exe`, plus `codrar-cli.exe` for the terminal |
| `CODRAR-Setup-0.10.2.exe` | Per-user installer, no administrator rights, with a Start menu shortcut and an uninstaller |

The executables are not code-signed, so Windows SmartScreen may warn about them. `SHA256SUMS.txt` on the same page lets you check what you downloaded.

## Format support

| Format | Games | Read | Write |
| --- | --- | --- | --- |
| `.ff` (FastFile) | WaW, BO1, BO2 (PC) | List and extract every asset type | Insert the types listed below, delete any item |
| `.iwd` | WaW, BO1 | Yes | Insert, replace, delete |
| `.ipak` | BO2 | Yes | Insert, replace, delete |
| `.sabs`, `.sabl` | BO2 | Yes | Replace or silence existing sounds |
| `.zip`, `.7z`, `.tar` | | Yes | Create, insert, replace, delete |
| `.gz`, `.zst`, `.tar.gz`, `.tar.zst` | | Yes | Create |
| `.rar` (also encrypted, solid and multi-volume) | | Yes | No |

**Assets**

- **Images:** IWI from all three games, including WaW wavelet textures, plus DDS, PNG, JPG, TGA, BMP, GIF, WebP, TIFF and ICO. Extraction can convert textures to PNG.
- **Audio:** PCM, MS-ADPCM, FLAC, WMA, MP3, OGG, M4A and AIFF, with a player and waveform. Extraction can convert game sounds to WAV.
- **Scripts:** BO2 GSC/CSC bytecode is decompiled for preview, extraction and editing, and compiled again on save. WaW and BO1 store scripts as text.
- **Everything else in a FastFile:** types without a dedicated format, such as `fx`, collision and map data, are exported as JSON with the engine's field names. BO1 and BO2 menus are rebuilt as `.menu`.

## Editing

Editing is off until **Edit mode** is turned on. Changes go to a pending copy of the package, which the list, preview and extraction already reflect. **Apply changes** then replaces the original and, by default, keeps the first version next to it as `.bak`. Undo and redo keep up to 20 changes.

- **Conversion on insert:** images become IWI in the package's version. Sounds become MS-ADPCM (WaW, BO1) or FLAC/PCM (BO2). GSC and CSC are compiled for BO2 (a `.ff` script already stored as text stays text when edited), and a compile error leaves the package untouched and points to the line.
- **Script editor:** tabs, autocomplete built from the games' function names and the scripts in the package, and all-or-nothing saving of the tabs of one package.
- **Clipboard and drag:** copy, cut and paste between packages, folders and Explorer. Drag items out to extract them.

**Types that can be inserted into a `.ff`**

| Games | Types |
| --- | --- |
| All three | scripts, `rawfile`, `stringtable`, `localize` (`.str`), `material`, `image`, `xmodel`, `xanim`, `weapon`, `font`, `physpreset` |
| WaW | menus, `mapents` |
| BO1 | `lightdef` |
| BO2 | `lightdef`, attachments, camos, vehicles, `leaderboard`, `physconstraints`, `zbarrier` |

**Known limits**

- `fx`, maps, `techniqueset`, `tracer`, and BO1/BO2 menus are read-only.
- A rewritten BO2 `.ff` loses its digital signature, which the original game requires. It must also keep the file name it was written with.
- `.sabs` and `.sabl` cannot take new sounds, because the sound list lives in the `.ff`. A longer sound in a `.sabl` may fail to load.
- Compiled BO2 scripts hold no comments or formatting, so saving a script drops them.
- A `.ff` with two items of the same name and different contents opens and extracts, but cannot be changed.
- WMA uses the Windows decoder. Windows "N" editions need the Media Feature Pack.

## Command line

```
codrar-cli list <package>
codrar-cli extract <package> [-o <folder>] [--entry <path>] [--convert] [--decompile] [-p <password>]
codrar-cli test <package>
codrar-cli insert <package> <files> [-f <folder>]
codrar-cli delete <package> <items>
codrar-cli create --help
```

`insert` and `delete` write straight to the file, without the pending step.

## Building

Requirements: 64-bit Windows, Rust 1.100 or later, and the Visual Studio C++ build tools.

```
cargo build --release
cargo test --release
```

The executables are written to `target/release`. To also produce the `.zip` and the installer in `pacotes/`:

```
powershell -ExecutionPolicy Bypass -File tools/pacotes.ps1
```

| Path | Contents |
| --- | --- |
| `desktop` | The window, built with egui (OpenGL, falling back to Direct3D) |
| `crates/codrar-formats` | IWI, IPAK, SAB, audio and FastFile zone readers and writers |
| `crates/rustyrar-core` | Archive operations: open, extract, create, insert, delete, test, pending changes |
| `crates/rustyrar-cli` | `codrar-cli` |
| `installer` | Installer and uninstaller |
| `tools` | Data generators and packaging |

**How FastFiles are handled.** A built-in zone reader walks the 32-bit asset structures described in `crates/codrar-formats/assets/schema`. OpenAssetTools' Unlinker converts models, materials, images and weapons. For writing, its Linker rebuilds the zone, and CODRAR checks the result against the original items before accepting it. Swapping only sounds in a `.ff` does not go through the Linker. These helper programs are embedded in the executable and run from `%TEMP%\CODRAR`.

**What it writes on your computer.** Settings go to `%APPDATA%\CODRAR`. Explorer integration is optional and per-user, under `HKCU\Software\Classes`; turning it off in Settings undoes it.

## License and credits

Copyright (C) 2026 AndreTOQU3. Licensed under the [GNU GPL v3.0](LICENSE). [THIRD-PARTY.txt](THIRD-PARTY.txt) has the notices for everything the program includes.

- [Rustyrar 0.3.1](https://github.com/Sujalx77/Rustyrar) by Sujalx7 (MIT), the starting point of the project.
- [OpenAssetTools 0.34.1](https://github.com/Laupetin/OpenAssetTools) by Laupetin and contributors (GPL-3.0). The Linker and Unlinker are embedded, and the structure descriptions were generated from its source.
- [GSC Tool 1.6.2](https://github.com/xensik/gsc-tool) by xensik (GPL-3.0), embedded to compile and decompile BO2 scripts.
- [rars](https://github.com/bitplane/rars) (Apache-2.0), which reads `.rar` files.

This is a fan project, not affiliated with Activision, Treyarch or Infinity Ward. No game files are included or distributed.
