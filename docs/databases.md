# Databases

A database opens as a table: one row per page, one column per property.

![A database](images/database-dark.png)

- **Open a row**: click it. It opens as a page with its properties listed above its content, and the toolbar's path leads back to the database.
- **Search**: type in **Search** and press Return. Rows stay that hold every word you typed, in any column. Escape clears it.
- **Filter**: **Filter** lists the properties. Pick one, then its condition (is, contains, is before, is empty, is checked, … as fits the property) and its value: a choice for statuses and selects, typed for anything else. Rows narrow as you type. Each filter shows as a pill under the bar; click it to change it or delete it. Every filter must match.
- **Sort**: **Sort** lists the properties; add several and the first one wins, then the next. Click a sort's pill to flip it, × to take it off. A column's menu sorts by that column alone. Numbers in text sort by value (Dag 2 before Dag 10) and dates by day.
- **Reset** takes every filter and sort off. They stay while the database is open and apply to every layout; Notion's saved views keep their own.
- **New row**: the **New** button, or Ctrl N (⌘N). It opens with its title ready to type.
- **Tick a checkbox** right in the table; the row stays closed.
- **Board**: databases with a status or select column switch between **Table** and **Board**. The board has a lane per choice, in Notion's order, and a card per row. Click a card to open it, or drag it to another lane to change its value. Each lane ends with **New**, which adds a row with that lane's value and opens it in the side peek.

![The board](images/board-light.png)

![Filters and sorts](images/filters-dark.png)

## Inline databases

A database that sits inside a page draws there as Notion draws it: its title, then its first view's rows as a table, list or gallery (up to 25, then a link to the rest). Values change in place, a row opens on click or in the side peek, and the title opens the whole database, where its views, filters and property menus are. A child database that's a page of its own stays a link.

![An inline database](images/inline-database-light.png)

## Change the properties

Click a column's name for its menu: type a new name and press Return to rename it, sort or filter by it, change its **Type** (text, number, select, multi-select, status, date, checkbox, URL, email, phone), or **Delete property** after a confirm. The **+** at the end of the header adds a property of the type you pick, named for its type and ready to rename. The table changes at once and reads the database again from Notion after the change lands. The title property can be renamed but keeps its type.

![A column's menu](images/column-menu-light.png)

## Change a row's properties

Open a row. Its properties are listed above its content, and most change in place:

| Property | How |
| --- | --- |
| Checkbox | Click it |
| Select, status | Click the value and pick a choice, or type to narrow the list and press Return (select also has **Clear**) |
| Multi-select | Click the value and tick the choices |
| A new select or multi-select choice | Type its name in the menu and press Return, or pick **Create**. Notion adds it to the property. Status choices are made in Notion |
| Text, number, URL, email, phone | Click the value, type, press Return. Escape keeps the old value |
| Date | The same, written as `YYYY-MM-DD` |

![Choosing a status](images/row-status-dark.png)

The table and board change with it. Formulas, rollups, relations, people, files and the created and edited times are Notion's to fill in, so they show but don't change here.

Status, select and multi-select values show as pills in Notion's colours, and checkboxes as ticks. Relations, files and rollups show as a count or a summary.

![A row opened as a page](images/row-light.png)

Runtion loads up to 500 rows of a database at a time.
