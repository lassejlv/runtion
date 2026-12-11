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

## 3. Paste the secret into Runtion

Open Runtion and choose **Connect Notion** at the bottom of the sidebar (or in the account menu). Paste the secret and choose **Connect**. Runtion checks it with Notion, then keeps it in your operating system's vault, so you only do this once:

- **macOS**: the login Keychain, as an item named `dev.runtion`
- **Windows**: Credential Manager
- **Linux**: the Secret Service (GNOME Keyring or KWallet)

![Connecting Notion](images/connect-light.png)

## More than one workspace

The top of the sidebar shows the workspace you're in, as its tile and name. Click it to switch to another connected workspace, or choose **Add a workspace…** and paste that workspace's integration secret. Each workspace keeps its own secret in the vault, and its own tabs. **Disconnect** in the same menu removes that workspace's secret from the vault and shows the next one, or the demo workspace when it was the last.

### Or use an environment variable

`NOTION_TOKEN` still works and wins over a saved secret, which is handy for scripts and development:

```sh
NOTION_TOKEN=ntn_your_secret runtion
```

On Windows (PowerShell): `$env:NOTION_TOKEN = "ntn_your_secret"`, then start `runtion.exe`.

## What stays on your computer

Runtion keeps the last copy of your page list and each page you opened in the platform's cache folder (`~/Library/Caches/dev.runtion` on macOS, `%LOCALAPPDATA%\dev.runtion` on Windows, `~/.cache/dev.runtion` on Linux), in a folder per token. That copy is what lets it start on your pages at once and read them offline. Delete the folder to clear it. The token is never written to a file: it lives only in the OS vault.
