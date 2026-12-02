use super::{
    document::Document,
    elements::{image::image_reference, table::TableRow},
};

#[test]
fn table_uses_swift_cell_and_header_rules() {
    let doc = Document::new(" | **猫** | a\\|b | `x|y` |  \n|---|---|\n| one |\n| two || three | four |\n\n| no header |\n| second |\n\n|---|\n| body |\n|---|".into());
    let table = doc.table(0).unwrap();
    assert!(table.has_header());
    let TableRow::Cells(cells) = &table.rows[0] else {
        panic!("missing header")
    };
    assert_eq!(
        cells
            .iter()
            .map(|cell| cell.text.as_str())
            .collect::<Vec<_>>(),
        ["**猫**", "a\\", "b", "`x", "y`"]
    );
    assert_eq!(cells[0].range, 3..10);
    assert!(matches!(table.rows[1], TableRow::Delimiter));
    assert!(matches!(&table.rows[2], TableRow::Cells(cells) if cells.len() == 1));
    assert!(
        matches!(&table.rows[3], TableRow::Cells(cells) if cells.len() == 4 && cells[1].text.is_empty())
    );
    assert!(!doc.table(5).unwrap().has_header());
    assert!(!doc.table(8).unwrap().has_header());
}

#[test]
fn image_reference_matches_swift_line_detection() {
    for (line, expected) in [
        (" ![[ file.PNG ]] ", Some("file.PNG")),
        ("![[a.jpeg]]", Some("a.jpeg")),
        ("![[a.gif]]", Some("a.gif")),
        ("![[a.HEIC]]", Some("a.HEIC")),
        ("![[a.webp]]", Some("a.webp")),
        ("![[a.tiff]]", Some("a.tiff")),
        ("![[a.bmp]]", Some("a.bmp")),
        ("![[a.jpg]]", Some("a.jpg")),
        ("![[note]]", None),
        ("![[a.tif]]", None),
        ("![[a.png|caption]]", None),
        ("![[a.png]] trailing", None),
        ("# ![[a.png]]", None),
        (" ![猫](folder/a(b).png) ", Some("folder/a(b).png")),
        ("![](https://host/file)", Some("https://host/file")),
        ("![alt](picture) trailing", None),
        ("![alt](picture) trailing )", None),
        ("! ignored ![alt](picture)", None),
        ("![**alt**](picture)", None),
        ("![alt]()", None),
        ("![a](x) ![b](y)", None),
    ] {
        assert_eq!(image_reference(line), expected, "{line:?}");
    }
    let doc = Document::new("> ![[a.png]]\n- ![[a.png]]\n# ![[a.png]]\n![[real.png]]".into());
    assert_eq!(doc.image(0), None);
    assert_eq!(doc.image(1), None);
    assert_eq!(doc.image(2), None);
    assert_eq!(doc.image(3), Some("real.png"));
}
