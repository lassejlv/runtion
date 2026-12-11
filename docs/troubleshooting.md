# Troubleshooting

**"Notion didn't accept that token."** The secret is wrong, cut short, or the integration was deleted. Copy it again from the integration's page. If a saved secret stops working, the sidebar offers **Use another token**.

**"… didn't keep the token"** after connecting. The OS vault refused it (on Linux, no Secret Service is running). Runtion stays connected until you quit; set `NOTION_TOKEN` instead, or start GNOME Keyring or KWallet.

**The sidebar is empty, or a page is missing.** The integration only sees pages shared with it. Open the page in Notion → **⋯** → **Connections** → add the integration. Then press Ctrl R (⌘R).

**"This page isn't shared with the integration."** Same as above, for a page you followed a link to.

**"Couldn't save to Notion"** after an edit. The integration lacks **Update content** or **Insert content**. Turn them on in its capabilities.

**The comments pane asks for capabilities.** Turn on **Read comments** and **Insert comments** for the integration.

**"Offline. Showing the saved copy."** Runtion couldn't reach Notion, so it shows what it saved last time. Edits made while offline fail and say so. Reload with Ctrl R once you're back online.

**Emoji page icons show as boxes on Linux.** Install a colour emoji font, such as `fonts-noto-color-emoji`.

**The window isn't translucent.** It blurs only where the system does: macOS, Windows 11, and Wayland compositors with blur. On X11, or with *Reduce transparency* on, it's solid. You can also turn it off from the account menu at the bottom of the sidebar.
