# LifeMirror Desktop Source-Available License

Copyright (c) 2026 PieApps. All rights reserved.

> **Important Notice on Versions (`<= v1.5.0` vs. `v1.6.0+`):**  
> Prior releases up to and including **`v1.5.0`** (tag `v1.5.0`, commit `3101d5914583b4f89480a15eadf3405deec0adb2`) were publicly represented under the MIT License and remain subject to those historical terms.  
> This **LifeMirror Desktop Source-Available License** governs all Source Code, documentation, and assets in this repository after commit `1df41eaf87fe36319a60bb514eaad4e27d292559` (including `v1.6.0` and all subsequent releases), except where expressly excluded in Section 7.
>
> **Note:** Official pre-built installers and commercial-use bundles distributed by PieApps are governed separately by [`EULA.md`](EULA.md) and the published binary terms at <https://pieapps.github.io/lifemirror-desktop.web/>.

---

## 1. Definitions

- **"Licensor"** / **"PieApps"** means PieApps (`vrpieapps@gmail.com`), the copyright holder of the Software.
- **"Software"** / **"Source Code"** means the human-readable source code, scripts, documentation, and repository assets of LifeMirror Desktop (including `companion-extension/` and `website/`) governed by this License.
- **"Compiled Binary"** means any executable, installer, application bundle, disk image, system package, or browser extension archive built from the Software (including `.exe`, `.msi`, `.dmg`, `.app`, `.deb`, `.AppImage`, `.rpm`, `.zip`, or `.crx`), whether modified or unmodified.
- **"Personal Use"** means individual, non-commercial use on a personal device solely for your own personal productivity, educational study, or non-commercial evaluation.
- **"Commercial Use"** means any use, directly or indirectly:
  1. in connection with a for-profit business, company, or revenue-generating organization;
  2. in the course of paid freelance, contracting, or consulting work;
  3. on an employer-provided, corporate-managed, or organization-owned device; or
  4. involving the sale, resale, commercial bundling, paid hosting, or managed-service delivery of the Software or any derivative work.

---

## 2. Permitted Source Grants (Personal Use)

Subject to your compliance with all terms of this License, Licensor grants you a non-exclusive, non-transferable, royalty-free, revocable right to:
1. View, clone, fork, and inspect the Source Code on GitHub or locally;
2. Modify and compile the Source Code on your own hardware **solely for your own Personal Use, educational study, or non-commercial evaluation**.

---

## 3. Explicit Security Audit & Verification Grant

Transparency is core to LifeMirror's privacy commitment. Notwithstanding any restriction in Section 4, Licensor expressly permits security researchers, privacy auditors, and users to:
1. Inspect and analyze the Source Code to audit its privacy, encryption, local-first, and zero-telemetry behavior;
2. Publish good-faith security or privacy audit findings and technical reviews; and
3. Compile the Source Code locally solely to verify that an official PieApps Compiled Binary matches the public Source Code (reproducible-build verification).

---

## 4. Prohibited Actions

Except as expressly permitted in Sections 2 and 3, or under a separate written agreement or official license from Licensor, you may **NOT**:
1. **Distribute Compiled Binaries**: Distribute, publish, host, mirror, upload, sublicense, sell, or otherwise make available any Compiled Binary built from the Software (modified or unmodified) to any third party, including via websites, GitHub Releases, package managers (such as WinGet, Homebrew, AUR, Snap, or Flatpak), or app stores (such as the Chrome Web Store, Microsoft Store, or Mac App Store).
2. **Unauthorized Commercial Use**: Use self-compiled builds of the Software for Commercial Use without purchasing or obtaining an applicable commercial license from PieApps.
3. **Bypass or Strip Notices**: Remove, obscure, or alter any copyright notice, license notice, trademark, or third-party attribution included in the Software.

---

## 5. Official Compiled Binaries & Commercial Licenses

Pre-built, signed, and auto-updating official Compiled Binaries—as well as licenses permitting Commercial Use—are made available separately by PieApps under [`EULA.md`](EULA.md) and the published binary terms and tiers at <https://pieapps.github.io/lifemirror-desktop.web/>.

---

## 6. Trademarks & Brand Assets

This License does not grant any rights to use the trademarks, service marks, trade names, logos, or icons of PieApps—including **"LifeMirror"**, **"LifeMirror Desktop"**, **"PieApps"**, and the visual assets in `src-tauri/icons/`, `companion-extension/icons/`, and `website/public/`—except as required for accurate factual attribution or as permitted in writing by PieApps. Modified forks or unofficial builds may not use the LifeMirror or PieApps names or icons.

---

## 7. Excluded Components & Third-Party Software

1. **`tools/tauri-mcp/`**: The tooling under [`tools/tauri-mcp/`](tools/tauri-mcp/) is excluded from this License and remains governed by its own MIT License in [`tools/tauri-mcp/LICENSE`](tools/tauri-mcp/LICENSE).
2. **Third-Party Dependencies**: Open-source libraries, fonts, icons, and cryptographic components used or linked by the Software remain governed by their respective licenses, as documented in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Nothing in this License restricts any rights granted to you directly by those third-party licenses.

---

## 8. Contributions

Contributions submitted to this repository are governed by [`CONTRIBUTING.md`](CONTRIBUTING.md).

---

## 9. Disclaimer of Warranty & Limitation of Liability

THE SOFTWARE IS PROVIDED **"AS IS"**, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE, TITLE, AND NON-INFRINGEMENT.

IN NO EVENT SHALL LICENSOR OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES, OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT, OR OTHERWISE, ARISING FROM, OUT OF, OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

---

*For commercial licensing inquiries or permissions beyond this License, contact `vrpieapps@gmail.com`.*
