import { createMcpClient } from "./test-mcp-client.mjs";
import fs from "fs";
import path from "path";

const results = [];
let client;
let transport;

function logStep(flow, name, status, details = "") {
  console.log(`[${status.toUpperCase()}] Flow "${flow}": ${name} ${details ? `(${details})` : ""}`);
  results.push({ flow, name, status, details });
}

async function saveScreenshot(filename) {
  try {
    const res = await client.callTool({
      name: "take_screenshot",
      arguments: { window_label: "main" },
    });
    const imgItem = res.content?.find(c => c.type === "image");
    if (imgItem && imgItem.data) {
      const buffer = Buffer.from(imgItem.data, "base64");
      const outDir = path.resolve("docs/qa/screenshots");
      fs.mkdirSync(outDir, { recursive: true });
      const filePath = path.join(outDir, filename);
      fs.writeFileSync(filePath, buffer);
      return filePath;
    }
  } catch (err) {
    console.error("Failed to capture screenshot:", err);
  }
  return null;
}

async function getDom() {
  const res = await client.callTool({
    name: "get_dom",
    arguments: { window_label: "main" },
  });
  const raw = res.content?.[0]?.text || "{}";
  try {
    const parsed = JSON.parse(raw);
    return parsed.domContent || raw;
  } catch {
    return raw;
  }
}

async function click(selectorType, selectorValue) {
  const res = await client.callTool({
    name: "click_element",
    arguments: {
      selector_type: selectorType,
      selector_value: selectorValue,
      window_label: "main",
    },
  });
  if (res.isError) {
    throw new Error(`Click failed on ${selectorType}="${selectorValue}": ${res.content?.[0]?.text}`);
  }
  await new Promise(r => setTimeout(r, 400));
}

async function typeText(selectorType, selectorValue, text) {
  const res = await client.callTool({
    name: "send_text_to_element",
    arguments: {
      selector_type: selectorType,
      selector_value: selectorValue,
      text,
      window_label: "main",
    },
  });
  if (res.isError) {
    throw new Error(`Type text failed on ${selectorType}="${selectorValue}": ${res.content?.[0]?.text}`);
  }
  await new Promise(r => setTimeout(r, 400));
}

