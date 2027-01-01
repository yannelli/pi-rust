# MCP server lifecycle (pi-rust extension)

By default pi connects every enabled MCP server of `mcp.json` in the background when a session starts. A server with `"lifecycle": "lazy"` connects only when a session uses it. Upstream pi has no `lifecycle` field.

## Configuration

```json
{
  "lifecycle": "lazy",
  "mcpServers": {
    "github": { "command": "github-mcp", "exposure": "deferred" },
    "docs": { "url": "https://docs.example/mcp", "lifecycle": "eager" }
  }
}
```

- `lifecycle` on a server is `"eager"` (connect when the session starts) or `"lazy"` (connect on first use). pi rejects other values with `server "<name>": lifecycle must be "eager" or "lazy"`.
- The top-level `lifecycle` is the default for servers that do not set their own. Without it, the default is `"eager"`. When the global and the trusted project `mcp.json` both set it, the project value applies.
- A project `.pi/mcp.json` can override `lifecycle` of a global server, like `enabled`, `exposure`, and `toolExposure`.
- `/mcp` shows the lifecycle in the server menu: **Connect: at startup** or **Connect on first use**. Choose the item to switch. pi saves the change to the `mcp.json` that defines the server, or to its project override. pi writes `"lifecycle"` even for `"eager"`, because the top-level default can be `"lazy"`.
- `pi mcp add <server> --lifecycle lazy ...` adds a lazy server.
- Servers that extensions register and servers that an ACP client sends always connect when the session starts.
- Add `"$schema": "https://pi-rust.com/schemas/mcp.schema.json"` to `mcp.json` for validation and completion in your editor.

## Tool cache

Each time a server from `mcp.json` lists its tools, pi saves the list to `<agent dir>/mcp-cache/<server>.json`. `pi mcp list` also saves it. In the file name, each byte of the server name other than a letter, a digit, `_`, or `-` becomes `%XX`, for example `Google%20Drive.json`. When the encoded name is longer than 200 bytes, pi cuts it and adds `%` and a hash of the server name. The file holds:

- Each tool as the server sent it: the name, title, description, input and output schemas, and annotations.
- The server instructions.
- A SHA-256 fingerprint of the config file path and the connection settings.

The connection settings are `type`, `command`, `args`, `env`, `cwd`, `url`, `headers`, `oauth`, and `auth`. A change to one of them invalidates the saved list. A change to `exposure`, `toolExposure`, `description`, `timeout`, `enabled`, or `lifecycle` keeps it.

pi does not save the tools of extension servers and ACP client servers.

## When a lazy server connects

At the start of a session, a lazy server with a valid tool cache registers the saved tools with its configured exposure. These see the saved tools without a connection:

- `tool_search`
- codemode `api()`, `searchTools()`, and `describeNamespace()`
- The `mcp_servers` and `codemode` prompt sections
- `direct` declarations

`/mcp` shows the server as `idle, connects on first use`.

A lazy server connects in these cases:

- A call of one of its tools, directly or from a codemode script. pi connects the server, waits for it up to its `timeout` (default 60 seconds), and runs the call on the live server. The live tool list replaces the saved one and updates the cache. If the server does not connect, the call fails with one of these tool errors:
  - `MCP server "<name>" failed to connect: <reason>`
  - `MCP server "<name>" did not connect within <n>s.`
  - The sign-in message of an OAuth server.
- `tool_search`, when the server has no valid tool cache. pi connects these servers first and then runs the tool.
- A codemode script's call of one of its tools by name (`tools.mcp__<server>__<tool>`), or a lookup that names the server, such as `api("<server>")`, when the server has no valid tool cache. Until then, the `codemode` section lists the server as connecting, like a server still connecting at startup. The call or lookup connects the server and waits for it, a minute at most. A search across namespaces does not connect it.
- The first prompt, when the server has `direct` tools and no valid tool cache. A lazy server with a valid cache does not connect for the first prompt.
- `pi.callMcpTool` and the native method `mcp.callTool`.
- **Connect** in the `/mcp` server menu, or `/mcp reconnect <server>`.
- A switch to **Connect: at startup** in `/mcp`.

The resource tools (`list_mcp_resources`, `list_mcp_resource_templates`, `read_mcp_resource`) reach a lazy server only after it connects. pi does not disconnect an idle server.
