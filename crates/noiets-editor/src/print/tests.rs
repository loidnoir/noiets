use std::{fs, io::Cursor, sync::Arc};

use gpui::{AppContext, EntityInputHandler, HeadlessAppContext, NoopTextSystem, px, size};
use image::{ImageFormat, Rgba, RgbaImage};
use noiets_core::Vault;
use noiets_history::EditKind;
use tempfile::tempdir;

use crate::{Editor, PrintDocument};

#[test]
fn snapshots_the_draft_and_ime_for_off_main_printing() -> gpui::Result<()> {
    let root = tempdir()?;
    let cache = tempdir()?;
    let path = root.path().join("ﬁlename.md");
    let original = "---\r\ntitle: Hidden YAML\r\n---\r\n# Հայերեն 日本語\r\n\r\nSaved";
    fs::write(&path, original)?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("ﬁlename.md")?;
    let mut app = HeadlessAppContext::new(Arc::new(NoopTextSystem));
    let editor = app.open_window(size(px(500.), px(300.)), |_, cx| {
        cx.new(|cx| Editor::new(vault, cx))
    })?;
    let document = editor.update(&mut app, |editor, window, cx| {
        let start = original.len() - "Saved".len();
        editor.replace(start..original.len(), "Draft old", EditKind::Command)?;
        let start = editor.display_text().encode_utf16().count() - 3;
        editor.replace_and_mark_text_in_range(Some(start..start + 3), "あ🙂", None, window, cx);
        let revision = editor.revision();
        let selection = editor.display_selection();
        let marked = editor.marked_range();
        assert!(marked.is_some());
        let document = editor.print_document();
        assert_eq!(editor.revision(), revision);
        assert_eq!(editor.display_selection(), selection);
        assert_eq!(editor.marked_range(), marked);
        assert!(editor.is_dirty());
        editor.unmark_text(window, cx);
        Ok::<_, std::io::Error>(document)
    })??;
    let html = std::thread::spawn(move || document.html())
        .join()
        .unwrap()?;
    assert!(html.contains("<h1>Հայերեն 日本語</h1>"), "{html}");
    assert!(html.contains("<p>Draft あ🙂</p>"), "{html}");
    assert_eq!(html.matches("<h1>").count(), 1);
    for omitted in ["Hidden YAML", "ﬁlename", "Saved"] {
        assert!(!html.contains(omitted), "{html}");
    }
    assert_eq!(fs::read_to_string(path)?, original);
    Ok(())
}

