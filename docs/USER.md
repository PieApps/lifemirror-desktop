# 🖥️ LifeMirror Desktop: User Guide

Welcome to LifeMirror Desktop! This privacy-first utility turns your raw daily activity logs into a beautiful serpentine scrollable timeline, giving you mindful daily summaries driven by a locally running AI model.

---

## 1. Prerequisites & Installation

### Packaged Desktop Binaries (First-Time Launch Guide)

Because LifeMirror Desktop is an independent open-source utility distributed without commercial signing certificates, your operating system will display a standard first-run warning when launching downloaded binaries:

* **Windows 10 / 11 (SmartScreen)**:
  When the blue *"Windows protected your PC"* message appears:
  1. Click **More info**.
  2. Click **Run anyway**.
* **macOS (Sequoia 15+)**:
  1. Double-click `LifeMirror Desktop.app` once (Gatekeeper prompts standard security warning).
  2. Open **System Settings → Privacy & Security**.
  3. Scroll down to the **Security** section and click **Open Anyway**.
  4. *Terminal alternative*:
     ```bash
     xattr -dr com.apple.quarantine "/Applications/LifeMirror Desktop.app"
     ```
* **Linux (.deb / AppImage)**:
  * **Debian / Ubuntu**: `sudo dpkg -i lifemirror-desktop_*.deb`
  * **AppImage**: `chmod +x lifemirror-desktop_*.AppImage && ./lifemirror-desktop_*.AppImage`
  * *Note for Ubuntu 22.04+*: Install `libfuse2` if running AppImages: `sudo apt install libfuse2`.

---

### Building & Running from Source

To run LifeMirror Desktop locally from source, ensure you have Rust (Tauri 2.0 compiler core) and Node.js installed:

```bash
# Clone the repository and install Node dependencies
npm install
```

### Run GUI Desktop Dev Server
```bash
npm run tauri dev
```

### Window Behavior, Vault Passphrase & Zero-Log Privacy
* **Single-Instance Focus (Windows / Desktop)**: Launching LifeMirror again while it is minimized or hidden in the system tray brings the existing window back to the foreground cleanly without starting duplicate background work.
* **Vault Passphrase Protection (Argon2id + SQLCipher)**:
  * **First Launch**: New vaults require creating a local vault passphrase (with an explicit **No Passphrase Recovery** acknowledgment—LifeMirror has no cloud servers or backdoors to reset forgotten passphrases).
  * **Legacy Vault Upgrade / Overwrite**: Open **Settings → Privacy → Vault Lock & Passphrase** and click **Set / Overwrite Vault Passphrase** to re-encrypt your existing database with Argon2id without losing any data.
  * **Verify Before Cleanup & Metadata Export**: Use **Verify my passphrase** in Settings to confirm you remember your passphrase before removing old legacy `.vault_key` or pre-rekey backup files, and click **Export `.vault_meta.json`** (inside the expandable **Recovery & Archives** section) to keep a backup copy of your non-secret salt and KDF parameters. Leftover archive/locked files (`.vault_key.archive.*`, `*.locked.bak`, `.archive.*`) are listed read-only in Settings and are never auto-deleted.
  * **If Browser Extension Holds a Lock**: Close open Chrome/Chromium/Edge/Brave windows temporarily if prompted with `VAULT_BUSY` during a passphrase change, then retry.
  * **Never-Reset Recovery Guarantee**: Wrong passphrases or missing `.vault_meta.json` never overwrite or erase your database. If you permanently lose access and need to start over, expand **"Start fresh (archive existing files)"** on the unlock screen and type `START FRESH` to safely archive existing files before creating a new vault.
