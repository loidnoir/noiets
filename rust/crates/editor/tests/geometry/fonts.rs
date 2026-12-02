use editor::{EditorTheme, FontRole};
use gpui::{
    FontFallbacks, FontWeight, PlatformTextSystem, TestAppContext, TextRun, WindowTextSystem, px,
};
use std::sync::Arc;

pub(super) fn font_roles_resolve(cx: &mut TestAppContext, platform: &dyn PlatformTextSystem) {
    let theme = cx.update(|cx| EditorTheme::standard(cx));
    let text_system = WindowTextSystem::new(cx.text_system().clone());
    let shape = |role: &FontRole, text: &str| {
        text_system.shape_line(
            text.to_owned().into(),
            role.size,
            &[TextRun {
                len: text.len(),
                font: role.font.clone(),
                ..Default::default()
            }],
            None,
        )
    };
    let fonts = &theme.fonts;
    let marker = shape(&fonts.body, "✓");
    let run = &marker.runs[0];
    assert_eq!(
        platform.glyph_for_char(run.font_id, '✓'),
        Some(run.glyphs[0].id)
    );
    assert_ne!(run.glyphs[0].id.0, 0);
    let body = platform.font_id(&fonts.body.font).unwrap();
    let expected_family = if platform
        .all_font_names()
        .iter()
        .any(|name| name == "SF Pro")
    {
        "SF Pro"
    } else {
        ".SystemUIFont"
    };
    assert_eq!(fonts.body.font.family.as_str(), expected_family);
    let metrics = platform.font_metrics(body);
    let natural = (metrics.ascent(fonts.body.size)
        + metrics.descent(fonts.body.size).abs()
        + metrics.line_gap(fonts.body.size))
    .ceil();
    assert_eq!(theme.body_line_height(cx.text_system()), natural + px(3.5));
    assert_eq!(fonts.quote.font.family.as_str(), "Libron");
    let mut libron_faces = Vec::new();
    for font in [
        fonts.quote.font.clone(),
        fonts.quote.font.clone().bold(),
        fonts.quote.font.clone().italic(),
        fonts.quote.font.clone().bold().italic(),
    ] {
        let role = FontRole {
            font,
            size: px(17.),
        };
        let expected = platform.font_id(&role.font).unwrap();
        assert!(!libron_faces.contains(&expected));
        libron_faces.push(expected);
        assert_eq!(shape(&role, "Quote").font_id_for_index(0), Some(expected));
    }
    let mono = platform.font_id(&fonts.code.font).unwrap();
    assert_eq!(shape(&fonts.code, "i").font_id_for_index(0), Some(mono));
    assert_eq!(shape(&fonts.code, "i").width, shape(&fonts.code, "m").width);
    assert_ne!(shape(&fonts.body, "i").width, shape(&fonts.body, "m").width);

    for role in [
        &fonts.body,
        &fonts.quote,
        &fonts.ordered_list_number,
        &fonts.headings[2].font,
        &fonts.unordered_marker,
    ] {
        let primary = platform.font_id(&role.font).unwrap();
        let line = shape(role, "Latin Հա ﬓ text");
        assert_eq!(line.font_id_for_index(0), Some(primary));
        for (index, ch) in line
            .text
            .char_indices()
            .filter(|(_, ch)| ['Հ', 'ա', 'ﬓ'].contains(ch))
        {
            let id = line.font_id_for_index(index).unwrap();
            assert_ne!(id, primary);
            assert!(
                platform
                    .glyph_for_char(id, ch)
                    .is_some_and(|glyph| glyph.0 != 0)
            );
        }
        assert!(
            line.runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .all(|glyph| glyph.id.0 != 0)
        );
    }

    let sf_armenian_installed = platform
        .all_font_names()
        .iter()
        .any(|name| name == "SF Armenian");
    let weights = [
        FontWeight::NORMAL,
        FontWeight::MEDIUM,
        FontWeight::SEMIBOLD,
        FontWeight::BOLD,
    ];
    let montserrat_faces = weights.map(|weight| {
        let mut montserrat = gpui::font("Montserrat arm");
        montserrat.weight = weight;
        platform.font_id(&montserrat).unwrap()
    });
    assert_eq!(
        montserrat_faces
            .into_iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        4
    );
    for weight in weights {
        let mut role = fonts.body.clone();
        role.font.weight = weight;
        let preferred = shape(&role, "Հայ").font_id_for_index(0).unwrap();
        if sf_armenian_installed {
            role.font.fallbacks = Some(FontFallbacks(Arc::new(vec!["SF Armenian".into()])));
            assert_eq!(shape(&role, "Հայ").font_id_for_index(0), Some(preferred));
            assert!(!montserrat_faces.contains(&preferred));
        } else {
            assert!(montserrat_faces.contains(&preferred));
        }
        role.font.fallbacks = Some(FontFallbacks(Arc::new(vec!["Montserrat arm".into()])));
        let line = shape(&role, "Հայ ﬓ");
        let fallback = line.font_id_for_index(0).unwrap();
        assert!(montserrat_faces.contains(&fallback));
        if weight == FontWeight::NORMAL {
            assert_eq!(fallback, montserrat_faces[0]);
        }
        assert!(
            line.runs
                .iter()
                .flat_map(|run| &run.glyphs)
                .all(|glyph| glyph.id.0 != 0)
        );
    }
}
