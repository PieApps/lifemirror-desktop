# LifeMirror: Core Capabilities & Use Cases

LifeMirror has evolved from a simple time-tracker into an **Autonomous Semantic Memory Graph**. By combining background OS-level telemetry with local AI (Ollama), it completely eliminates the need for manual time-sheeting and intelligently organizes your digital life into a searchable, interactive timeline.

Below is a comprehensive guide to what the application is now capable of, complete with concrete examples.

---

## 1. Autonomous Semantic Memory Generation
Instead of forcing you to review thousands of raw window focus events and browser tab switches, LifeMirror automatically clusters raw events into cohesive semantic blocks using local LLMs. 

**How it works:**
The background pipeline collects your OS window events and browser tab URLs. Every night (or during idle periods), the **Memory Engine** processes these logs. It identifies when you switched contexts, extracts the technologies and projects you were working on, and writes a human-readable summary.

**Example Use Case:**
- **Raw Data:** 142 tab switches between `github.com/pieapps`, `localhost:1420`, `VS Code - db.rs`, and `StackOverflow: Rust Sqlite JOIN`.
- **AI Semantic Output:** The timeline collapses these 142 events into a single beautiful block titled **"Backend Database Refactoring"**, tagged with `[Rust]`, `[SQLite]`, and `[Tauri]`.
- **Interaction:** If you click the block on your timeline, it expands an accordion to reveal the exact 142 raw activities hidden inside, proving its work.

## 2. Natural Language Semantic Search
Because every Semantic Memory block is embedded into a dense vector space using `nomic-embed-text`, you can search your history using concepts and ideas rather than exact keyword matches.

**Example Use Case:**
- **Query:** You search for *"When was I researching how to embed LLMs locally?"*
- **Result:** The system bypasses exact keyword matching and retrieves a Semantic Memory titled *"Investigating Local AI Models"*. 
- **Action:** Clicking the search result instantly jumps your timeline to that specific Tuesday three weeks ago, allowing you to see exactly which articles you read and what GitHub repos you had open that day.

## 3. Distraction Blocker (Today's Goal)
LifeMirror doesn't just passively record; it actively helps you stay focused.

**How it works:**
At the top of today's timeline, you can type Today's Goal (`"What matters today?"`, e.g., *"Writing the Q3 Marketing Plan"*), or configure the **Distraction Blocker** in **Settings → Privacy** to guard either **With Goal** or **Always**. Rules evaluate active application names, window titles, and browser URLs—and when **Allow if mentioned in Today's Goal** is enabled, sites mentioned in your goal (such as YouTube Studio while *"Publish YouTube launch video"*) are automatically allowed.

**Example Use Case:**
- **Scenario:** You set Today's Goal: *"Fixing the React timeline bugs."*
- **Action:** Ten minutes later, you open Twitter/X.
- **Intervention:** The tracker flags the distraction against your rules and records a blocked event, surfacing a gentle **Focus Reminder** toast showing your active goal (with a **5m Break** snooze or link to Privacy settings) and plotting a **Blocked** marker on your timeline without sending data to the cloud.

## 4. Cryptographic Incognito Mode
Because LifeMirror operates entirely on your local machine, your privacy is paramount. 

**Example Use Case:**
- **Scenario:** You are about to check your personal banking or open a confidential client document.
- **Action:** You click the "Incognito" button in the header.
- **Result:** The database immediately halts all insertions. A visual lock overlay drops down over the timeline UI, explicitly confirming that nothing is being recorded. The app effectively "goes to sleep" until you explicitly disable Incognito Mode.

## 5. Automated Daily & Weekly Summaries
LifeMirror eliminates the Friday afternoon scramble to remember what you worked on all week for your standup or timesheet.

**Example Use Case:**
- **Scenario:** Your manager asks for a status update on what you accomplished this week.
- **Action:** You open the LifeMirror timeline, switch to **Week**, and press `⌘K` → **Export Markdown** (or click **Weekly Review**).
- **Result:** LifeMirror aggregates all your activity and session summaries for the week into a clean Markdown document, highlighting total hours per project and category.

## 6. Context-Aware AI Chat (Ask LifeMirror)
The built-in **Ask LifeMirror** assistant acts as a second brain that already knows what you've worked on.

**Example Use Case:**
- **Scenario:** You open the **Ask LifeMirror** sidebar.
- **Action:** You ask: *"What was the exact terminal command I used to compile the Android build last Thursday?"*
- **Result:** The AI queries your memory graph, finds the exact session from Thursday, extracts the raw terminal window logs associated with it, and hands you the command without you ever needing to grep your bash history.

## 7. Intelligent Session Recap ("Where You Left Off")
LifeMirror eliminates the "What was I doing?" problem that occurs after switching contexts or returning from time off. It reconstructs your working context instead of showing a raw list of events.

**Example Use Case:**
- **Scenario:** You return to the LifeMirror project codebase after a two-week break.
- **Action:** You click **Resume** on your active session (or **Resume Last Task** inside Focus Mode).
- **Result:** The system aggregates your most recent session summaries, the files you last touched (like `db.rs`), and your session notes. The LLM generates a concise brief.
- **Outcome:** The **Where You Left Off** card shows your current status, your **Suggested Next Step**, **What You Were Doing**, and clickable links directly back to **Recent Files** and **Links & Docs**. You are back in flow in under 30 seconds.

## 8. Local Markdown Notes Folder
LifeMirror bridges the gap between passive OS tracking and active note-taking by saving your workday into an Obsidian-compatible local Markdown folder in `~/Documents/LifeMirror Vault/`.

**Example Use Case:**
- **Scenario:** You want to maintain a personal wiki in Obsidian documenting your engineering breakthroughs, without manually writing daily logs or linking files.
- **Action:** 
  1. Click **Review** in the timeline header (or **Close the day →** at the bottom of the timeline) to compile today's review and save it to Notes.
  2. Click on a 2-hour coding session on the timeline to open the Session Drawer, then click **Summarize with AI** and **Save to Notes**.
  3. Switch to the **Notes** tab (or click the external open icon to view it in Obsidian).
- **Result:** 
  - LifeMirror compiles a daily review (`periodic/daily_2026-11-16.md`) with summary tiles (Active Duration, Top Project, Coverage) and clean human-readable links to your major work sessions.
  - Your session is saved to `sessions/20261116_1430_backend-refactor.md` with an AI-generated summary, touched files, and an entry in `log.md`.
  - When reviewing your month, `periodic/monthly_2026-11.md` links cleanly to Weekly reviews (`[[periodic/weekly_2026-W47|Week 47]]`) with zero micro-session clutter.
- **Outcome:** You have an interlinked Markdown notes folder that you own 100% on your local disk.

---

### Summary
LifeMirror is now a fully functional, privacy-first, autonomous time-tracking engine and personal knowledge system. It handles the raw data collection, the AI semantic processing, the vector search, the UI visualization, and the structured Markdown wiki synthesis—all while ensuring your data never leaves your local machine.
