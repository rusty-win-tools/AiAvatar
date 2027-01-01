<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty AI Avatar: Design original illustrated avatars with local AI"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty AI Avatar</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/AiAvatar/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/AiAvatar/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/AiAvatar/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/AiAvatar/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#make-a-design">Make a design</a> &middot; <a href="#keyboard-shortcuts">Shortcuts</a> &middot; <a href="#privacy-and-limits">Privacy</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/AiAvatar/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Draw an original robot avatar from editable layers. The Studio, gallery and PNG export work entirely offline, without a model. An optional local language model can suggest **feature choices**, not pictures. The same built-in vector renderer draws every preview and export.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/AiAvatar/releases/latest/download/AiAvatar-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/AiAvatar/releases/latest/download/AiAvatar-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/AiAvatar/releases/latest/download/AiAvatar-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/AiAvatar/releases/latest/download/AiAvatar-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty AI Avatar** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `AiAvatar.exe`. Keep `rusty-aiavatar-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`AiAvatar.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\AiAvatar-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/AiAvatar/releases/latest/download/SHA256SUMS.txt) from the same release.

Use Windows 10 or 11 with an OpenGL-capable graphics driver.

## Make a design

1. In **Studio**, choose a palette, then scroll through **Layers** to pick the shell, crown, eyes, mouth, chest badge and backdrop. **Clear** gives the PNG a transparent background; the checkerboard is only a preview.
2. **Variation** keeps those choices and advances the seed. Drag or type a seed from 0 to 999999 for different poses and details. Reproduce a design with the same seed **and** layers. **Randomize** changes the combination. Undo and redo work within the current editing session.
3. Select **Save design** and give it a unique name. **Saved designs** lets you search by name, palette or seed, preview an entry without replacing the editor, then **Open in Studio**. Update it or choose **Save as new** with another name. An asterisk marks unsaved edits.
4. Under the preview, choose 128, 256, 512, 1024 or 2048 pixels per side and **Export PNG**. The current preview is redrawn at that resolution. A PNG is a flattened image, not an editable project.

## Optional: from a prompt

1. Start a trusted local installation of Ollama separately. Use a locally installed GGUF chat model that supports JSON-schema output, disable cloud features in Ollama, and ensure the model fits your machine's memory.
2. Open **From a prompt**, select **Check models** and choose an installed model. Describe colors and features, for example: “A sleepy violet explorer with a beacon, calm smile and stars.”
3. **Suggest design** sends the description to local Ollama. Review the suggested palette and six other layer choices, then **Use in Studio** or **Dismiss**. Stop cancels a pending request. Offline, invalid or incomplete responses leave the studio design unchanged.

Only the built-in, non-human robot parts are available. The model must return exactly seven named, allowed string choices. The app rejects extra keys, unknown values, arbitrary assets and free-form replies. It cannot import photos, reproduce portraits or named characters, execute code, or draw model-provided graphics.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| Ctrl+S | Save an editable design in Studio |
| Ctrl+R | Randomize in Studio |
| Ctrl+Z / Ctrl+Y | Undo / redo in Studio outside text fields |
| Ctrl+E | Export the currently displayed design |
| Ctrl+F | Search Saved designs |
| Ctrl+Enter | Request a suggestion on From a prompt |
| Esc | Stop a pending request or dismiss a dialog |
| Ctrl+B | Toggle the sidebar |

## Privacy and limits

- Up to 120 named designs are saved as unencrypted JSON at `%LOCALAPPDATA%\Rusty\AiAvatar.WinUI\gallery.json`. Appearance is stored alongside it. The gallery contains names, seeds and layer choices, not prompts or images. If loading fails, the app protects that file. Back it up and move it aside before saving a fresh gallery, or repair it and restart.
- No model requests are made at startup. Model discovery uses `GET /api/tags` and suggestions use `POST /api/chat` only at `127.0.0.1:11434`. The app filters out cloud aliases and unverified entries, and rechecks model metadata before sending text. For model requests there are no redirects, proxies, remote requests, automatic downloads or online fallback.
- The description (up to 1,200 characters), selected model name, instructions and feature schema go to the local service. Gallery entries and images do not. Use a trusted local-only service: it reports its own models and may log requests. The app does not install or start it.
- If the list is empty, verify that Ollama is running with a compatible local model, then check again. Requests time out after two minutes. If a model cannot follow the schema, try another model, shorten the description or continue manually.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\AiAvatar.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyAiAvatar.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `AiAvatar.exe` in the build output. Keep `rusty-aiavatar-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use stable Rust for MSVC, Visual Studio C++ build tools and the Windows SDK including the resource compiler. Install the Rust target and MSVC libraries for the desired architecture. Run in PowerShell from the project root:

```powershell
cargo test --locked
.\release.ps1 -Architecture x64
.\release.ps1 -Architecture arm64
```

The release script checks formatting and Clippy, runs native tests (or cross-compiles them), and writes the self-contained WinUI ZIP to `dist`. Tests use synthetic HTTP responses, gallery fixtures and real offline PNG rendering.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