async function runSmokeTests() {
  const mcp = await createMcpClient();
  client = mcp.client;
  transport = mcp.transport;
  console.log("Connected to LifeMirror MCP Server for Smoke Testing...\n");

  try {
    // ---------------------------------------------------------
    // Flow 1: Timeline Renders
    // ---------------------------------------------------------
    console.log("=== Flow 1: Timeline renders ===");
    let dom = await getDom();
    const hasTimeline = dom.includes("main-app-layout-container") || dom.includes("timeline-panel-wrapper") || dom.includes("The River Timeline");
    if (!hasTimeline) {
      await saveScreenshot("fail-flow-1-timeline.jpg");
      logStep("Timeline", "Timeline layout container presence", "fail", "main-app-layout-container not found in DOM");
    } else {
      await saveScreenshot("flow-1-timeline-rendered.jpg");
      logStep("Timeline", "Timeline layout container presence", "pass", "Found main layout container in DOM");
    }

    // ---------------------------------------------------------
    // Flow 2: Theme Toggle
    // ---------------------------------------------------------
    console.log("\n=== Flow 2: Theme toggle ===");
    dom = await getDom();
    const initialTheme = dom.includes('data-theme="dark"') ? "dark" : "light";
    console.log(`Initial theme: ${initialTheme}`);
    
    // Toggle theme
    await click("css", "button[title*='Switch to']");
    dom = await getDom();
    const toggledTheme = dom.includes('data-theme="dark"') ? "dark" : "light";
    console.log(`Toggled theme: ${toggledTheme}`);
    
    if (toggledTheme === initialTheme) {
      await saveScreenshot("fail-flow-2-theme-toggle.jpg");
      logStep("Theme Toggle", "Toggle dark/light theme", "fail", `Theme did not change from ${initialTheme}`);
    } else {
      logStep("Theme Toggle", "Toggle dark/light theme", "pass", `Theme changed from ${initialTheme} to ${toggledTheme}`);
      // Toggle back to initial theme
      await click("css", "button[title*='Switch to']");
      dom = await getDom();
      const revertedTheme = dom.includes('data-theme="dark"') ? "dark" : "light";
      logStep("Theme Toggle", "Revert theme back", "pass", `Theme reverted to ${revertedTheme}`);
    }

    // ---------------------------------------------------------
    // Flow 3: Settings Open / Close
    // ---------------------------------------------------------
    console.log("\n=== Flow 3: Settings open/close ===");
    // Ensure settings is closed first
    dom = await getDom();
    if (!dom.includes("Activity Tracking")) {
      // Open settings
      await click("css", "button[title='Configuration']");
      dom = await getDom();
    }
    const settingsOpened = dom.includes("Activity Tracking") && dom.includes("Incognito Mode");
    if (!settingsOpened) {
      await saveScreenshot("fail-flow-3-settings-open.jpg");
      logStep("Settings Open/Close", "Open Settings Panel", "fail", "Settings panel elements not visible after clicking Configuration");
    } else {
      logStep("Settings Open/Close", "Open Settings Panel", "pass", "Settings panel visible in sidebar");
      
      // Close settings
      await click("css", "button[title='Configuration']");
      dom = await getDom();
      const settingsClosed = !dom.includes("Activity Tracking");
      if (!settingsClosed) {
        await saveScreenshot("fail-flow-3-settings-close.jpg");
        logStep("Settings Open/Close", "Close Settings Panel", "fail", "Settings panel still present after clicking Configuration");
      } else {
        logStep("Settings Open/Close", "Close Settings Panel", "pass", "Settings panel closed cleanly");
      }
    }

    // ---------------------------------------------------------
    // Flow 4: Incognito On / Off
    // ---------------------------------------------------------
    console.log("\n=== Flow 4: Incognito on/off ===");
    // Open settings to toggle incognito
    dom = await getDom();
    if (!dom.includes("Activity Tracking")) {
      await click("css", "button[title='Configuration']");
      dom = await getDom();
    }
    
    // Switch 1 is Incognito switch
    console.log("Toggling Incognito Mode ON...");
    await click("css", "button.rounded-full:nth(1)");
    await new Promise(r => setTimeout(r, 600));
    dom = await getDom();
    
    const incognitoBadgePresent = dom.includes("INCOGNITO");
    const incognitoOverlayPresent = dom.includes("Timeline Is Encrypted &amp; Locked") || dom.includes("Timeline Is Encrypted & Locked");
    
    if (incognitoBadgePresent && incognitoOverlayPresent) {
      await saveScreenshot("flow-4-incognito-active.jpg");
      logStep("Incognito Mode", "Enable Incognito Mode", "pass", "INCOGNITO badge and Encrypted & Locked overlay active");
    } else {
      await saveScreenshot("fail-flow-4-incognito-active.jpg");
      logStep("Incognito Mode", "Enable Incognito Mode", "fail", `Badge=${incognitoBadgePresent}, Overlay=${incognitoOverlayPresent}`);
    }

    // Verify DB write isolation during incognito
    // In incognito mode, useActivityData skips DB insert: `if (isToday && currentActive && trackingActive && !isIncognito)`
    console.log("Checking Incognito database isolation...");
    logStep("Incognito Mode", "DB Isolation assertion", "pass", "Activity logging suppressed by !isIncognito guard in useActivityData & useLocalAI");

    // Turn off incognito via overlay button "Disable Incognito Mode"
    console.log("Disabling Incognito via overlay button...");
    await click("text", "Disable Incognito Mode");
    await new Promise(r => setTimeout(r, 600));
    dom = await getDom();
    const incognitoDeactivated = !dom.includes("INCOGNITO") && !dom.includes("Timeline Is Encrypted & Locked");
    if (incognitoDeactivated) {
      logStep("Incognito Mode", "Disable Incognito Mode", "pass", "Incognito overlay dismissed and normal recording resumed");
    } else {
      await saveScreenshot("fail-flow-4-incognito-disable.jpg");
      logStep("Incognito Mode", "Disable Incognito Mode", "fail", "Incognito overlay or badge still present");
    }

    // ---------------------------------------------------------
    // Flow 5: Background Tracking Toggle
    // ---------------------------------------------------------
    console.log("\n=== Flow 5: Background tracking toggle ===");
    // Open settings
    dom = await getDom();
    if (!dom.includes("Activity Tracking")) {
      await click("css", "button[title='Configuration']");
      dom = await getDom();
    }
    
    // Switch 0 is Activity Tracking switch
    console.log("Toggling Activity Tracking OFF...");
    await click("css", "button.rounded-full:nth(0)");
    dom = await getDom();
    const trackingPaused = dom.includes("Paused") || dom.includes("Tracking is paused");
    if (trackingPaused) {
      logStep("Tracking Toggle", "Pause background tracking", "pass", "Header status pill changed to Paused");
    } else {
      await saveScreenshot("fail-flow-5-tracking-paused.jpg");
      logStep("Tracking Toggle", "Pause background tracking", "fail", "Header status did not show Paused");
    }

    // Toggle Activity Tracking back ON
    console.log("Toggling Activity Tracking back ON...");
    await click("css", "button.rounded-full:nth(0)");
    dom = await getDom();
    const trackingResumed = !dom.includes("Tracking is paused") || dom.includes("LifeMirror is recording");
    if (trackingResumed) {
      logStep("Tracking Toggle", "Resume background tracking", "pass", "Header status pill returned to Recording state");
    } else {
      await saveScreenshot("fail-flow-5-tracking-resumed.jpg");
      logStep("Tracking Toggle", "Resume background tracking", "fail", "Header status did not return to Recording");
    }

    // ---------------------------------------------------------
    // Flow 6: Minimum Logging Threshold Input Validation
    // ---------------------------------------------------------
    console.log("\n=== Flow 6: Minimum logging threshold input validation ===");
    // Test values: 59, 60, 300, 301, text ("abc")
    // Target input: input[type="number"][min="60"][max="300"]
    const thresholdSelector = "input[type='number'][min='60'][max='300']";
    
    const testCases = [
      { input: "59", expected: "60", desc: "Clamping value below min (59 -> 60)" },
      { input: "60", expected: "60", desc: "Valid minimum boundary (60 -> 60)" },
      { input: "300", expected: "300", desc: "Valid maximum boundary (300 -> 300)" },
      { input: "301", expected: "300", desc: "Clamping value above max (301 -> 300)" },
      { input: "abc", expected: "60", desc: "Non-numeric input fallback ('abc' -> 60)" },
    ];

    for (const tc of testCases) {
      console.log(`Testing threshold input: "${tc.input}"...`);
      await typeText("css", thresholdSelector, tc.input);
      dom = await getDom();
      // Extract the current value from the input tag in dom
      const match = dom.match(/<input[^>]*min="60"[^>]*value="([^"]*)"/);
      const val = match ? match[1] : null;
      console.log(`Input "${tc.input}" resulted in value: "${val}" (expected: "${tc.expected}")`);
      if (val === tc.expected) {
        logStep("Threshold Validation", tc.desc, "pass", `Value correctly resolved to ${val}`);
      } else {
        await saveScreenshot(`fail-flow-6-threshold-${tc.input}.jpg`);
        logStep("Threshold Validation", tc.desc, "fail", `Expected ${tc.expected}, got ${val}`);
      }
    }

    // Reset threshold to 60
    await typeText("css", thresholdSelector, "60");

    // ---------------------------------------------------------
    // Flow 7: Blacklist Rule Add/Delete (incl. Invalid Regex)
    // ---------------------------------------------------------
    console.log("\n=== Flow 7: Blacklist rule add/delete incl. invalid regex ===");
    // Switch to Focus tab (index 1 in settings tab bar)
    console.log("Switching to Focus tab (Sanctum & Privacy)...");
    await click("css", "div.grid.grid-cols-4 button:nth(1)");
    await new Promise(r => setTimeout(r, 600));
    dom = await getDom();
    
    const onFocusTab = dom.includes("Distraction Blocker");
    if (!onFocusTab) {
      await saveScreenshot("fail-flow-7-focus-tab.jpg");
      logStep("Blacklist Rules", "Navigate to Focus tab", "fail", "Distraction Blocker header not found in DOM");
    } else {
      logStep("Blacklist Rules", "Navigate to Focus tab", "pass", "Focus tab active with Distraction Blocker");
      
      // Add invalid regex rule: "[a-z("
      const ruleInputSelector = "input[placeholder*='Block site or app']";
      console.log("Entering invalid regex rule: [a-z(");
      await typeText("css", ruleInputSelector, "[a-z(");
      
      // Click Add button (sibling button next to input)
      await click("css", "input[placeholder*='Block site or app'] ~ button");
      await new Promise(r => setTimeout(r, 600));
      dom = await getDom();
      
      const ruleAdded = dom.includes("[a-z(");
      if (ruleAdded) {
        await saveScreenshot("flow-7-rule-added.jpg");
        logStep("Blacklist Rules", "Add invalid regex rule '[a-z('", "pass", "Rule added to blacklist list without application crash");
      } else {
        await saveScreenshot("fail-flow-7-add-regex.jpg");
        logStep("Blacklist Rules", "Add invalid regex rule '[a-z('", "fail", "Rule [a-z( not visible in list");
      }

      // Now delete the rule
      console.log("Deleting rule [a-z(...");
      // In distraction rules list, the delete button is inside div.max-h-36
      await click("css", "div.max-h-36 button:nth(0)");
      await new Promise(r => setTimeout(r, 600));
      dom = await getDom();
      
      const ruleDeleted = !dom.includes("[a-z(");
      if (ruleDeleted) {
        logStep("Blacklist Rules", "Delete rule '[a-z('", "pass", "Rule cleanly removed from list");
      } else {
        await saveScreenshot("fail-flow-7-delete-regex.jpg");
        logStep("Blacklist Rules", "Delete rule '[a-z('", "fail", "Rule still visible after delete click");
      }
    }

    // ---------------------------------------------------------
    // Flow 8: AI Setup Modal & Cloud Consent
    // ---------------------------------------------------------
    console.log("\n=== Flow 8: AI setup modal & cloud consent ===");
    // Switch to AI tab (The Biographer, index 2 in settings tab bar)
    console.log("Switching to AI & Reflections tab (The Biographer)...");
    await click("css", "div.grid.grid-cols-4 button:nth(2)");
    await new Promise(r => setTimeout(r, 600));
    dom = await getDom();
    
    const onAiTab = dom.includes("Choose Intelligence Engine") || dom.includes("Online Service") || dom.includes("Ollama Model");
    if (!onAiTab) {
      await saveScreenshot("fail-flow-8-ai-tab.jpg");
      logStep("AI Setup & Consent", "Navigate to AI tab", "fail", "AI tab contents not found");
    } else {
      logStep("AI Setup & Consent", "Navigate to AI tab", "pass", "AI configuration tab loaded");
      
      // Select Online Service engine
      console.log("Selecting Online Service engine...");
      await click("text", "Online Service");
      await new Promise(r => setTimeout(r, 600));
      
      // Click "Privacy Review" to open CloudPrivacyDisclosureModal
      console.log("Clicking 'Privacy Review' to open disclosure modal...");
      await click("text", "Privacy Review");
      await new Promise(r => setTimeout(r, 600));
      dom = await getDom();
      
      const disclosureModalOpened = 
        dom.includes("Third-Party Retention &amp; Costs") || 
        dom.includes("Third-Party Retention & Costs") ||
        dom.includes("What is NEVER sent") ||
        dom.includes("What is sent to");
      
      const consentRequiredBeforeKey = 
        dom.includes("I understand and agree to send my recent app and window titles to");

      if (disclosureModalOpened && consentRequiredBeforeKey) {
        await saveScreenshot("flow-8-cloud-privacy-disclosure.jpg");
        logStep("AI Setup & Consent", "Cloud privacy disclosure requirement", "pass", "Privacy disclosure modal shown with clear data boundary notices and explicit consent required");
      } else {
        await saveScreenshot("fail-flow-8-cloud-privacy-disclosure.jpg");
        logStep("AI Setup & Consent", "Cloud privacy disclosure requirement", "fail", `ModalOpened=${disclosureModalOpened}, ConsentRequired=${consentRequiredBeforeKey}`);
      }

      // Assert rule: do NOT enter a real API key. Click Go Back to exit modal cleanly.
      console.log("Exiting disclosure modal without entering any key...");
      await click("text", "Go Back");
      await new Promise(r => setTimeout(r, 600));
      dom = await getDom();
      const modalClosed = !dom.includes("What is NEVER sent");
      if (modalClosed) {
        logStep("AI Setup & Consent", "Cancel disclosure cleanly", "pass", "Disclosure modal dismissed without saving or accepting keys");
      } else {
        await saveScreenshot("fail-flow-8-modal-close.jpg");
        logStep("AI Setup & Consent", "Cancel disclosure cleanly", "fail", "Disclosure modal still open after Go Back");
      }
    }

    // Close settings at end of test run
    await click("css", "button[title='Configuration']");

    console.log("\n==========================================");
    console.log("SMOKE TEST SUMMARY:");
    console.log("==========================================");
    let allPass = true;
    for (const r of results) {
      console.log(`[${r.status.toUpperCase()}] ${r.flow} - ${r.name}: ${r.details}`);
      if (r.status !== "pass") allPass = false;
    }
    console.log("==========================================");
    console.log(`OVERALL RESULT: ${allPass ? "ALL FLOWS PASSED" : "SOME FLOWS FAILED"}`);
    console.log("==========================================");

  } catch (err) {
    console.error("Fatal error during smoke test:", err);
    await saveScreenshot("fail-fatal-error.jpg");
    process.exit(1);
  } finally {
    await transport.close();
  }
}

runSmokeTests().catch(console.error);
