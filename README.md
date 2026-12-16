# Noiets

Noiets is a native macOS Markdown editor built with Rust and [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). Open a folder of Markdown files as a vault, work on a single note, or start in the scratchpad. Your files stay in place. The search index is a rebuildable cache, not a separate copy you have to export.

## Run from source

Install [rustup](https://rustup.rs/) and Xcode with the Metal toolchain. Select the full Xcode installation in Xcode’s **Settings → Locations → Command Line Tools**. The repository pins the Rust toolchain and GPUI revision. The first build needs network access to fetch dependencies.

From the repository root, open the scratchpad:

```bash
cargo run --locked
```

Or explore the included sample vault:

```bash
cargo run --locked -- "examples/Signal House"
```

Use **File → Open Vault…** (⌃⌘O) to pick your own folder. The command-line argument can also be a single `.md` file.

## Writing and finding notes

- Vim is enabled by default. Press `i` to type and Escape to return to Normal mode. For native typing, open the command palette with ⌘P and choose **Toggle Vim**.
- Press ⌘S to save the current note. If you open another note while there are unsaved changes, choose **Save**, **Cancel**, or **Discard**. Browsing folders does not switch notes.
- Move the caret into a table, formula, link, or code block to edit the Markdown. Click **Document header** to edit YAML, including tags and an optional `date`.
- Press ⌘O to open a note or saved layout. Select **Search** for a vault-wide query, or select a folder to filter its direct notes. Try `tag:meeting sort:date:desc` to see meetings newest first. Notes without a valid `date` use their last modified date.
- Pasted images are stored in the vault’s `.cache` folder. Include it in backups. Deleted items go to the vault’s `.trash` folder and can be restored from **Trash**.

## Development

Build the app:

```bash
cargo build --locked
```

Run the workspace tests, including the macOS rendering tests:

```bash
cargo test --locked --workspace
```

The app shell lives in `src/`. The crates in `crates/` handle vault files, editing and rendering, undo history, and settings. Libron is bundled under the [SIL Open Font License](assets/fonts/Libron-OFL.txt).

The [Swift app and earlier Rust prototype](https://github.com/loidnoir/noites/tree/archive/swift-and-prototype) are preserved on `archive/swift-and-prototype`. Earlier Swift releases are not builds of this Rust version.
