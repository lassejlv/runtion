# Writing and editing

Every change goes straight to Notion, one after another in the order you made them, so what you see is what's saved. If a write fails, a line at the bottom of the page says why.

## Edit text in place

A page is one long piece of text, as in Notion. Click anywhere in a paragraph, heading, list item, to-do, quote, toggle or callout and the caret lands where you clicked. Changes save to Notion when the caret leaves the block.

| Key | What it does |
| --- | --- |
| **Return** | Splits the block at the caret. The rest of the line goes into a new block below, and lists and to-dos carry on as lists and to-dos. At the start of a line, it opens an empty line above instead. |
| **Return** on an empty list item | Turns it into plain text, to end the list |
| **Shift+Return** | A line break inside the same block |
| **Backspace** at the start | Turns a list item, to-do, heading or quote into text; on text, joins it to the block above |
| **Delete** at the end | Pulls the block below up into this one |
| **↑ ↓ ← →** | Move into the next or previous block at the edges of a block; ↑ on the page's last line goes back up |
| **Tab** / **Shift+Tab** | Nest the block inside the one above, or move it back out |
| **Ctrl/⌘ Return** | Ticks or unticks the to-do |
| **/** | Opens the block menu: text, headings, lists, to-do, toggle, quote, callout, divider, page, table of contents. Type to filter, ↑ ↓ to pick, Return to apply, Escape to close |
| **Ctrl/⌘ Z**, **Ctrl/⌘ Shift Z** | Undo and redo: typing in the block first, then the page's changes (text, new and deleted blocks, moves, turn into, ticks) |
| **Escape** | Saves and leaves the block |

Pick from the **/** menu in an empty line and the line becomes that block; on a line with text, the new block goes below it.

Notion's API can't move a block or change its type, so Tab, Shift+Tab and Backspace on a list item write the block again in its new place and delete the old one. A block with blocks inside it stays where it is: move its children first.

Formatting stays as you type: bold, italic, underline, strikethrough, inline code, links and text colours are kept and saved back as they look. Select text and a toolbar shows above it, with bold, italic, underline, strikethrough, code, link and text colour. The keys are Notion's: **Ctrl/⌘ B**, **I** and **U**, **Ctrl/⌘ Shift S** for strikethrough, **Ctrl/⌘ E** for code, and **Ctrl/⌘ K** to link the selection (with nothing selected, Ctrl/⌘ K still searches). Mentions of pages, people and dates, and inline equations, move as one piece: the caret steps over them and Backspace removes them whole.

Type **@** to mention someone, a page or a date: the menu under the caret lists people, then Today, Tomorrow and Yesterday (or a date typed as `2027-01-08`), then pages, narrowing as you type. Up and Down pick, Return or Tab puts the mention in, and Escape closes the menu. People are the workspace's members when the integration may read user information; personal access tokens can only offer you.

![The @ menu](images/mention-dark.png)

Two things stay read-only, because saving them would lose something: text with a background highlight, and mentions Notion's API can't write back, such as link previews. Open those in Notion from the **⋯** menu.

## Code, equations and diagrams

Code blocks are coloured by their language and written in place: click into the code, type, and press Escape or click away to save. Return starts a new line at the same indent and Tab indents by two spaces. The language at the top left lists Notion's languages; type to narrow them and press Return or pick one. **Copy** copies the code.

A code block in Mermaid draws its diagram under the source (flowcharts, sequence, state, class and ER diagrams, gantt and pie charts, mind maps and more), and redraws as you type. Block equations show as math; click one to change its TeX underneath, and Escape saves it.

Type `/code`, `/equation` or `/mermaid` on an empty line to add one.

![Code, a Mermaid diagram and an equation](images/code-dark.png)

## Paste

