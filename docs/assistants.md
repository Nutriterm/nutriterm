# Connect An AI Assistant

An assistant that supports [MCP](https://modelcontextprotocol.io) can read your diary and log food in it. What it logs looks like any other entry and syncs the same way.

**A cloud assistant sends what it reads to its provider**, including food names, notes and your weight. With a model that runs on your own hardware, it stays there.

- [On the same computer](#on-the-same-computer), with the `nutriterm` command
- [Through your own server](#through-your-own-server), with Nutriterm Web

## On The Same Computer

`nutriterm mcp` opens the same diary as the terminal and desktop app. The command comes with the terminal app, so install that too if you only have the desktop app. Your assistant starts it when it needs it. Add `--read-only` after `mcp` if it should only look.

**Claude Code**

```sh
claude mcp add --scope user nutriterm -- nutriterm mcp
```

**Codex**

```sh
codex mcp add nutriterm -- nutriterm mcp
```

**Claude Desktop** — Open **Settings → Developer → Edit Config** and add this. Use the full path that `command -v nutriterm` prints (`where.exe nutriterm` on Windows, with each `\` typed twice). Then quit Claude Desktop and open it again.

```json
{
  "mcpServers": {
    "nutriterm": {
      "command": "/full/path/to/nutriterm",
      "args": ["mcp"]
    }
  }
}
```

**LM Studio** — In the **Program** tab, choose **Install → Edit mcp.json** and add the same block.

## Through Your Own Server

1. Unlock [Nutriterm Web](self-hosting.md#open-your-diary) and open **Settings → Connections**.
2. Name the assistant, choose **Read only** or **Read and log**, and select **Create key**.
3. Copy the key. It’s shown once. Treat it like a password.

The address is the one you open in the browser, with `/mcp` at the end, such as `http://192.168.1.20:8175/mcp` on [your home network](self-hosting.md#home-network). Any other name for the server is refused. The examples use `https://diary.example.org`.

**Open WebUI** — As an administrator, open **Settings → Integrations**. In **Tools**, select **+** and **MCP**. Enter the address, set **Auth** to **Bearer** and paste the key. Use `nutriterm` as the **Connection ID**, then **Verify Connection** and **Save**. If Open WebUI runs in Docker, it needs the HTTPS address, because `host.docker.internal` and container names don’t match.

**Claude Code**

```sh
claude mcp add --scope user --transport http nutriterm https://diary.example.org/mcp --header "Authorization: Bearer YOUR_KEY"
```

**Codex** — Add this to `~/.codex/config.toml` and set `NUTRITERM_KEY` to the key before you start Codex.

```toml
[mcp_servers.nutriterm]
url = "https://diary.example.org/mcp"
bearer_token_env_var = "NUTRITERM_KEY"
```

**LM Studio** — Add this to `mcp.json`.

```json
{
  "mcpServers": {
    "nutriterm": {
      "url": "https://diary.example.org/mcp",
      "headers": { "Authorization": "Bearer YOUR_KEY" }
    }
  }
}
```

“Today” follows the clock of the browser that last unlocked the diary.

## What It Can Do

- **Read** — Foods, days, totals against your goals, trends, recipes and templates.
- **Log** — Foods, labels, templates, weight and water, unless you chose read only. It can also change or delete a food entry and undo its own changes.

It can’t change your goals, settings, sync or keys, and it can’t restore or delete the diary.

If you give your assistant a photo of a meal or label, the assistant reads it and Nutriterm only gets the numbers. Check them, because a photo doesn’t show weights or hidden ingredients.

Searches stay in your diary. A barcode that isn’t there goes to Open Food Facts only if you turned on [**Always look up barcodes online**](logging.md#look-up-a-barcode-online).

## Disconnect It

On your server, select **Revoke** beside its name. The key stops working at once. Restoring a [full backup](self-hosting.md#restore-a-full-backup) also leaves out all keys.

On the same computer, remove `nutriterm` from the assistant’s MCP settings. Quit the assistant before you replace the diary file.
