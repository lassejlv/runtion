# Runtion

A native Notion client in Rust, drawn by [Rune](https://github.com/anomalyco/rune). One binary for macOS, Windows and Linux: no browser, no Electron, every pixel on the GPU.

![A page in Runtion, dark](docs/images/page-dark.png)

| | |
| --- | --- |
| ![Search](docs/images/palette-query-dark.png) | ![A database](docs/images/database-light.png) |
| Search anything with Ctrl/⌘ K | Databases as a filterable, sortable table |
| ![Block menu](docs/images/block-menu-dark.png) | ![Comments](docs/images/comments-light.png) |
| Turn a block into another, or delete it | Comments beside the page |
| ![Board](docs/images/board-dark.png) | ![Properties](docs/images/row-status-light.png) |
| A database as a board, grouped by status | Edit a row's properties in place |

The screenshots are the built-in demo workspace, rendered by the app itself (`--snap`).

## What it does

- **Workspaces.** The sidebar's top row shows the workspace's tile and name, and switches between every workspace you've connected, each with its own token in the vault.
- **Tabs.** Each tab keeps its own page and back/forward history; the tab bar's + starts a new page in a new tab, Ctrl/⌘-click opens a page in one, and the tabs come back next launch.
- **Your workspace in a sidebar.** Every page and database the integration can see, nested as in Notion, with the page you're on opened down to. Favorites at the top, and a hover ⋯ on each page to move it into another page, rename it or trash it.
- **Pages as Notion draws them.** Headings, paragraphs with bold, italic, code, colours and links, bulleted, numbered and to-do lists, toggles and toggle headings, quotes, callouts, code blocks coloured by language (written in place, with a language picker and Copy), Mermaid diagrams, block equations as math, tables you write in and add rows to, columns, dividers, images and covers, synced blocks, tables of contents, breadcrumbs, links to sub-pages, databases and other pages, files, PDFs, videos and audio as cards (upload by dropping them on the page, `/image` or `/file`), and bookmarks and embeds as links.
- **Write in place, as in Notion.** Click anywhere in the text and type, with bold, italic, code, colours, links and mentions kept (Ctrl/⌘ B, I and U format the selection). Return splits a block, Backspace joins it to the one above, the arrows cross between blocks, Tab and Shift+Tab nest and un-nest, Ctrl/⌘ Return ticks a to-do, `/` opens the block menu, and `@` mentions a person, page or date. Paste Markdown and it becomes blocks; paste an image and it's uploaded. Ctrl/⌘ Z undoes across blocks. New lines take Notion's Markdown shortcuts: `# `, `## `, `### `, `- `, `1. `, `[] `, `> `, `---`.
- **Block handle.** Hover a block for Notion's **+** and **⋮⋮**: add a line with the / menu, drag to move, or open the menu to turn it into another type, duplicate it, copy a link to it, or delete it.
- **Pages.** New page or database row (Ctrl/⌘ N), rename by clicking the title, pick an emoji icon, add or change the cover from Notion's gallery, serif or mono font, small text, full width, lock, move to Notion's trash (with a confirm and Undo), copy link, open in Notion.
- **Databases.** The database's own saved views as tabs, each with its layout, columns, filter and sort from Notion. A table with coloured status and select pills and checkboxes you tick in place, a board grouped by the view's property, a month calendar by its date property, a gallery of cards, or a list. Filters by any property and condition and stacked sorts, as pills under the bar; drag board cards between lanes; add a row. Inline databases draw in their page.
- **Properties.** Rename, retype, add and delete a database's properties from its column menus, and create select options by typing them. Change a row's checkbox, select, status, multi-select, text, number, URL, email, phone and date values right in the table, or open the row in a side peek beside the database (or as a full page) and change them there.
- **Comments.** A side pane to read a page's comments, add one, and edit or delete your own (Ctrl/⌘ Shift M). Comment on a single block from its menu; blocks with comments show a count in the margin.
- **Search.** Ctrl/⌘ K or P finds any page or database by title, and words on the pages opened this session, with a snippet of where. Before you type, it lists your recent pages.
- **Back and forward** (Ctrl/⌘ [ and ]), **reload** (Ctrl/⌘ R), **sidebar** (Ctrl/⌘ Shift B).
- **Settings** (Ctrl/⌘ ,): light, dark or the system's theme, translucency, the font, text size and width new pages get, whether launch reopens your tabs or the first page, and updates. The window opens at the size you left it, and on macOS the menu bar has File, View and Go.
- **Live.** The open page checks every 30 seconds whether it changed in Notion and reloads if so (never while you're typing or saving), and the sidebar resyncs every 5 minutes.
- **Offline.** The last copy of the workspace and each page you opened stays on disk, so the app starts on your pages at once and still shows them without a connection.
- **Translucent window** over the desktop where the platform blurs (macOS, Windows 11, Wayland), solid elsewhere. Turn it off from the account menu.
- Light and dark follow the system.

Every write goes straight to Notion, in order, on a background thread. The window never waits on the network.

## Download

Grab the build for your computer from the [latest release](https://github.com/lassejlv/runtion/releases/latest):

| Platform | File |
| --- | --- |
| macOS, Apple silicon | `Runtion-<version>-aarch64-apple-darwin.dmg` (or `.zip`) |
| macOS, Intel | `Runtion-<version>-x86_64-apple-darwin.dmg` (or `.zip`) |
| Windows, x64 | `Runtion-<version>-x86_64-pc-windows-msvc.zip` |
| Windows, Arm | `Runtion-<version>-aarch64-pc-windows-msvc.zip` |
| Linux, x64 | `runtion-<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Linux, Arm | `runtion-<version>-aarch64-unknown-linux-gnu.tar.gz` |

On macOS, open the DMG (or unzip) and drag Runtion to Applications: the app is signed with Developer ID and notarized by Apple. The Windows builds aren't signed yet, so choose **More info** → **Run anyway** if SmartScreen asks.

**Updates install themselves.** Runtion checks for a new release at start and every six hours, downloads the one for your computer, checks it against the release's SHA-256, and swaps it in. **Restart to update** appears at the bottom of the sidebar when it's ready. Turn this off, or check now, from the account menu at the bottom of the sidebar.

## Connect your workspace

1. Make an internal integration at [notion.so/profile/integrations](https://www.notion.so/profile/integrations). Give it Read, Update and Insert content, and Read and Insert comments for the comments pane.
2. In Notion, share the pages you want with it (⋯ → Connections).
3. In Runtion, choose **Connect Notion** at the bottom of the sidebar and paste the secret. It's checked with Notion and kept in the OS vault (macOS Keychain, Windows Credential Manager, Linux Secret Service). [The full guide](docs/connect-notion.md).

`NOTION_TOKEN=ntn_… runtion` works too, and wins over a saved secret.

Without a token it opens a small demo workspace.

Rust 1.100.0 or newer (pinned in `rust-toolchain.toml`). On Linux you need the usual window libraries: `libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev libvulkan-dev libfontconfig-dev libdbus-1-dev`.

## Guides

- [Connect your Notion workspace](docs/connect-notion.md)
- [Writing and editing](docs/writing.md)
- [Databases](docs/databases.md)
- [Keyboard shortcuts](docs/shortcuts.md)
- [Building from source](docs/building.md)
- [Troubleshooting](docs/troubleshooting.md)

## Releasing

Publish a release on GitHub with a tag like `v0.2.0`. The [Release workflow](.github/workflows/release.yml) builds macOS (arm64, x64), Windows (x64, arm64) and Linux (x64, arm64) with the tag's version, and attaches the downloads above plus the bare binaries and `.sha256` files the updater reads. Apps already out there pick it up within six hours. To rebuild an existing release, run the workflow by hand from the Actions tab with its tag.

## Develop

```sh
cargo test                                   # behaviour through the real view
NOTION_TOKEN=… cargo test live_writes -- --ignored   # every write against the real API (makes and trashes one page)
cargo run -- --list-scenes
cargo run -- --snap out/page.png --scene page --theme dark --scale 2
cargo run -- --script scripts/search-open.json --snap out/after.png --at mark:end
```

Rune is pre-release: every Rune crate and the `[patch.crates-io]` table pin `dev` at `7415d79` (2026-12-11), the commit Notra UI is built against. The controls (buttons, menus, dialogs, inputs, switches, segmented controls, tooltips, the emoji picker) are [Notra UI](https://ui.usenotra.com)'s, through [notra-ui-rune](https://github.com/lassejlv/notra-ui-rune), in Runtion's own colours (`notra_theme` in `src/view.rs`); `src/ui.rs` draws Notra's popup card and rows for the pickers Notra has no component for. The sidebar, the window's layout and the page itself are Runtion's. Icons are [Lunicons](https://lunicons.app); `lunicons add <name> --format svg --dir assets/icons --size 16 --stroke 1.5`, then `python3 scripts/icons.py`.

| File | What's in it |
| --- | --- |
| `src/main.rs` | State, every action, sync, shortcuts, scenes |
| `src/notion.rs` | The Notion API: reading blocks and databases, every write |
| `src/worker.rs` | Background reads, and the one ordered writer thread |
| `src/cache.rs` | The offline copy on disk, and images |
| `src/ui.rs` | Notra's popup card and rows for pickers with a search or a form |
| `src/updater.rs` | Finding, checking and installing a newer release |
| `src/secret.rs` | The token in the OS vault |
| `packaging/` | macOS signing, notarization and DMG scripts, app icon, Info.plist |
| `src/view.rs` | Shell, sidebar, toolbar, menus, search, comments, dialogs |
| `src/blocks.rs` | A page and its blocks |
| `src/editing.rs` | Writing across blocks: Return, Backspace, arrows, Tab |
| `src/editor.rs` | Notion rich text in the editor and back |
| `src/database.rs` | A database as a table |
| `src/demo.rs` | The demo workspace scenes and tests use |