Paste one line and it goes in at the caret, keeping the formatting it was copied with. Paste several lines and each becomes a block, read as Markdown: `#` headings, `-` and `1.` lists, `[]` to-dos, `>` quotes, `---` dividers, fenced code blocks with their language, and **bold**, *italic*, `code`, ~~strikethrough~~ and [links](https://example.com) inside a line. The first line joins the text before the caret, and the text after the caret follows the last line. In an empty line, the pasted blocks replace it.

Paste an image and it's uploaded to Notion into an image block below, showing straight away.

## Tables

Simple tables are written in place: click a cell and type, with formatting kept as in any line. **Tab** and **Shift+Tab** step through the cells, **Return** goes to the cell below (under the last row it adds a row), and **Escape** leaves. Hover a table for the **+** under it to add a row. Notion's API fixes a table's columns when it's made, so add columns in Notion.

## Files

Drop files from your desktop onto a page, or type `/image` or `/file` to pick them. Each goes up to Notion as the block Notion would make for it: images show straight away, PDFs, videos, audio and other files show as a card with their name, which opens the file. Notion takes up to 20 MB in one upload from here. A file that doesn't make it is taken off the page with a note saying why.

![Files on a page](images/trip-light.png)

## Undo

**Ctrl/⌘ Z** takes back the last change on the page, and **Ctrl/⌘ Shift Z** (or Ctrl Y on Windows and Linux) puts it back. Undo works in reverse order. In a block you're typing in, it undoes the typing first. Notion brings a block out of its trash at the end of the page rather than where it was, so undoing a delete or a move writes the block again in its old place. The block it writes is a new one: comments on the old block stay with the old one. History starts over when you open another page.

## Add lines

The last line of every page is an empty line that says *Write something…*. Type and press **Return**. Start a line with a shortcut to make another kind of block:

| Type | You get |
| --- | --- |
| `# ` | Heading 1 |
| `## ` | Heading 2 |
| `### ` | Heading 3 |
| `- ` or `* ` | Bulleted list item |
| `1. ` | Numbered list item |
| `[] ` | To-do |
| `[x] ` | Ticked to-do |
| `> ` | Quote |
| `---` | Divider |

After **Return** the next line stays open, so you can keep writing a list line by line. **Escape** closes it.

## Tick to-dos

Click a to-do's box. Ticked items fade.

## Change or delete a block

![The block menu](images/block-menu-light.png)

Hover a block and two buttons show on its left, as in Notion:

- **+** adds an empty line below it with the **/** menu open.
- **⋮⋮** opens the block menu when clicked (right-clicking the block does the same). Drag it to move the block: a blue line shows where it will land, before or after the block under the pointer, nested blocks included.

The block menu has:

- **Turn into**: text, heading 1–3, bulleted or numbered list, to-do, toggle, quote or callout. Notion's API can't change a block's type, so Runtion puts a new block of the new type in its place and removes the old one.
- **Duplicate**: a copy right below.
- **Copy link to block**: a link that opens the page at this block.
- **Delete**: removes the block. Notion keeps it in the page history.

Moving works the same way as turning into: the block is written again where you drop it, and the old one is deleted. Blocks with blocks inside them, images, code blocks and links to pages stay where they are, because the API can't write them again whole.

## Tabs

The bar at the top holds a tab per open page. Each keeps its own page and its own back and forward. **+** at the end of the bar (Ctrl/⌘ T) makes a new page inside the one that's open and shows it in a new tab. If you close that tab while the page is still untitled and empty, the page goes to the trash. Ctrl/⌘-click a page in the sidebar or a link to open it in a new tab. Ctrl/⌘ W closes a tab, and Ctrl Tab moves between them. The tabs you had open come back the next time you start Runtion.

## The sidebar

Hover a page in the sidebar for its **⋯** (or right-click it): new page inside, rename, **Add to Favorites**, **Move to…**, copy link, move to trash. Favorites sit at the top of the sidebar, in the order you add them, and stay on this computer. **Move to…** lists the pages it can go into; pick one and the page moves there, in Notion too. Databases can't be moved through the API.

## Pages

- **New page**: Ctrl N (⌘N on macOS) makes an untitled page inside the one you're on, with its title ready to type. On a database it adds a row. You can also right-click a page in the sidebar → **New page inside**.
- **Rename**: click the title, type, press Return.
- **Icon**: click the page's icon, or **Add icon** above a title without one, and pick an emoji. **Remove icon** is at the bottom of the picker.
- **Cover**: **Add cover** beside the icon puts one from Notion's gallery across the top; hover the cover for **Change cover** to pick another or remove it. Covers you set in Notion show too.
- **Font, small text, full width, lock**: the page's **⋯** menu sets the font (default, serif or mono), small text, full width, and **Lock page**, which stops edits to the page here. Notion's API doesn't carry these, so they're kept on this computer and don't show in Notion.
- **Move to trash**: **⋯** → **Move to trash**, or right-click it in the sidebar. Runtion asks first. Pages inside it go too. For a few seconds afterwards **Undo** at the bottom of the window brings them back, and Notion keeps them in its trash for 30 days.
- **Copy link** and **Open in Notion** are in the same menus.
- **Copy as Markdown**: **⋯** → **Copy as Markdown** puts the page on the clipboard as Markdown: headings, lists and to-dos, quotes and callouts, code fences, tables, images, equations, and bold, italic, code, strikethrough and links. A database copies as a table of its rows.

## Comments

The speech-bubble button in the toolbar (Ctrl Shift M, ⌘⇧M on macOS) opens the page's comments beside it, each with who wrote it and when. Type at the bottom and press Return to add one.

To talk about one block, open its menu (the **⋮⋮** handle or a right-click) and pick **Comment**. The pane then shows that block's comments under a quote of it, and what you add goes on the block; **Page** goes back to the page's own. Blocks with comments show a count in the right margin that opens them. Notion's API lists comments one block at a time, so when a page opens Runtion asks about its first 40 blocks with text, slowly and in the background, and the counts appear as the answers come.

![Comments on a block](images/block-comments-dark.png)

Hover a comment you wrote and use its **⋯** menu to **Edit** it (Return saves, Escape cancels) or **Delete** it. Notion's API only lets an integration change comments written through it. The menu shows on comments credited to you, and if Notion refuses one you wrote in Notion itself, a line at the bottom of the page says so.

## Settings

**Settings** (Ctrl , or ⌘, on macOS, and in the menu under your name) has:

- **Theme**: follow the system, or always light or dark.
- **Translucent window**: the desktop shows blurred through the window where the system draws it.
- **Pages**: the font, small text and full width pages get unless you set them on the page itself.
- **Open on launch**: the tabs you left open, or the workspace's first page.
- **Updates**: install them automatically, or **Check now**.
- **Workspace**: connect another one; switch between them from the top of the sidebar.

![Settings](images/settings-light.png)
