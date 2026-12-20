# 🪞 LifeMirror Desktop (v1.5.0)

> **"See your day clearly."**

LifeMirror Desktop is a serene, privacy-first desktop companion for focus and time tracking. It captures continuous operating system window focus and browser tab activity natively, secures it in a 100% local encrypted database, visualizes your day as a serpentine **"S-Curve" timeline**, and organizes your work into a 100% offline, Obsidian-compatible **Notes Folder**.

Designed to replace intrusive corporate time-trackers with a calm, keyboard-friendly workspace, LifeMirror records active time in pure Rust at <0.01% CPU with zero listening ports, zero background network telemetry, and optional sound cues.

---

## ✨ v1.5.0 Highlights

* **🌊 S-Curve Timeline & Live Session Indicator**:
  Your day is visualized as a flowing serpentine timeline. The active session pulses with concentric ripples, a glowing emerald halo, and a live `LIVE · {duration}` badge ticking in real time.
* **🎹 Keyboard Shortcuts & Sound Effects**:
  Navigate your entire day without touching the mouse:
  - `J` / `K` to navigate down and up the timeline.
  - `Space` to open session details.
  - `R` to add or edit a session note.
  - `Escape` to close drawers and modals.
  - `⌘M` to toggle sound effects (also configurable in **Settings → General → Sound Effects**).
  - `⌘D` to enter **Focus Mode** with a breathing 90-minute timer (`25m` / `50m` / `90m` milestones), **Focus Music** picker, and **Resume Last Task**.
* **⚡ Universal ⌘K Search & Commands**:
  Global command palette accessible from anywhere—even inside Focus Mode. Jump between today's timeline, **Wrap Up Day**, **Set Today's Goal**, **Switch Theme**, **Export Markdown**, **Open Notes**, Sound toggle, and search historical sessions and notes with instant arrow navigation.
* **🌅 Daily Goal & Distraction Blocker**:
  Type directly into **"What matters today?"** at the top of today's timeline or use 1-click presets. Pair your goal with URL-aware **Distraction Blocker** rules (`With Goal` or `Always` guard modes, automatic goal-keyword allowances, and 5-minute snooze).
* **📸 Shareable Summary Image Exporter**:
  Export 1200x675 (16:9 Retina) dark-mode summary cards of your day, week, or month (`Share Image`). Powered by a zero-dependency HTML5 Canvas 2D engine with 1-click clipboard copy and PNG download.
* **🛡️ 1-Click Website Exclusion in Session Drawer**:
  Exclude sensitive sites without digging through settings. Click the `[ 🛡️ ]` button on any session or activity row to stop tracking that domain and delete its past history from LifeMirror.
* **🌙 Daily, Weekly & Monthly Reviews**:
  Click **Review** (or **Weekly Review** / **Monthly Review**, or **Close the day →** at the bottom of the timeline) to compile period summaries, add closing notes, replay your highlights, and save directly to **Notes**.
* **✨ Context-Aware Chapters & Compact / Expanded Cards**:
  Groups raw events into meaningful work sessions with focus metrics, micro-detour absorption, and a **Compact** / **Expanded** card toggle (`more` / `less` inline note preview), paired with non-overlapping parent-app attribution in the Session Drawer.
* **🌱 Day 1 Empty State & Sample Day Preview**:
  On a fresh morning or upon first launch, click **Preview Sample Day** to explore a 3-node simulated timeline (`Figma`, `Cursor`, `Chrome`) with full keyboard navigation and an **Exit Demo** banner.
* **📅 Native Date Picker & Calendar Navigation**:
  Seamless date navigation with native date picker integration, quick chevron stepping, and instant `Today` jump.
* **🔒 Zero-Port Local Encryption & Vault Passphrase**:
  100% offline AES-256 encrypted database (SQLCipher + Argon2id passphrase), crash-safe passphrase updates, never-reset recovery guarantees, rolling backup retention, and physical disk-page erasure (`PRAGMA secure_delete = ON`).

---

## 📦 Installing Pre-Built Binaries

Pre-compiled desktop binaries are available under GitHub [Releases](../../releases) (releases up to `v1.5.0` are legacy MIT; see [`LICENSE.md`](LICENSE.md) and [`EULA.md`](EULA.md) for current terms). Because LifeMirror Desktop is an independent source-available project distributed without paid commercial signing certificates, your operating system will display a standard first-run prompt:

* **Windows 10 / 11**: Click **More info** → **Run anyway** on the Microsoft Defender SmartScreen dialog.
* **macOS (Sequoia 15+)**: Open the app once to trigger the warning, then go to **System Settings → Privacy & Security**, scroll down to the **Security** section, and click **Open Anyway**.
  * *Terminal command*:
    ```bash
    xattr -dr com.apple.quarantine "/Applications/LifeMirror Desktop.app"
    ```