* **App Lock, Idle Timeout & "Require Passphrase on Launch"** (**Settings → Privacy → Vault Lock & Passphrase**):
  * **Default Keyring Mode vs. Real Protection**: By default, LifeMirror caches your derived key in your OS credential store (Windows Credential Manager / macOS Keychain / Linux Secret Service), so anyone with access to your unlocked OS session can open the app. Default mode only protects against keyring loss (via your passphrase + `.vault_meta.json`) and removes plaintext `.vault_key` files. **Real access protection across restarts exists only when "Require passphrase on launch" is enabled.**
  * **"Lock Now"**: Immediately locks the active session in memory, suspends tracking and deep-work overlays, disables `⌘K` Spotlight, and switches the system tray menu to **Unlock LifeMirror** and **Quit**. In default keyring mode, this lock is **in-memory only**—restarting LifeMirror auto-unlocks from the OS keyring unless **Require passphrase on launch** is enabled.
  * **"Require passphrase on launch"**: Clears the OS keyring cache and writes `vault_config.json` so your passphrase is required on every launch. To prevent accidental permanent lockout, enabling it requires a verified passphrase (either already verified via **Verify my passphrase** / fresh setup, or verified inline when toggling it on). Disabling it while unlocked re-caches the key in the OS keyring and restores auto-unlock.
  * **Idle & Sleep/Session Auto-Lock**: Choose an idle timeout (**Off**, **5m**, **15m**, **30m**, **60m**) and optional **Lock on Windows lock or sleep** (`Win+L` / suspend on Windows, or **Lock when hidden to tray** on macOS/Linux). Auto-lock never interrupts an active passphrase rekey.
  * **Companion Extension `LOCK` Behavior**: When **Require passphrase on launch** is enabled and LifeMirror Desktop is **closed or locked** (or if the headless native host cannot read the OS keyring), the companion extension displays a **`LOCK`** badge / **"Desktop Vault Locked"** banner and drops browser tab events while locked (events are not queued or replayed). Once you **open and unlock** LifeMirror Desktop, click **Retry** in the extension side panel to resume desktop sync via the same-user local IPC session bridge.
* **Zero-Log Runtime Diagnostics**: LifeMirror does not write application logs containing your window titles, URLs, search queries, SQL queries, passphrases, or encryption keys to disk or console output (diagnostics emit redacted category tags only).

---

## 2. Linking the Chrome Companion Extension

The LifeMirror Chrome extension operates in **dual modes**:
* **Standalone In-Browser Mode (Zero Setup)**: Operates 100% inside Google Chrome (and Chromium, Brave, Edge, Arc, Opera, Vivaldi) without requiring the desktop application. Includes a dedicated **Chrome Side Panel** featuring a 24-hour focus rhythm heat-strip, top domain breakdown with animated progress bars, automated page descriptions (`<meta name="description">`), smart auto-tags (`💻 Dev`, `📚 Docs`, `🎬 Media`), and a 1-click easy revise popover.
* **Desktop Sync Mode**: Automatically syncs active web browsing sessions, page descriptions, and category tags directly into the local LifeMirror Desktop application via Chrome's secure **Native Messaging API** (stdio pipes).

### Using the Chrome Side Panel (Standalone or Synced)
1. Click the LifeMirror icon in the Chrome toolbar.
2. Click **"Open Side Panel Reflection"** to open the side panel alongside your active browsing.
3. Review your **Hourly Focus Rhythm**, filter sessions by intent, and click any tag chip to revise its category in 1 click (no typing required).
4. Inactivity is detected automatically: if you step away from your keyboard for >60 seconds, time tracking pauses automatically (`chrome.idle`).

### Linking Extension to LifeMirror Desktop (Automatic Native Sync)
The desktop application automatically registers the Native Messaging host manifest with your browser (Google Chrome, Chromium, Brave, Microsoft Edge, Vivaldi, Opera) and sets up the required Windows registry keys upon launch.

