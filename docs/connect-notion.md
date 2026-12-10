# Connect your Notion workspace

Runtion reads and writes through a Notion **internal integration**. It sees exactly the pages you share with it, nothing else. Setting one up takes about two minutes.

## 1. Make the integration

1. Open [notion.so/profile/integrations](https://www.notion.so/profile/integrations) and choose **New integration**.
2. Name it (Runtion), pick the workspace, and keep the type **Internal**.
3. Under **Capabilities**, turn on:
   - **Read content**, **Update content** and **Insert content**: needed to show pages, tick to-dos, edit text, add lines and pages, and move pages to the trash.
   - **Read comments** and **Insert comments**: needed for the comments pane. Without them the pane says so and the rest of the app works.
   - **User information without email**: lets the account row show your first name.
4. Save, then copy the **Internal integration secret**. It starts with `ntn_`.

## 2. Share pages with it

An integration starts with access to nothing. For each top-level page you want in Runtion:

1. Open the page in Notion.
2. Choose **⋯** (top right) → **Connections** → find your integration → **Confirm**.

Sharing a page also shares every page and database inside it, so sharing a few top-level pages usually covers the whole workspace.

## 3. Start Runtion with the secret

The secret is read from the `NOTION_TOKEN` environment variable.

**macOS and Linux**

```sh
export NOTION_TOKEN=ntn_your_secret
runtion            # or: cargo run --release
```

Add the `export` line to `~/.zshrc` or `~/.bashrc` to keep it.

**Windows (PowerShell)**

```powershell
$env:NOTION_TOKEN = "ntn_your_secret"
.\runtion.exe
```

To keep it: `setx NOTION_TOKEN ntn_your_secret`, then open a new terminal.

Without a token Runtion opens a small demo workspace, so you can try it first.

![Runtion with the demo workspace](images/page-light.png)

## What stays on your computer

Runtion keeps the last copy of your page list and each page you opened in the platform's cache folder (`~/Library/Caches/dev.runtion` on macOS, `%LOCALAPPDATA%\dev.runtion` on Windows, `~/.cache/dev.runtion` on Linux), in a folder per token. That copy is what lets it start on your pages at once and read them offline. Delete the folder to clear it. The token itself is never written anywhere.