* **Linux (.deb / AppImage)**:
  * Debian / Ubuntu: `sudo dpkg -i lifemirror-desktop_*.deb`
  * AppImage: `chmod +x lifemirror-desktop_*.AppImage && ./lifemirror-desktop_*.AppImage`
  * *Note for Ubuntu 22.04+*: Run `sudo apt install libfuse2` if running the standalone AppImage.

---

## 🚀 Building & Running from Source

### 1. Install Prerequisites

| Tool | Version | Link |
|------|---------|------|
| **Node.js** | ≥ 18 | https://nodejs.org |
| **Rust** | stable | https://rustup.rs |
| **WebView2** *(Windows only)* | latest | Pre-installed on Windows 11; [download for Windows 10](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) |

> [!NOTE]
> **Windows** users also need the [Microsoft Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). During installation, select the **"Desktop development with C++"** workload.

### 2. Install Node dependencies

```bash
npm install
```

### 3. Run the Development Server

To launch the development version isolated from your installed production application:

```bash
npm run tauri:dev
```

This compiles the Vite frontend and Rust backend in dev mode with an isolated data directory (`~/.local/share/lifemirror-dev`), partitioned OS keyring service (`com.lifemirror.desktop.dev`), and unique app identifier, allowing production and development to run simultaneously without interference.

You can also run standard dev mode:

```bash
npm run tauri dev
```

#### Developer Data Scripts
- **Reset Dev Data**: `npm run dev:reset-data` (safely wipes dev database and webview cache)
- **Import Production Data**: `npm run dev:merge-data` (safely snapshots your production database and Knowledge Vault notes into dev for real-world testing)

---

## 🪟 Windows — Step-by-Step Installation

> [!IMPORTANT]
> Follow these steps in order on a Windows machine. All commands are run in **Command Prompt** or **PowerShell** (no admin required unless noted).

#### Step 1 — Install Rust

Open PowerShell and run:
```powershell
winget install Rustlang.Rust.MSVC
```
Or download the installer from https://rustup.rs and follow the prompts.  
When asked, choose **option 1** (default installation with MSVC toolchain).

#### Step 2 — Install Visual Studio C++ Build Tools

Download from: https://visualstudio.microsoft.com/visual-cpp-build-tools/

During setup, check **"Desktop development with C++"** and click Install.

#### Step 3 — Install Node.js

```powershell
winget install OpenJS.NodeJS.LTS
```
Or download from https://nodejs.org (choose the LTS version).

#### Step 4 — Install WebView2 (Windows 10 only)

Windows 11 ships with WebView2 pre-installed. On Windows 10:
```powershell
winget install Microsoft.EdgeWebView2Runtime
```

#### Step 5 — Clone the project and install dependencies

```powershell
git clone https://github.com/your-org/lifemirror-desktop.git
cd lifemirror-desktop
npm install
```

#### Step 6 — Run the Development Server

```powershell
npm run tauri:dev
```

This compiles the Vite frontend and Rust backend in development mode with an isolated dev environment.

---

## ⚙️ Configuration Guides

### Browser Tab Tracking & Reflection (Chrome Extension)

The LifeMirror Chrome extension operates in **dual modes**:
* **Standalone Mode**: Runs directly inside Chrome with zero setup. Captures dwell time, hourly rhythms, top domains, meta descriptions, and smart category tags (`💻 Dev`, `📚 Docs`, `🎬 Media`) in a persistent **Chrome Side Panel** with 1-click easy tag revision.
* **Desktop Native Sync**: When LifeMirror Desktop is running, tab events stream over a sandboxed stdin/stdout **Native Messaging** channel directly into your encrypted SQLCipher database, displaying full page descriptions in the S-Curve sidebar and enriching local Ollama reflection prompts.

| Platform | Native messaging host manifest location (registered automatically) |
|----------|--------------------------------------------------------------------|
| **Windows** | `%LOCALAPPDATA%\LifeMirror\NativeMessagingHosts\com.lifemirror.desktop.json` |
| **macOS** | `~/Library/Application Support/Google/Chrome/NativeMessagingHosts/` |
| **Linux** | `~/.config/google-chrome/NativeMessagingHosts/` |

On Windows, the required registry key is also configured automatically:
```
HKCU\Software\Google\Chrome\NativeMessagingHosts\com.lifemirror.desktop
```

### Privacy, Domain Exclusion & URL Sanitization

LifeMirror is built on a local-first, zero-cloud architecture with comprehensive privacy defenses:

* **Domain Exclusion / Blacklist**: Permanently exclude sensitive websites (banking, healthcare, webmail, private intranets). Excluded domains are **never recorded**—dwell time, page titles, URLs, and summaries are blocked before storage and transmission.
* **Granular Delete Options**: When adding a domain to the exclusion list, choose between:
  1. *Delete past history for this site (recommended)*: Removes past matching visits from `sub_session_events`, related `activity_logs` window titles, and regenerable daily summaries.
  2. *Keep past history, stop tracking going forward*: Keeps earlier activity while blocking all future tracking.