To sync browsing sessions with desktop:
1. Install **LifeMirror Companion** from the [Chrome Web Store](https://chromewebstore.google.com/detail/lifemirror-desktop-compan/pblffjiaheggbamkjaojabdaemkflhmm).
2. Ensure LifeMirror Desktop is running.
3. Active tab updates, descriptions, and category tags will now stream automatically into your local encrypted SQLCipher timeline.

For local unpacked extension development:
1. Open `chrome://extensions/` and enable **Developer Mode**.
2. Click **Load unpacked** and select `companion-extension/`.
3. Development builds of LifeMirror Desktop (`npm run tauri:dev`) will connect without requiring manual manifest copying.

---

## 3. Configuring AI (Local-First or Opt-In Cloud)

LifeMirror is **private by default and local-first**. You have complete control over whether and how artificial intelligence processes your activity logs.

### Zero-Interruption AI Setup
When you enter your unlocked LifeMirror timeline, you are never blocked by a mandatory AI setup or onboarding wizard—you land straight on your river. You can configure AI reflections whenever you like by clicking **Connect AI →** in the **Ask LifeMirror** sidebar or opening **Settings** (gear icon) → **AI**.

### Guided 3-Option Setup
The setup dialog offers three clear choices tailored to your preferences and hardware:

1. **Private: Runs on your computer (Local AI — Default & Recommended)**
   * **100% Offline:** All prompts and embeddings are processed locally. No analytical data or telemetry ever leaves your computer.
   * **Hardware Requirements:** Requires ~2.0 GB–4.0 GB of disk space per model. Best suited for computers with 16GB+ RAM.
   * **In-App Installation:** If you have [Ollama](https://ollama.com) installed, LifeMirror detects it automatically on `http://localhost:11434`. You can download models (such as `llama3.2`) directly from the UI with a single click—no command line needed!
2. **Faster: Uses an online service (Cloud AI — Bring Your Own Key)**
   * **Instant & Lightweight:** 0 MB download size; runs immediately with high performance even on older or resource-constrained laptops.
   * **Supported Presets:** Groq (fast free tier with `llama-3.3-70b-versatile`), OpenAI (`gpt-4o-mini`), OpenRouter, or custom OpenAI-compatible endpoints.
   * **Gated by Privacy Review:** Before saving your key, you must review and confirm the **Privacy & Data Impact Review**.
3. **Track without AI (Skip for now)**
   * Run LifeMirror purely as an offline activity tracker and focus timer. You can configure AI at any time later.

---

### Privacy Boundaries & Data Impact Review (Cloud Mode)
If you opt into Cloud AI, LifeMirror enforces strict boundaries before transmitting any prompts:
* **What Leaves Your Device:** Open application names (e.g. `VS Code`, `Chrome`), window and session titles, duration, and notes attached to reflections.
* **What NEVER Leaves Your Device:**
  * **Incognito Sessions:** Automatically stripped before assembling prompts.
  * **Excluded Domains:** Any websites on your privacy blacklist are permanently blocked from prompt payloads.
  * **Sensory & OS Data:** Keystrokes, passwords, clipboard contents, screen captures, and your local SQLite database are never captured or transmitted.
* **Live Payload Preview:** The setup modal displays the exact JSON payload from your last 3 actual sessions so you can inspect what would leave your machine before confirming.
* **Cost Protection:** Background idle reflection loops are suspended in Cloud mode to prevent unexpected API bills while you are AFK.
* **1-Click Revocation:** Click **"Delete Key & Revoke Cloud Access"** in **Settings → AI** at any time to purge your API key from encrypted storage and revert immediately to offline mode.

---

### AI Processing Modes
Under **Settings → AI**, you can configure:
* **On-Demand Mode (Recommended, Default):** Background neural network passes (idle reflections, automated tagging, vector embeddings) remain suspended. Intelligence runs strictly when you click *Reflect with AI*, query *Chat*, or open a *Catch-up* brief. This keeps your machine cool, fans silent, and battery life maximized.
* **Continuous Background Mode:** Pre-indexes memory nodes in the background every 60 seconds (best suited for plugged-in desktop workstations with dedicated GPUs; automatically dormant on Cloud mode).
* **Fail-Safe Circuit Breaker:** When Ollama is stopped or unreachable, LifeMirror detects it in sub-second time (600ms probe) and enters complete dormancy—no hanging connections, retry storms, or CPU spikes.

### Using Reflections and Chat
In the **Ask LifeMirror** sidebar on the right:
* Review your **Top Project**, **Longest block**, and **Focus Time** summary card along with rotating insight cards (`Today`, `Useful Research`, etc.).
* Ask natural-language questions about your productivity (*"Summarize my day"*, *"What broke my focus?"*, *"Draft a standup update"*, or click **Suggest Questions**). All chat queries respect your incognito and domain exclusion filters. When AI is not yet configured, the sidebar displays a compact **AI not connected → Connect AI** banner.

> For advanced Ollama setup and cross-platform installation instructions, see the [Ollama Configuration Guide](OLLAMA_SETUP.md). Detailed engineering specifications are available in the [AI Integration Guide](AI_INTEGRATION.md).

---

## 4. Key Application Features (v1.5.0)

### 🌊 Living S-Curve River Timeline & The Estuary of Time
Scroll through a winding serpentine infographic mapping your computer usage. Monitored active OS window sessions sit alongside browser tab events in context-aware chapters.
* **The Estuary of Time:** The currently active task breathes with dual-frequency out-pulsing rings (`animate-ping` & `animate-pulse`), a glowing emerald halo, and a live `FLOWING · {duration}` badge ticking up smoothly second-by-second.
* **Timeline App Icons & Dynamic Favicons:** Displays dynamic website favicons and custom brand-colored vector icons (VS Code, Discord, Slack, terminal, Spotify, Figma, etc.) for popular desktop applications.
* **Context-Aware Chapters & Compact / Expanded Cards:** Activities are automatically grouped by project/workspace affinity and tool flow (< 300s), absorbing fleeting micro-detours (< 120s) into focus purity metrics (`96% purity • 1 detour`). Use the **`Compact`** / **`Expanded`** toggle at the top of the river (or the minimize/maximize icon on any individual card) to control card density; in Compact mode, longer reflections show a 2-line preview with an inline **`more`** / **`less`** toggle.
* **Truthful Session Drawer Breakdown:** Clicking any chapter opens the Session Drawer (`TimelineSidebar`), attributing browser tabs and editor files strictly to their matching parent application and time window without double-counting concurrent background events.
* **Day 1 Zero-State Grace & Interactive Studio Demo River:** On a fresh morning or zero-activity day, click `[ ✨ Experience Interactive River (Demo) ]` to immediately explore a 3-node simulated river (`Figma`, `Cursor`, `Google Chrome`) with full keyboard haptics and a floating `[ Exit Demo ]` banner.

---

### 🎹 Keyboard Instrument Navigation & Tactile Audio Haptics
LifeMirror is designed to be played like a fine musical instrument without reaching for your mouse:
* **`J` / `K`**: Glide down and up the river nodes with acoustic woodblock ticks.
* **`Space`**: Open and inspect the highlighted node's Journey Trail drawer.
* **`Escape`**: Dismiss drawers, overlays, and modals instantly (or cancel an inline note edit inside the drawer first).
* **`⌘M` / `Ctrl+M`**: Toggle the tactile Web Audio synthesizer on or off (also configurable with a live **Preview** button in **Settings → General → Sound Effects**).
* **`⌘D` / `Ctrl+D`**: Toggle the distraction-free **Focus Mode** instrument.
* **`⌘K` / `Ctrl+K`**: Summon the Universal Celestial Spotlight Command Palette.

---

### ⚡ Universal ⌘K Celestial Spotlight Command Palette
Press **`⌘K`** (or click the search bar in the header) from anywhere in the application—even inside Focus Mode—to open the global command palette:
* **Instant Actions**: Execute core workflows immediately (`Wrap Up Day`, `Set Today's Goal`, `Enter / Exit Focus Mode`, `Mute / Enable Sound Effects`, `Switch Theme to Light / Dark / System`, `Export Markdown`, `Turn On / Off Incognito`, `Focus Soundtrack`, `Jump to Today`, `Open Notes / Switch to Timeline`, `Settings`).
* **Omni-Search**: Search across past chapters, memories, and app categories with instant arrow-key navigation (`↑` / `↓`) and `Enter` execution.
* **Category Filter Pills**: Quickly filter between `All Results`, `Actions`, `Memories`, and `Chapters`.

---

### 🌅 Daily Goal & Morning Prelude
Begin your day with conscious intention rather than reactive distraction—without unsolicited startup popups:
* **Inline Daily Goal Anchor**: Type directly into **"What matters today?"** at the top of today's river and press `Enter` (`Set ↵`). When active, your goal anchors to the top of the river with a `Guarded` shield badge (when distraction rules are active), a 1-click edit pencil (`✏️`) to open the Daily Goal modal, and a `Done` button.
* **1-Click Presets (`Set Today's Goal`)**: Open via `⌘K` → **Set Today's Goal** or the pencil button to select from preset tags (`⚡ Deep Architecture Refactor`, `🎨 Design & Polish UI`, `🐛 Bug Triage & Hardening`, `📝 Writing & Strategy`) or write your own custom focus goal.

---

### 🌙 Daily, Weekly & Monthly Reviews + Flow Postcards
Close your day and week with intentional celebration rather than cognitive fatigue:
* **Review Ceremony (`Review` / `Weekly Review` / `Monthly Review`)**: Click **Review** in the timeline toolbar (or **Close the day →** at the bottom of today's river) to compile the period note and open the review modal. Review your top sculpted chapters, add inline **Personal Reflections** right inside the modal, read the AI's synthesis, and watch a 5-second cinematic playback reel of your flow.
* **📸 "Proof of Craft" High-Resolution Flow Postcard Exporter**:
  Click `[ 📸 Export Postcard ]` (or `[ 📸 Export Tapestry ]`) to instantly generate a 1200x675 2x Retina dark-mode visual artifact. Features ambient auroras, serpentine milestone paths, purity metrics, top craft chapters, and literary quotes. Automatically copies the PNG image to your system clipboard and downloads the file.
* **Save to Notes**: Click **Save to Notes** to permanently save the compiled review into your local Markdown Notes folder.

---

### 🛡️ 1-Click Privacy Scalpel & Physical Erasure
* **Drawer-Header Domain Exclusion**: Inspect any chapter in the Session Drawer and click `[ 🛡️ ]` to instantly exclude the dominant domain and scrub historical logs without leaving the timeline.
* **Granular Journey Scalpel**: Every row in the Journey Trail breakdown features an inline `[ 🛡️ ]` button to surgically exclude specific sub-domains or web applications.
* **Domain Exclusion Settings**: Open **Settings → Privacy → Excluded Domains (Never Track)** to manage exclusions, preview purges, or toggle quick preset pills (`chase.com`, `paypal.com`, `bankofamerica.com`, `wellsfargo.com`, `mychart.org`).
* **Physical Erasure**: Deleting activities executes SQLite's `PRAGMA secure_delete = ON` and WAL truncation, overwriting freed pages on disk. Personal notes remain safe in unattached storage (**View Notes**).
* **URL Sanitization & Search Query Masking**: Strips query parameters (`?token=...`, `#...`) and automatically masks search queries across major search engines (Google, Bing, DuckDuckGo, Brave, etc.) to the engine name.

---

### 🧘 Focus Mode (`⌘D`) & Distraction Blocker
* **Focus Mode (`⌘D`)**: Opens a calm, distraction-free **Focus Instrument** featuring your active goal (or inline goal prompt), a breathing 90-minute SVG progress ring with live elapsed timer and `25m` / `50m` / `90m` milestone chimes, Soundtrack selector, and `Pick Up Last Thread`.
* **Distraction Blocker (`Settings → Privacy → Distraction Blocker`)**:
  * **Guard Modes**: Choose **With Goal** (active only when Today's Goal is set) or **Always** (guard continuously).
  * **Goal-Keyword Exemptions**: Optionally exempt rules mentioned in Today's Goal (e.g., setting `"Publish YouTube demo"` allows `youtube.com` for that session).
  * **URL-Aware Matching & 5-Minute Snooze**: Evaluates app names, window titles, and browser URLs against your active rules (seeded with `youtube`, `twitter`, `reddit`, `netflix`). The gentle reminder toast displays your active goal, snoozes for 5 minutes when dismissed, and links straight to **Settings → Privacy**.
* **Incognito Mode**: Instantly freezes focus tracking and tab logging, displays a glassmorphic privacy blur, and shifts AI memory to volatile RAM.

---

---

## 5. Knowledge Vault & Autonomous LLM Wiki

LifeMirror Desktop includes an autonomous **Knowledge Vault & LLM Wiki** inspired by Andrej Karpathy's personal LLM Wiki architecture and Steve Krug's classic usability handbook *Don't Make Me Think*. It bridges the gap between passive computer activity tracking and active personal knowledge management.

### Local-First & Obsidian-Native
All notes are stored directly on your computer's filesystem in standard Markdown with YAML frontmatter:
* **Default Directory:** `~/Documents/LifeMirror Vault/` (on Windows: `C:\Users\<User>\Documents\LifeMirror Vault\`).
* **Open Format:** 100% interoperable with [Obsidian](https://obsidian.md), Logseq, VS Code, iA Writer, or any plain-text tool.
* **Bidirectional Linking:** Uses standard Obsidian `[[wikilinks]]` and aliased links (`[[projects/lifemirror|LifeMirror]]`) throughout.
* **1-Click External Editing:** Click the external-open button inside **Notes** to launch the active note or folder in Obsidian or your default Markdown editor. Configure or archive your notes directory under **Settings → General → Notes Folder**.

### Vault Directory Hierarchy
```text
~/Documents/LifeMirror Vault/
├── index.md             # Hub linking all projects, topics, and periodic reviews
├── log.md               # Master chronological activity append log
├── projects/            # Project hubs auto-synced from memory nodes and custom notes
│   ├── lifemirror-desktop.md
│   └── website.md
├── topics/              # Concept and research synthesis pages
│   ├── rust-tauri.md
│   └── sqlcipher-encryption.md
├── sessions/            # Deep-dive work session notes compiled from timeline events
│   ├── 20261116_0930_backend-refactor.md
│   └── 20261116_1430_timeline-geometry.md
├── periodic/            # 3-tier hierarchical periodic reviews
│   ├── daily_2026-11-16.md
│   ├── weekly_2026-W47.md
│   └── monthly_2026-11.md
└── .trash/              # Safe staging folder for archived or deleted notes
```

---

### "Don't Make Me Think" 3-Tier Drill-Down Hierarchy
A common failure of automated journaling is dumping dozens of raw, fragmented session links into macro reviews, resulting in visual clutter and cognitive fatigue. LifeMirror implements a strict, 3-tier progressive disclosure hierarchy:

1. 🗓️ **Monthly Reviews (`periodic/monthly_YYYY-MM.md`)**:
   * Features an **Executive Synthesis** card summarizing month-long momentum, top projects, and active focus hours.
   * Links **exclusively to the Weekly Reviews** contained in that month (`[[periodic/weekly_2026-W47|Week 47 (Nov 16 – Nov 22)]]`) with duration badges.
   * **Zero micro-sessions**: Macro reviews remain high-level, readable, and clutter-free.
2. 📅 **Weekly Reviews (`periodic/weekly_YYYY-Www.md`)**:
   * Summarizes weekly accomplishments and highlights key focus patterns.
   * Links **exclusively to the 7 Daily Reviews** of that week (`[[periodic/daily_2026-11-16|Monday, Nov 16]]`) with active durations and primary projects. Offline or rest days are gently labeled (`*(Offline / Rest)*`).
   * **Zero micro-sessions**: Keeps weekly planning and retrospectives fast and scannable.
3. ☀️ **Daily Reviews (`periodic/daily_YYYY-MM-DD.md`)**:
   * Summarizes the day's focus, top applications, and focus duration.
   * Curates and links only **Major Work Sessions** (>2 minutes) using clean, human-readable labels:
     `[[sessions/20261116_0930_backend-refactor|09:30 AM – Backend Refactor (45m)]]`.
   * Completely eliminates raw filenames and noisy sub-second clicks.

### Executive KPI Dashboards & Interactive Breadcrumbs
Every periodic note opens with a clean executive dashboard strip:
* ⏱️ **Active Duration:** Formatted time (e.g. `5h 24m`).
* 🚀 **Top Project:** Primary project name with icon.
* 📅 **Review Horizon:** `Daily Review`, `Weekly Review`, or `Monthly Review`.
* ✨ **Coverage:** Metric showing active days, weeks, or curated sessions.
* **Interactive Breadcrumbs:** A clickable navigation bar at the top of every note (`> [[index|🏠 Hub]] > [[periodic/weekly_2026-W47|📅 Week 47]] > **Day Review**`) allows instant 1-click drill-up.
* **Native Markdown Tables:** Automatically renders clean tables with column alignment, hover states, and wikilink integration.

---

### Timeline Integration & Session Drawer
You can compile and interact with notes without ever leaving your workflow:
* **1-Click Review Button:** In the timeline header, click **Review** (or **Weekly Review** / **Monthly Review** when viewing weeks or months) to synthesize the selected period into your Markdown Notes folder.
* **Session Drawer (`TimelineSidebar`):** Click any activity node on your serpentine timeline:
  * **Activity Breakdown Tab:** View non-overlapping time slices, sub-events, domains, and durations attributed strictly to their matching parent apps.
  * **Session Note Tab:** Click to generate a structured markdown note (with local human-readable timestamps and deduplicated reflections).
  * **✨ Enrich with AI:** Summarize key breakthroughs and context using your local model.
  * **Inline Editor:** Edit markdown directly with a built-in monospace editor.
  * **Safe Deletion:** Move the note to the vault `.trash/` staging folder with a confirmation prompt.

---

### Notes Explorer (`WikiVaultView`)
Click **"Notes"** in the top navigation tab (or press `⌘K` → **Open Notes**) to enter the full-screen notes browser:
* **Clean 1-Row Shelf Filters:** Filter notes across **`All`**, **`Reviews`** (daily/weekly/monthly summaries), **`Projects`**, and **`General`** (topics & hub), while raw auto-generated `sessions/` logs and `log.md` stay hidden unless you actively search.
* **Clean Reading Mode:** YAML frontmatter metadata stays hidden behind the glass while executive KPI tiles and clickable `[[wikilinks]]` remain front and center.
* **Note Management:** Create new notes (`+`), search titles and paths with real-time filtering, edit raw markdown, or archive the notes folder safely to `.trash/` via **Settings → General → Notes Folder → Reset & archive notes folder…**.
* **Flexible Width Sidepanels:** Drag the vertical divider bar (`cursor-col-resize`) to adjust the sidebar explorer width (220px–600px). Your custom width is automatically saved and remembered.
