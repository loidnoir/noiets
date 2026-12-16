use super::*;

#[derive(Clone)]
pub struct MarkdownPreview {
    text: SharedString,
    blurred: bool,
    layout: Rc<RefCell<Option<Rc<Layout>>>>,
}

impl MarkdownPreview {
    pub fn new(text: String) -> Self {
        Self {
            text: text.into(),
            blurred: false,
            layout: Default::default(),
        }
    }

    pub fn blurred_backdrop(mut self, blurred: bool) -> Self {
        self.blurred = blurred;
        self
    }

    fn measure(&self, width: Pixels, window: &Window, cx: &App) -> Rc<Layout> {
        let colors = Palette::current(window, cx).for_editor(self.blurred);
        let renderer = math::Renderer::read_only(window, cx);
        let mut cache = self.layout.borrow_mut();
        if let Some(layout) = cache.as_ref()
            && layout.width == width
            && layout.colors == colors
            && layout.math.matches(&renderer)
        {
            return layout.clone();
        }
        let layout = Rc::new(Layout::new(
            self.text.clone(),
            width,
            None,
            colors,
            Some(&renderer),
            window,
        ));
        *cache = Some(layout.clone());
        layout
    }
}

impl Element for MarkdownPreview {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let preview = self.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(width) => width,
                _ => px(Metrics::WIDTH),
            });
            size(
                width,
                preview
                    .measure(writing_width(width), window, cx)
                    .height_for(header::Frame::default()),
            )
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = writing_width(bounds.size.width);
        let geometry = Geometry {
            layout: Some(self.measure(width, window, cx)),
            origin: bounds.origin + point((bounds.size.width - width) / 2., px(0.)),
            viewport: window.content_mask().bounds,
            ..Default::default()
        };
        paint_rows(&geometry, Selection::default(), false, window, cx);
    }
}