* **Physical Erasure**: Deleting history activates SQLite's `PRAGMA secure_delete = ON` and executes a WAL truncation checkpoint (`wal_checkpoint(TRUNCATE)`), physically overwriting freed database pages on disk.
* **Saved Session Notes**: User notes attached to deleted timeline entries are never lost—they are preserved as detached entries and remain accessible under **Settings → Privacy → Excluded Domains → View Notes**.
* **URL Parameter Stripping**: Query strings (`?token=...`) and hash fragments (`#...`) are stripped by default across the extension and desktop backend to prevent leaking reset tokens, session IDs, or private arguments.
* **Search Engine Query Masking**: Window and tab titles for major search engines (Google, Bing, DuckDuckGo, Yahoo, Baidu, Yandex, Ecosia, Brave, Qwant, Startpage) are automatically masked (e.g. `"Google Search"` instead of `"symptoms of X - Google Search"`).
* **Scope Clarification**: LifeMirror manages its own local records and does not alter Chrome's internal history. Third-party authentication portals (OAuth/SAML) and payment gateways redirect through independent domains and should be excluded individually.

### Pluggable AI: Local-First by Default with Opt-In Cloud (BYOK)

LifeMirror features an abstracted `InferenceProvider` architecture that puts privacy and user choice first. You decide how your reflections are generated:

* **On-Device (Ollama — Default & Recommended)**:
  * 100% offline, zero data sent to external servers, and free forever.
  * In-app model download (`/api/pull`) lets you download models such as `llama3.2` directly from the UI without terminal commands.
  * Works best on computers with 16GB+ RAM (~2.0 GB–4.0 GB disk space).
* **Cloud AI (Your Key)**:
  * 0 MB download and instant setup on any computer or lightweight laptop.
  * Presets for **Gemini**, **Groq** (fast free tier with `llama-3.3-70b-versatile`), **OpenAI** (`gpt-4o-mini`), and **OpenRouter** (Multiple Models).
  * **Strict Data Boundaries**: Before any cloud key is saved, you review a **Data Sharing Review** featuring an interactive **Preview of Data Sent** showing a sample of your recent activity.
  * **Never Sent**: Incognito sessions and excluded domains are strictly filtered out before transmission. Keystrokes, passwords, clipboard, screen captures, and local SQLite databases are never transmitted.
  * **Cost Protection**: Background idle reflection summarizers are automatically suspended in Cloud mode to prevent unintended billable calls while AFK.
  * **One-Click Revocation**: Delete your encrypted API key at any time from **Settings → AI → Delete Key**.
* **AI Off (Tracking Only)**:
  * Run LifeMirror purely as an offline activity tracker and focus timer with zero AI configuration required.

* **On-Demand Intelligence Architecture**: Designed for quiet, fanless operation and all-day battery life. Passive window and tab tracking runs continuously from boot at <0.01% CPU in pure Rust, while heavy neural network passes (summaries, entity tags, vector embeddings) remain suspended until explicitly requested (*Summarize with AI*, querying *Ask LifeMirror*, or requesting a *Resume Last Task* summary).
* **Fail-Fast Circuit Breaker**: If local Ollama is offline or unreachable, LifeMirror detects it in sub-second time (600ms probe) and enters complete dormancy—no socket timeout hangs, zero background retry storms, and no CPU throttling.

#### Getting Started with AI:
1. Open LifeMirror Desktop. AI setup is completely optional and non-intrusive—you land straight on your timeline without blocking popups.
2. When ready, click **Connect AI →** in the **Ask LifeMirror** sidebar or open **Settings** (top-right gear) → **AI**.
3. Select your preferred mode:
   - **On-Device (Ollama)**: Select your local model (e.g. `llama3.2`) and connect with 1 click.
   - **Cloud AI (Your Key)**: Enter your API key (Gemini, Groq, OpenAI, or OpenRouter), inspect the shared data preview, and confirm.
   - **AI Off**: Continue tracking offline without AI.

For cross-OS local setup and model management, see the [Ollama Configuration Guide](docs/OLLAMA_SETUP.md) and [AI Integration Architecture](docs/AI_INTEGRATION.md).

---

## 📚 Notes & Local Markdown Folder

LifeMirror turns your screen time into a structured, persistent Markdown notes folder (accessible via the **Notes** tab):

