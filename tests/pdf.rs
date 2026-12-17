#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> gpui::Result<()> {
    use gpui::TestApp;
    use noiets::WritingWindow;
    use noiets_core::Vault;
    use noiets_store::LayoutStore;
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSDate, NSRunLoop, NSURL};
    use objc2_pdf_kit::{PDFDisplayBox, PDFDocument};
    use std::{
        fs,
        time::{Duration, Instant},
    };

    let _application = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let dir = tempfile::tempdir()?;
    let note = dir.path().join("Fieldwork.md");
    let path = note.with_extension("pdf");
    fs::write(&note, "Saved original")?;
    let mut vault = Vault::open_file(&note)?;
    let mut draft = String::from(
        "---\ntags: [privateheader]\n---\n# North Pier\n\nA **draft** from the harbor.\n\n- [x] Take a reading\n- [ ] Return before dark\n\n> Listen for the second bell.\n\n| Tide | Height |\n| --- | ---: |\n| High | 2.3 m |\n\n",
    );
    draft.push_str("The tide is modeled by $a \\sin(t)$, where $a$ is the amplitude.\n\n$$\n\\int_0^T h(t)\\,dt\n$$\n\n");
    for i in 1..=70 {
        draft.push_str(&format!(
            "Observation {i}: The ferry cast a long shadow over the water.\n\n"
        ));
    }
    draft.push_str("Last observation");
    vault.edit(&draft)?;
    let mut app = TestApp::new();
    app.update(noiets::bind_keys);
    let mut shell = app.open_window(|w, cx| {
        WritingWindow::with_layouts(
            vault,
            "Fieldwork".into(),
            |_| Ok(LayoutStore::new(dir.path())),
            w,
            cx,
        )
    });
    shell.simulate_keystroke("cmd-alt-shift-e");
    app.simulate_new_path_selection(|_| Some(path.clone()));
    let start = Instant::now();
    while !path.exists() {
        app.run_until_parked();
        assert!(!app.has_pending_prompt(), "PDF export reported a failure");
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "PDF export timed out"
        );
        NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
        app.advance_clock(Duration::from_millis(10));
    }
    assert_eq!(fs::read_to_string(note)?, "Saved original");
    let url = NSURL::from_file_path(&path).unwrap();
    let pdf = unsafe { PDFDocument::initWithURL(PDFDocument::alloc(), &url) }.unwrap();
    let count = unsafe { pdf.pageCount() };
    assert!(count >= 2);
    for i in 0..count {
        let page = unsafe { pdf.pageAtIndex(i) }.unwrap();
        let size = unsafe { page.boundsForBox(PDFDisplayBox::MediaBox) }.size;
        assert!(
            (size.width - 595.28).abs() < 1. && (size.height - 841.89).abs() < 1.,
            "{size:?}"
        );
    }
    let text = unsafe { pdf.string() }.unwrap().to_string();
    for expected in ["North Pier", "draft", "High", "Last observation"] {
        assert!(text.contains(expected), "PDF missing {expected}");
    }
    assert!(!text.contains("privateheader") && !text.contains("Saved original"));
    assert!(!text.contains("\\sin") && !text.contains("\\int") && !text.contains("$$"));
    if let Some(out) = std::env::var_os("NOIETS_CAPTURE_DIR") {
        fs::create_dir_all(&out)?;
        fs::copy(path, std::path::Path::new(&out).join("pdf-export.pdf"))?;
    }
    Ok(())
}
