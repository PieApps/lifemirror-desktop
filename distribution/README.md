# 📦 LifeMirror Desktop: v1.6.0 Distribution Guide

> [!NOTE]
> **Source-Available Licensing (`v1.6.0+`):**  
> From `v1.6.0+` onward, LifeMirror Desktop is **source-available** under [`LICENSE.md`](../LICENSE.md), and official pre-built binaries are governed by [`EULA.md`](../EULA.md).  
> - Prior releases (`<= v1.5.0`) remain subject to their historical MIT terms.  
> - **SignPath Foundation**'s free open-source tier requires an OSI-approved license and is not eligible for source-available releases (`v1.6.0+`).

This directory contains configuration files and manifests for publishing LifeMirror Desktop `v1.6.0` to package managers across Windows and macOS.

## Checksums (`v1.6.0`)

```text
77784a90cc40e31cc7e3f71e1bde313b148f9ea05b2320765a2083e9c43230d3  lifemirror-desktop-1.6.0-1.x86_64.rpm
b1ac113779dbbc057eb17f2d2713fbeeb299ef8dc75c0c0e971633f5de89203e  lifemirror-desktop_1.6.0_aarch64.app.tar.gz
5f395ca0051d64a4ae2741239640034e002b1838f200c5c758dfe99715d7a2a0  lifemirror-desktop_1.6.0_aarch64.dmg
c0238d674ca34fb84513c9eaffa6340316ea0919642cb89a312cd51402e11d82  lifemirror-desktop_1.6.0_amd64.AppImage
0940dc37a2b9abdefec3ab8922a41aee5353f09d0703ca583fb88a66341ed836  lifemirror-desktop_1.6.0_amd64.deb
103b49287d0f3058e08a4427bfe5222263850ed5c8f10928a28430b9cb70cec6  lifemirror-desktop_1.6.0_x64-setup.exe
a598efad4737b3addcf324792930a6249ad96e1b18e24bf5779c587302891cb6  lifemirror-desktop_1.6.0_x64_en-US.msi
```

---

## 1. 🪟 Windows: WinGet (Official Windows Package Manager)

WinGet allows Windows 10/11 users to install LifeMirror Desktop with zero browser Mark-of-the-Web (MotW) download warnings:
```powershell
winget install PieApps.LifeMirrorDesktop
```
*(Or by moniker: `winget install lifemirror-desktop`)*

### Initial Submission to `microsoft/winget-pkgs`:
1. **Option A (Automated CLI - Recommended)**:
   Install the official `wingetcreate` CLI tool and generate/submit the package:
   ```powershell
   winget install Microsoft.WingetCreate
   wingetcreate new https://github.com/PieApps/lifemirror-desktop/releases/download/v1.3.3/lifemirror-desktop_1.3.3_x64-setup.exe
   ```
   Follow the interactive prompts (use ID: `PieApps.LifeMirrorDesktop`). The tool can fork and submit the PR automatically with your GitHub account.

2. **Option B (Manual Manifest Validation)**:
   The manifest template is located at `distribution/winget/PieApps.LifeMirrorDesktop.yaml`.
   - Enable local testing in PowerShell:
     ```powershell
     winget settings --enable LocalManifestFiles
     ```
   - Validate the manifest syntax:
     ```powershell
     winget validate --manifest distribution/winget/PieApps.LifeMirrorDesktop.yaml
     ```
   - Test installation locally:
     ```powershell
     winget install --manifest distribution/winget/PieApps.LifeMirrorDesktop.yaml
     ```

### Automated Updates for Future Releases:
For every subsequent release (v1.3.4+), update the package in one command:
```powershell
wingetcreate update PieApps.LifeMirrorDesktop --submit --version <NEW_VERSION> --urls <URL_TO_NEW_EXE>
```

---

## 2. 🍏 macOS: Homebrew Custom Tap (`homebrew-lifemirror-desktop`)

Because official Homebrew Cask policies on unsigned binaries fluctuate, a dedicated tap provides complete ownership and seamless zero-quarantine installation for Mac users.

### Setup Instructions:
1. Create a public repository on GitHub named:
   `https://github.com/PieApps/homebrew-lifemirror-desktop`
2. Copy `distribution/homebrew/Casks/lifemirror-desktop.rb` into the repository under `Casks/lifemirror-desktop.rb`.
3. Update the `sha256` hashes in the file with the actual SHA-256 values from `SHA256SUMS.txt` of the release.
4. Users can now install LifeMirror Desktop with:
   ```bash
   brew tap PieApps/lifemirror-desktop
   brew install --cask lifemirror-desktop
   ```
   *(The included `postflight` block automatically removes the `com.apple.quarantine` attribute, so the app launches immediately without Gatekeeper prompt).*

---

## 3. 🔐 SLSA Provenance Verification (For Users)

All release binaries compiled by GitHub Actions are attested with SLSA build provenance. Users can verify byte integrity using the GitHub CLI:

```bash
gh attestation verify lifemirror-desktop_1.3.3_x64-setup.exe --repo PieApps/lifemirror-desktop
```

---

## 4. ✍️ Free Code Signing: SignPath Foundation

For qualifying open-source software, **SignPath Foundation** offers free Authenticode signing via GitHub Actions.
- **Program details**: [signpath.io/programs/open-source](https://about.signpath.io/programs/open-source)
- **Requirements**: OSI-approved open source license (MIT), public GitHub repository, published privacy policy, active development.
- **Outcome**: Executables are signed with a trusted certificate (publisher shows as "SignPath Foundation"), eliminating SmartScreen warnings.

