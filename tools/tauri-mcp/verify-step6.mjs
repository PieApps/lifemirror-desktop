import { createMcpClient } from "./test-mcp-client.mjs";

async function main() {
  console.log("Connecting to MCP server...");
  const { client, transport } = await createMcpClient();
  console.log("Connected to MCP server!");

  try {
    // 1. ping
    console.log("\n--- Step 6.1: ping ---");
    const pingRes = await client.callTool({
      name: "ping",
      arguments: {},
    });
    console.log("ping result:", JSON.stringify(pingRes, null, 2));
    if (pingRes.isError) throw new Error("ping failed");

    // 2. list windows
    console.log("\n--- Step 6.2: manage_window (list) ---");
    const listRes = await client.callTool({
      name: "manage_window",
      arguments: {
        operation: "list",
      },
    });
    console.log("list windows result:", JSON.stringify(listRes, null, 2));
    if (listRes.isError) throw new Error("list windows failed");

    // 3. take_screenshot
    console.log("\n--- Step 6.3: take_screenshot ---");
    const screenshotRes = await client.callTool({
      name: "take_screenshot",
      arguments: {
        window_label: "main",
      },
    });
    const imgItem = screenshotRes.content?.find(c => c.type === "image");
    console.log("Screenshot type:", imgItem?.type, "mimeType:", imgItem?.mimeType, "data length:", imgItem?.data?.length || 0);
    if (!imgItem || !imgItem.data || imgItem.data.length < 100) {
      throw new Error("take_screenshot did not return valid image data");
    }

    // 4. get_dom
    console.log("\n--- Step 6.4: get_dom ---");
    const domRes = await client.callTool({
      name: "get_dom",
      arguments: {
        window_label: "main",
      },
    });
    const domText = domRes.content?.[0]?.text || "";
    console.log("get_dom result length:", domText.length);
    if (!domText.includes("LifeMirror Desktop")) {
      throw new Error("get_dom did not return expected content");
    }

    // 5. click an element
    // Let's click the theme toggle button or settings button
    console.log("\n--- Step 6.5: click an element (Theme Toggle) ---");
    const clickRes = await client.callTool({
      name: "click_element",
      arguments: {
        selector_type: "css",
        selector_value: "button[title*='Switch to'], button[title*='Mode']",
        window_label: "main",
      },
    });
    console.log("click_element result:", JSON.stringify(clickRes, null, 2));
    if (clickRes.isError) {
      throw new Error(`click_element failed: ${clickRes.content?.[0]?.text}`);
    }

    // Wait a brief moment
    await new Promise(r => setTimeout(r, 500));

    // 6. type text
    console.log("\n--- Step 6.6: type text (simulate_text_input) ---");
    const typeRes = await client.callTool({
      name: "simulate_text_input",
      arguments: {
        text: "hello from agent",
        delay_ms: 10,
      },
    });
    console.log("simulate_text_input result:", JSON.stringify(typeRes, null, 2));
    if (typeRes.isError) {
      throw new Error("simulate_text_input failed");
    }

    console.log("\n==========================================");
    console.log("ALL 6 CORE TOOLS VERIFIED AND PASSING!");
    console.log("==========================================");

  } catch (err) {
    console.error("Error during verification:", err);
    process.exit(1);
  } finally {
    await transport.close();
  }
}

main().catch(console.error);
