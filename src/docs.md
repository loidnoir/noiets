# Noiets

Open a Markdown file or a vault of folders and notes. Use ⌘S to save the active note. Before switching away from an edited note, choose Save, Cancel, or Discard.

## Find and open

- ⌘P opens commands. Type part of a command or # to browse tags.
- ⌘O searches saved layouts and notes. Use ↑ and ↓, then Return to open. Escape cancels.
- ⌘N creates a note. ⇧⌘N creates a folder. ⌥⌘R reveals the open file in Finder.
- Toggle Sidebar hides or restores both sidebars.

## Filter and save layouts

Select Search to search the vault, or a folder to filter its own notes. Combine words with tag:work, folder:"Field notes" or title:Meeting. Use quotes for phrases. Add sort:date:desc for newest first or sort:date:asc for oldest first. Save Layout stores the current search for this vault. Editing its filter is temporary until you choose Update Layout.

## Writing

Click Header to edit YAML. Move out of it to fold it again. Click a checkbox to toggle a task. Move the caret into a quote, link, code block, table or formula to edit its Markdown. ⌥-click a link to edit it instead of following it.

Choose File → Export as PDF… (⌥⇧⌘E) to export the current draft on white A4 pages without saving the note. The PDF omits the YAML header and uses only local images.

## Vim

Use Toggle Vim in the command palette to switch between native typing and Vim. In Normal mode press i to insert, Escape to return, v to select, u to undo and Ctrl-R to redo. Press : to see row numbers and type a number followed by Return to jump. Use / to search, n for the next match, and :w to save.

- Ctrl-H and Ctrl-L move between the tree, notes and editor.
- j and k move one displayed row. gg and G go to the beginning and end. k from the first body row opens the header.
- Return toggles a folder or opens a note. l opens and h collapses. / searches folders and layouts in the tree (n and N repeat) and focuses the filter in the note list.
- In the notes list, v selects a range. Move with j or k, then d to move the selection to Trash. dd targets the highlighted note.
- In a table, Ctrl-H/J/K/L moves between cells and adds a row or column at an edge. Use Ctrl-W then h or l to change panes.

## Trash

Moving notes or folders to Trash requires confirmation. Open Trash to preview or restore them. Restore never overwrites an existing item.
