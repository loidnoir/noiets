use super::{Output, fs, io};
use std::os::unix::fs::symlink;

#[test]
fn only_replaces_the_confirmed_pdf_after_successful_rendering() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes.PDF");
    let pdf = b"%PDF-1.4\n%%EOF\n";
    let new = Output::choose(path.clone())?;
    fs::write(&path, "Another file")?;
    assert!(new.save(pdf).is_err());
    assert!(Output::choose(path.clone())?.save(b"").is_err());
    assert_eq!(fs::read(&path)?, b"Another file");
    let previous = Output::choose(path.clone())?;
    fs::write(&path, "Changed after choosing")?;
    assert!(previous.save(pdf).is_err());
    assert_eq!(fs::read(&path)?, b"Changed after choosing");
    Output::choose(path.clone())?.save(pdf)?;
    assert_eq!(fs::read(&path)?, pdf);
    let new = dir.path().join("Report");
    Output::choose(new.clone())?.save(pdf)?;
    assert_eq!(fs::read(new.with_extension("pdf"))?, pdf);
    assert!(Output::choose(new).is_err());
    assert_eq!(fs::read_dir(dir.path())?.count(), 2);
    Ok(())
}

#[test]
fn replaced_parent_cannot_redirect_the_draft() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let parent = root.path().join("chosen");
    let other = root.path().join("other");
    fs::create_dir(&parent)?;
    fs::create_dir(&other)?;
    let output = Output::choose(parent.join("Log.pdf"))?;
    fs::rename(&parent, root.path().join("moved"))?;
    symlink(&other, parent)?;
    assert!(output.save(b"%PDF-1.4\n%%EOF\n").is_err());
    assert_eq!(fs::read_dir(other)?.count(), 0);
    Ok(())
}

#[test]
fn never_exports_over_markdown_or_through_a_symlink() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let note = dir.path().join("Log.md");
    let alias = dir.path().join("Alias.pdf");
    fs::write(&note, "Saved")?;
    symlink(&note, &alias)?;
    assert!(Output::choose(note.clone()).is_err());
    assert!(Output::choose(alias).is_err());
    assert_eq!(fs::read(note)?, b"Saved");
    Ok(())
}
