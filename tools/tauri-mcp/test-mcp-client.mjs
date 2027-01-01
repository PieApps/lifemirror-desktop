import { Client } from "./mcp-server-ts/node_modules/@modelcontextprotocol/sdk/dist/esm/client/index.js";
import { StdioClientTransport } from "./mcp-server-ts/node_modules/@modelcontextprotocol/sdk/dist/esm/client/stdio.js";
import path from "path";
import { fileURLToPath } from "url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const serverPath = path.join(__dirname, "mcp-server-ts/build/index.js");

export async function createMcpClient() {
  const transport = new StdioClientTransport({
    command: process.execPath,
    args: [serverPath],
    env: {
      ...process.env,
      TAURI_MCP_CONNECTION_TYPE: "ipc",
      TAURI_MCP_IPC_PATH: "/tmp/lifemirror-mcp.sock",
    },
  });

  const client = new Client(
    { name: "lifemirror-tester", version: "1.0.0" },
    { capabilities: {} }
  );

  await client.connect(transport);
  return { client, transport };
}
