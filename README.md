# CODRAR

[Português](README.pt-BR.md) · [Manual](MANUAL.md): how to do each thing, step by step

A native Windows archive manager for **Call of Duty: World at War, Black Ops and Black Ops II** packages. It browses, previews, extracts and edits `.ff`, `.iwd`, `.ipak`, `.sabs` and `.sabl` files, and also handles common archives. It is written in Rust, ships as a single executable, and uses no WebView2 or embedded browser.

> **Before you edit:** work on copies and mods, never on the original game files.

## Download

The Releases page has two options for 64-bit Windows:

| File | Contents |
| --- | --- |
| `CODRAR-0.11.0-windows-x64.zip` | Portable `CODRAR.exe`, plus `codrar-cli.exe` for the terminal |
| `CODRAR-Setup-0.11.0.exe` | Per-user installer, no administrator rights, with a Start menu shortcut and an uninstaller |

The executables are not code-signed, so Windows SmartScreen may warn about them. `SHA256SUMS.txt` on the same page lets you check what you downloaded.

## Format support

| Format | Games | Read | Write |
| --- | --- | --- | --- |
| `.ff` (FastFile) | WaW, BO1, BO2 (PC) | List and extract every asset type | Create, insert the types listed below, add sounds, rename and delete items |
| `.iwd` | WaW, BO1 | Yes | Insert, replace, rename, delete |
| `.ipak` | BO2 | Yes | Create, insert, replace, rename, delete |
| `.sabs`, `.sabl` | BO2 | Yes | Replace or silence existing sounds |
| `.zip`, `.7z`, `.tar` | | Yes | Create, insert, replace, rename, delete |
| `.gz`, `.zst`, `.tar.gz`, `.tar.zst` | | Yes | Create |
| `.rar` (also encrypted, solid and multi-volume) | | Yes | No |

**Assets**

- **Images:** IWI from all three games, including WaW wavelet textures, plus DDS, PNG, JPG, TGA, BMP, GIF, WebP, TIFF and ICO. Extraction can convert textures to PNG.
- **Audio:** PCM, MS-ADPCM, FLAC, WMA, MP3, OGG, M4A and AIFF, with a player and waveform. Extraction can convert game sounds to WAV.
- **Models:** `xmodel` items and `.glb` files appear in 3D with their textures. Turn them with the mouse, switch detail levels, and save the picture as PNG.
- **Animations:** `xanim` items play on the hands and weapon, or on a character.
- **Scripts:** BO2 GSC/CSC bytecode is decompiled for preview, extraction and editing, and compiled again on save. WaW and BO1 store scripts as text.
- **Everything else in a FastFile:** types without a dedicated format, such as `fx`, collision and map data, are exported as JSON with the engine's field names. BO1 and BO2 menus are rebuilt as `.menu`.

**Folders:** **Load folder** (`Ctrl+Shift+O`) shows a whole folder as a tree, with the packages in it and what is inside each one. The textures of one package complete the preview of the others.

When a model only mentions a material or an image, CODRAR looks for it in the other packages of the mod and of the game. The game folder is found through Plutonium, or can be chosen.

## Editing

Editing is off until **Edit mode** is turned on. Changes go to a pending copy of the package, which the list, preview and extraction already reflect. **Apply changes** then replaces the original and, by default, keeps the first version next to it as `.bak`. Undo and redo keep up to 20 changes.

- **Conversion on insert:** images become IWI in the package's version. Sounds become MS-ADPCM (WaW, BO1) or FLAC/PCM (BO2). GSC and CSC are compiled for BO2 (a `.ff` script already stored as text stays text when edited), and a compile error leaves the package untouched and points to the line.
- **Script editor:** tabs, autocomplete built from the games' function names and the scripts in the package, and all-or-nothing saving of the tabs of one package. `Ctrl+F` and `Ctrl+H` find and replace in the text.
- **Rename (`F2`):** items in a package or files on disk. In a `.ff`, the other items that use the renamed one follow the new name; scripts and other packages that mention the old name have to be changed as well.
- **Go to function:** `F12`, or `Ctrl` and a click on the name, opens the script that has the function, from the mod or from the game.
- **Weapons and tables:** weapon files open as a form with a filter, and `.csv` files as a grid. Both can be switched to plain text.
- **Volume in the game:** the preview of a sound can make it louder or quieter, up to 400%.
- **Clipboard and drag:** copy, cut and paste between packages, folders and Explorer. Between two `.ff`, a pasted item brings what it uses. Drag items out to extract them, and drop any file on the window to open it, insert it or put it in the place of the chosen item.

**Models and animations**

- **New model:** a `.glb` becomes an `xmodel` with its materials and textures (Tools > Add new model, or drop the file on an open `.ff`). Triangles are reduced when there are too many, as long as the model still looks the same.
- **Automatic collision:** optional, for the three games. Invisible boxes follow the shape of the model and stop the player. Zombies still walk through.
- **Replace a model:** **Replace…** in the preview of a model takes a `.glb`, or a model from another `.ff`.
- **Weapons and characters (experimental):** the new mesh can be attached to the bones of the game model, so the game animations keep moving it. The window shows both side by side, with size and position.
- **From one game to another:** models can be brought between the three games with copy and paste, **Bring into the mod** or **Replace…**. Colors, relief and shine are converted. Animations, images and `.csv` tables also move with copy and paste.
- **Animations:** save one as `.glb`, change it in Blender and bring it back, change its speed, or create another one.