#[test]
fn renders_print_blocks_and_isolates_untrusted_content() -> gpui::Result<()> {
    let markdown = r#"# Outline

## A heading ending ---

Prose introducing a table
An ordinary line break
| Name | `a|b` | Qty |
| --- | --- | ---: |
| 雪 | C | **4** | Keep me |
Before the rule
---

> A *quote*

3. first
4. second

- [x] done
- [ ] open

```mermaid
<script>text & more</script>
```

<iframe src="https://outside.test/"></iframe>

Inline <script>alert(1)</script>, [outside](HTTPS://example.test/path?a=1&b=2), [bad](javascri&#112;t:alert(1)), [file](file:///etc/hosts), [relative](//outside.test/file), [local](note.md), [mail](mailto:person@example.test), [empty](https:///path).
"#;
    let html = render(markdown, |_| Ok(()))?;
    for expected in [
        "<!DOCTYPE html>",
        "Content-Security-Policy",
        "default-src 'none'",
        "img-src data:",
        "<meta http-equiv=\"X-DNS-Prefetch-Control\" content=\"off\">",
        "size: A4",
        "<h2>A heading ending ---</h2>",
        "<p>Prose introducing a table<br />\nAn ordinary line break</p>",
        "<thead>",
        "<th><code>a|b</code></th>",
        "<td>雪</td>",
        "<strong>4</strong>",
        "<td>Keep me</td>",
        "<p>Before the rule</p>",
        "<hr",
        "<blockquote>",
        "<em>quote</em>",
        "<ol start=\"3\">",
        "type=\"checkbox\" checked=\"\"",
        "<pre><code class=\"language-mermaid\">",
        "&lt;script&gt;text &amp; more&lt;/script&gt;",
        "&lt;iframe",
        "&lt;script&gt;alert(1)&lt;/script&gt;",
        "href=\"HTTPS://example.test/path?a=1&amp;b=2\"",
        "bad, file, relative, local, mail, empty.",
    ] {
        assert!(html.contains(expected), "missing {expected}: {html}");
    }
    assert_eq!(html.matches("<a href=").count(), 1, "{html}");
    for unsafe_markup in ["<script", "<iframe", "<link", "<h2>Before the rule"] {
        assert!(!html.contains(unsafe_markup), "{html}");
    }
    Ok(())
}

#[test]
fn embeds_local_rasters_and_falls_back_without_loading_other_images() -> gpui::Result<()> {
    let markdown = r#"![A "quote" & 雪](pic%20one.png)

![[wiki file.png]]

![Missing](missing.png) ![Remote](https://outside.test/cat.png) ![Data](data:image/png;base64,AAAA)

![Bad](bad.png) ![Escape](../../outside.png) ![Vector](vector.svg)

![](/private/local-filename.png) ![[../private-wiki-filename.png]]
"#;
    let html = render(markdown, |root| {
        fs::create_dir(root.join("assets"))?;
        let mut png = Cursor::new(Vec::new());
        RgbaImage::from_pixel(2, 1, Rgba([10, 20, 30, 255]))
            .write_to(&mut png, ImageFormat::Png)?;
        fs::write(root.join("notes/pic one.png"), png.get_ref())?;
        fs::write(root.join("assets/wiki file.png"), png.get_ref())?;
        fs::write(root.join("bad.png"), b"<svg onload='alert(1)' />")?;
        fs::write(root.join("vector.svg"), b"<svg onload='alert(1)' />")?;
        Ok(())
    })?;
    assert_eq!(
        html.matches("<img src=\"data:image/png;base64,").count(),
        2,
        "{html}"
    );
    assert!(
        html.contains("alt=\"A &quot;quote&quot; &amp; 雪\""),
        "{html}"
    );
    assert_eq!(html.matches("class=\"missing-image\"").count(), 8, "{html}");
    assert!(html.contains("Image unavailable: Missing"), "{html}");
    for unsafe_image in [
        "src=\"https:",
        "src=\"data:image/svg",
        "onload=",
        "local-filename.png",
        "private-wiki-filename.png",
    ] {
        assert!(!html.contains(unsafe_image), "{html}");
    }
    Ok(())
}

#[test]
fn typesets_valid_inline_and_display_math_off_main() -> gpui::Result<()> {
    let markdown = r#"Prices: $5 and $10. Inline $x^2$ works.

Prices: $5 and [details](https://example.test) $10.

$unmatched [label$](https://example.test/)

$$
\frac{1}{x_2}
$$
"#;
    let html = with_snapshot(
        markdown,
        |_| Ok(()),
        |document| {
            Ok(std::thread::spawn(move || document.html())
                .join()
                .unwrap()?)
        },
    )?;
    assert_eq!(
        html.matches("src=\"data:image/png;base64,").count(),
        2,
        "{html}"
    );
    assert!(html.contains("Prices: $5 and $10. Inline <img"), "{html}");
    assert!(html.contains("class=\"math-inline\""), "{html}");
    assert!(html.contains("alt=\"x^2\""), "{html}");
    assert!(html.contains("class=\"math-display\""), "{html}");
    assert!(html.contains(r#"alt="\frac{1}{x_2}""#), "{html}");
    assert!(
        html.contains(r#"Prices: $5 and <a href="https://example.test">details</a> $10."#),
        "{html}"
    );
    assert!(
        html.contains(r#"$unmatched <a href="https://example.test/">label$</a>"#),
        "{html}"
    );
    Ok(())
}

#[test]
fn keeps_unsupported_tex_and_currency_readable() -> gpui::Result<()> {
    let markdown = r#"Prices: $5 and $10.

$\notacommand{x_y}$

$$
\href{https://outside.test}{x\{y\}}
$$
"#;
    let html = render(markdown, |_| Ok(()))?;
    assert!(html.contains("<p>Prices: $5 and $10.</p>"), "{html}");
    assert!(html.contains(r"\notacommand{x_y}"), "{html}");
    assert!(
        html.contains(r"\href{https://outside.test}{x\{y\}}"),
        "{html}"
    );
    assert!(!html.contains("<a href="), "{html}");
    Ok(())
}

#[test]
fn embedded_byte_limit_counts_repetitions_and_math() -> gpui::Result<()> {
    fn image(root: &std::path::Path) -> gpui::Result<()> {
        RgbaImage::from_pixel(2, 1, Rgba([10, 20, 30, 255])).save(root.join("pixel.png"))?;
        Ok(())
    }

    let one = "![](pixel.png)";
    let html = render(one, image)?;
    let url = html
        .split_once("src=\"")
        .unwrap()
        .1
        .split_once('"')
        .unwrap()
        .0;
    with_snapshot(one, image, |document| {
        document.html_with_image_limit(url.len())?;
        Ok(())
    })?;
    for extra in [one, "$x^2$"] {
        with_snapshot(&format!("{one}\n\n{extra}"), image, |document| {
            let error = document.html_with_image_limit(url.len()).unwrap_err();
            assert!(error.to_string().contains("embedded image size limit"));
            Ok(())
        })?;
    }
    Ok(())
}

fn render(
    markdown: &str,
    assets: impl FnOnce(&std::path::Path) -> gpui::Result<()>,
) -> gpui::Result<String> {
    with_snapshot(markdown, assets, |document| {
        document.html().map_err(Into::into)
    })
}

fn with_snapshot<T>(
    markdown: &str,
    assets: impl FnOnce(&std::path::Path) -> gpui::Result<()>,
    run: impl FnOnce(PrintDocument) -> gpui::Result<T>,
) -> gpui::Result<T> {
    let root = tempdir()?;
    let cache = tempdir()?;
    fs::create_dir(root.path().join("notes"))?;
    fs::write(root.path().join("notes/snapshot.md"), markdown)?;
    assets(root.path())?;
    let mut vault = Vault::with_cache(root.path(), cache.path())?;
    vault.open_note("notes/snapshot.md")?;
    let mut app = HeadlessAppContext::new(Arc::new(NoopTextSystem));
    let editor = app.open_window(size(px(500.), px(300.)), |_, cx| {
        cx.new(|cx| Editor::new(vault, cx))
    })?;
    run(editor.update(&mut app, |editor, _, _| editor.print_document())?)
}