* **100% Local & Obsidian-Compatible**: Notes are stored in `~/Documents/LifeMirror Vault/` (configurable under **Settings → General → Notes Folder**) with standard YAML frontmatter and bidirectional `[[wikilinks]]`. Open, search, and edit your notes directly inside LifeMirror, Obsidian, Logseq, or VS Code.
* **Clean Shelf Filters & Reader**: Browse notes across `All`, `Reviews`, `Projects`, and `General` shelves (with raw `sessions/` and `log.md` hidden unless searching), while YAML frontmatter stays hidden.
* **3-Tier Periodic Reviews Hierarchy**:
  * 🗓️ **Monthly Reviews** (`periodic/monthly_YYYY-MM.md`): Executive synthesis summarizing monthly momentum, linking strictly to Weekly reviews with zero clutter.
  * 📅 **Weekly Reviews** (`periodic/weekly_YYYY-Www.md`): Summarizes productivity, top projects, and links strictly to the 7 Daily reviews.
  * ☀️ **Daily Reviews** (`periodic/daily_YYYY-MM-DD.md`): Summarizes daily focus and links to curated key work sessions (>2m) with human-readable timestamps and titles.
* **Summary Reports**: Compile your reviews, projects, and sessions into one Markdown document via **Summary Report** in the Notes explorer.
* **Executive KPI Dashboards**: Every periodic note renders formatted summary tiles (Active Time, Top Project, Review Horizon, Coverage) and interactive breadcrumb navigation (`> [[index|🏠 Notes Index]] > [[weekly|Week 47]] > **Day Review**`).
* **Session Notes**: Click any activity block on your timeline to open the Session Drawer, compile Markdown notes, run 1-click AI enrichment (**Summarize with AI**), edit inline, or move to `.trash/`.
* **Flexible Sidepanel Width**: Fluid draggable splitter bars (`cursor-col-resize`) across the Notes explorer, main AI/Settings sidepanel, and session activity drawer with persisted width settings.

---

## 📦 Packaging & Distribution

LifeMirror uses Tauri's native bundler to create installers for each platform.

**Build for your current OS:**
```bash
npm run tauri build
```

Output goes to `src-tauri/target/release/bundle/`.

### Platform Outputs

#### 🪟 Windows
| Format | Path |
|--------|------|
| NSIS installer (`.exe`) | `src-tauri\target\release\bundle\nsis\lifemirror-desktop_x.x.x_x64-setup.exe` |
| MSI package | `src-tauri\target\release\bundle\msi\lifemirror-desktop_x.x.x_x64_en-US.msi` |

#### 🐧 Linux (Debian/Ubuntu)
```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
```
Output: `src-tauri/target/release/bundle/deb/lifemirror-desktop_x.x.x_amd64.deb`

#### 🍎 macOS
```bash
xcode-select --install
```
Output: `src-tauri/target/release/bundle/dmg/lifemirror-desktop_x.x.x_x64.dmg`

---

## 📖 Documentation

| Document | Description |
|----------|-------------|
| [User Guide](docs/USER.md) | Initial installation, Chrome extension setup, Knowledge Vault, and settings |
| [Core Use Cases](docs/use_cases.md) | Autonomous semantic memory graph, Knowledge Vault, distraction defense, and workflow automation |
| [AI Integration](docs/AI_INTEGRATION.md) | Inference engine architecture, local & cloud provider specifications, and privacy boundaries |
| [Ollama Setup](docs/OLLAMA_SETUP.md) | Model management and environment variable configuration |
| [Database Schema](docs/database_schema.md) | SQLCipher encrypted tables, indexes, memory graph, and settings key-value definitions |
| [Developer Docs](docs/DEVELOPER.md) | IPC commands, Knowledge Vault architecture, Wayland focus hooks, S-curve geometry, packaging |
| [Development Environment](docs/development-environment.md) | Concurrent dev/prod isolation, database paths, and data management scripts |
| [Workflow Guide](docs/WORKFLOW.md) | Step-by-step instructions for safely implementing future changes |

---

## 📄 Licensing & Contributions

- **Source Code ([`LICENSE.md`](LICENSE.md))**: Source-available for public inspection, security/privacy auditing, reproducible-build verification, and personal non-commercial self-compilation (`v1.6.0+`). Prior releases up to and including `v1.5.0` remain under their historical MIT publication.
- **Official Binaries ([`EULA.md`](EULA.md))**: Pre-compiled official installers and commercial-use licenses are governed by [`EULA.md`](EULA.md). Redistribution of compiled binaries or unauthorized commercial use is prohibited.
- **Third-Party Notices ([`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md))**: Generated attributions for bundled Rust crates (including SQLCipher and vendored OpenSSL) and frontend dependencies.
- **Tooling Carve-Out**: [`tools/tauri-mcp/`](tools/tauri-mcp/) remains separately licensed under its own MIT License ([`tools/tauri-mcp/LICENSE`](tools/tauri-mcp/LICENSE)).
- **Contributing ([`CONTRIBUTING.md`](CONTRIBUTING.md))**: Bug reports are welcome; pull requests require agreement to the Contributor License Agreement (CLA).