**Tools menu**

- **New package (`Ctrl+N`):** an empty `.ff` for any of the three games, or a BO2 `.ipak`.
- **Mod project:** builds the packages of a mod from one folder. Keep each file at the path it has in the game, such as `scripts/mine.gsc` or `images/photo.png`. The choices are saved in the folder's `codrar.json`, and a project can also complete an existing mod without changing it. Files that are not game items are left out and listed. Every audio file becomes a new sound in BO2; in WaW and BO1, only those in the `new_sounds` folder do.
- **Search in texts (`Ctrl+Shift+F`):** searches every script of the package, already decompiled, and its other texts. A click opens the editor at that line.
- **Search the whole game (`Ctrl+Shift+G`):** finds an item by name in every package of a game. **Bring into the mod** copies it to your `.ff` with everything it uses, effects and animations included.
- **Check the mod:** what is missing, what is not used, and textures that can be fixed (BO2).
- **Check the scripts:** errors, functions that do not exist and wrong calls in every script of the package.
- **Compare with another package:** what changed, what exists in only one of them, and the lines that differ in texts.
- **Package sounds:** the sounds a `.ff` lists, with volume, distance and looping, which can be changed for one or many at once.
- **Add new sounds:** WAV, MP3, OGG, FLAC, M4A or AIFF files become new sounds in a `.ff` of any of the three games. You choose the name scripts use, 2D or 3D, volume, distance and looping. The audio goes in a file next to the `.ff` with `_codrar` in its name (`.sabl` or `.sabs` in BO2, `.iwd` in WaW and BO1), which has to be copied along with the mod.
- **Rename package:** the way to rename an unsigned BO2 `.ff`, which stops opening when renamed in Windows.

**Types that can be inserted into a `.ff`**

| Games | Types |
| --- | --- |
| All three | scripts, `rawfile`, `stringtable`, `localize` (`.str`), `material`, `image`, `xmodel`, `xanim`, `weapon`, `font`, `physpreset` |
| WaW | menus, `mapents` |
| BO1 | `lightdef` |
| BO2 | `lightdef`, attachments, camos, vehicles, `leaderboard`, `physconstraints`, `zbarrier` |

**Known limits**

- `fx`, maps, `techniqueset`, `tracer`, and BO1/BO2 menus are read-only. `fx` and `techniqueset` can still be copied from another `.ff` of the same game.
- A rewritten BO2 `.ff` loses its digital signature, which the original game requires. It also only opens under the file name it was written with, so rename it with Tools > Rename package.
- The names and texts of a compiled BO2 script can add up to 64 KB. Options has two choices: **Vanilla** refuses a script above that, and **Modern** has no limit in CODRAR. The game may still refuse it.
- A new model has no bones of its own: to use one as a weapon or a character, replace a model that has them. Nearly transparent parts are left out, and a model can have up to 32 parts.
- `.sabs` and `.sabl` cannot take new sounds directly, because the sound list lives in the `.ff`: add them to the `.ff`. A longer sound in a `.sabl` may fail to load.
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
codrar-cli create <package.ff|package.ipak> --game <waw|bo1|bo2> [files]
codrar-cli build <project folder>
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
| `crates/codrar-formats` | IWI, IPAK, SAB, audio, model, animation and FastFile zone readers and writers |
| `crates/rustyrar-core` | Archive operations: open, extract, create, insert, rename, delete, compare, search, test, pending changes, mod projects |
| `crates/rustyrar-cli` | `codrar-cli` |
| `installer` | Installer and uninstaller |
| `tools` | Data generators and packaging |

**How FastFiles are handled.** A built-in zone reader walks the 32-bit asset structures described in `crates/codrar-formats/assets/schema`. OpenAssetTools' Unlinker converts models, materials, images and weapons. For writing, its Linker rebuilds the zone, and CODRAR checks the result against the original items before accepting it. Swapping sounds, renaming items, and changing volume, distance or looping do not go through the Linker. These helper programs are embedded in the executable and run from `%TEMP%\CODRAR`.

**What it writes on your computer.** Settings go to `%APPDATA%\CODRAR`. Explorer integration is optional and per-user, under `HKCU\Software\Classes`; turning it off in Options undoes it.

## License and credits

Copyright (C) 2026 AndreTOQU3. Licensed under the [GNU GPL v3.0](LICENSE). [THIRD-PARTY.txt](THIRD-PARTY.txt) has the notices for everything the program includes.

- [Rustyrar 0.3.1](https://github.com/Sujalx77/Rustyrar) by Sujalx7 (MIT), the starting point of the project.
- [OpenAssetTools 0.34.1](https://github.com/Laupetin/OpenAssetTools) by Laupetin and contributors (GPL-3.0). The Linker and Unlinker are embedded, and the structure descriptions were generated from its source.
- [GSC Tool 1.6.2](https://github.com/xensik/gsc-tool) by xensik (GPL-3.0), embedded to compile and decompile BO2 scripts.
- [rars](https://github.com/bitplane/rars) (Apache-2.0), which reads `.rar` files.
- [meshoptimizer](https://github.com/zeux/meshoptimizer) by Arseny Kapoulkine (MIT), through [meshopt](https://github.com/gwihlidal/meshopt-rs) (MIT or Apache-2.0), which reduces the triangles of new models.

This is a fan project, not affiliated with Activision, Treyarch or Infinity Ward. No game files are included or distributed.
