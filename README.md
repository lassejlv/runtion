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

- **Your workspace in a sidebar.** Every page and database the integration can see, nested as in Notion, with the page you're on opened down to.
- **Pages as Notion draws them.** Headings, paragraphs with bold, italic, code, colours and links, bulleted, numbered and to-do lists, toggles and toggle headings, quotes, callouts, code blocks with Copy, tables, columns, dividers, images and covers, synced blocks, tables of contents, breadcrumbs, links to sub-pages, databases and other pages, and bookmarks, files and embeds as links.
- **Write in place.** Click plain text to edit it, Return saves and opens a line below. New lines take Notion's Markdown shortcuts: `# `, `## `, `### `, `- `, `1. `, `[] `, `> `, `---`.
- **Block menu.** Hover a block for its handle, or right-click it: turn it into another type, or delete it.
- **Pages.** New page or database row (Ctrl/⌘ N), rename by clicking the title, pick an emoji icon, remove a cover, move to Notion's trash (with a confirm and Undo), copy link, open in Notion.
- **Databases.** A table with coloured status and select pills and checkboxes you tick in place, or a board grouped by status or select. Filter, sort by any column, add a row.
- **Properties.** Open a row and change its checkbox, select, status, multi-select, text, number, URL, email, phone and date properties in place.
- **Comments.** A side pane to read a page's comments and add one (Ctrl/⌘ Shift M).
- **Search.** Ctrl/⌘ K finds any page or database by title. Arrow keys and Return.
- **Back and forward** (Ctrl/⌘ [ and ]), **reload** (Ctrl/⌘ R), **sidebar** (Ctrl/⌘ Shift B).
- **Offline.** The last copy of the workspace and each page you opened stays on disk, so the app starts on your pages at once and still shows them without a connection.
- **Translucent window** over the desktop where the platform blurs (macOS, Windows 11, Wayland), solid elsewhere. Turn it off from the account menu.
- Light and dark follow the system.

Every write goes straight to Notion, in order, on a background thread. The window never waits on the network.

## Run it

1. Make an internal integration at [notion.so/my-integrations](https://www.notion.so/my-integrations). Give it Read, Update and Insert content, and Read and Insert comments for the comments pane.
2. In Notion, share the pages you want with it (⋯ → Connections).
3. Run with its secret:

```sh
NOTION_TOKEN=ntn_… cargo run --release
```

Without a token it opens a small demo workspace.

Rust 1.99.1 or newer (pinned in `rust-toolchain.toml`). On Linux you need the usual window libraries: `libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev libvulkan-dev libfontconfig-dev libdbus-1-dev`.

## Guides

- [Connect your Notion workspace](docs/connect-notion.md)
- [Writing and editing](docs/writing.md)
- [Databases](docs/databases.md)
- [Keyboard shortcuts](docs/shortcuts.md)
- [Building from source](docs/building.md)
- [Troubleshooting](docs/troubleshooting.md)

## Develop

```sh
cargo test                                   # behaviour through the real view
NOTION_TOKEN=… cargo test live_writes -- --ignored   # every write against the real API (makes and trashes one page)
cargo run -- --list-scenes
cargo run -- --snap out/page.png --scene page --theme dark --scale 2
cargo run -- --script scripts/search-open.json --snap out/after.png --at mark:end
```

Rune is pre-release: every Rune crate and the `[patch.crates-io]` table pin `dev` at `3354f4e` (2026-12-11). Icons are [Lunicons](https://lunicons.app); `lunicons add <name> --format svg --dir assets/icons --size 16 --stroke 1.5`, then `python3 scripts/icons.py`.

| File | What's in it |
| --- | --- |
| `src/main.rs` | State, every action, sync, shortcuts, scenes |
| `src/notion.rs` | The Notion API: reading blocks and databases, every write |
| `src/worker.rs` | Background reads, and the one ordered writer thread |
| `src/cache.rs` | The offline copy on disk |
| `src/view.rs` | Shell, sidebar, toolbar, menus, search, comments, dialogs |
| `src/blocks.rs` | A page and its blocks |
| `src/database.rs` | A database as a table |
| `src/demo.rs` | The demo workspace scenes and tests use |
