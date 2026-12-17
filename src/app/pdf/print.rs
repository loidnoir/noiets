use std::{
    cell::{Cell, RefCell},
    fs::Permissions,
    io,
    os::unix::fs::PermissionsExt,
    rc::Rc,
};

use async_channel::{Receiver, Sender};
use block2::{DynBlock, RcBlock};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSBackingStoreType,
    NSPaperOrientation, NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob,
    NSPrintingPaginationMode, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSError, NSNumber, NSObjectNSThreadPerformAdditions, NSPoint, NSRect, NSSize, NSString,
    NSTimer, NSURL, ns_string,
};
use objc2_web_kit::{
    WKContentWorld, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};

const A4: NSSize = NSSize::new(595.28, 841.89);
const PAGE: NSRect = NSRect::new(NSPoint::new(0., 0.), A4);
const MARGIN: f64 = 36.;
const LOAD_TIMEOUT_SECONDS: f64 = 15.;
const PRINT_TIMEOUT_SECONDS: f64 = 30.;

pub(super) async fn render(html: String) -> io::Result<Vec<u8>> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("PDF rendering requires the macOS main thread"))?;
    let web_view = unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
        configuration
            .defaultWebpagePreferences()
            .setAllowsContentJavaScript(false);
        let view =
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), PAGE, &configuration);
        view.setAppearance(NSAppearance::appearanceNamed(NSAppearanceNameAqua).as_deref());
        view
    };
    let (loaded, load_result) = async_channel::bounded(1);
    let (ready, asset_result) = async_channel::bounded(1);
    let session = PrintSession {
        view: web_view,
        delegate: PrintNavigation::new(mtm, loaded.clone(), ready.clone()),
    };
    unsafe {
        session
            .view
            .setNavigationDelegate(Some(ProtocolObject::from_ref(&*session.delegate)));
        let navigation = session
            .view
            .loadHTMLString_baseURL(&NSString::from_str(&html), None)
            .ok_or_else(|| io::Error::other("WebKit did not start PDF navigation"))?;
        *session.delegate.ivars().navigation.borrow_mut() = Some(navigation);
    }
    drop(html);
    wait(
        loaded,
        load_result,
        LOAD_TIMEOUT_SECONDS,
        "Timed out loading PDF content",
    )
    .await?;
    let asset_ready = ready.clone();
    let completion = RcBlock::new(move |_: *mut AnyObject, error: *mut NSError| {
        let _ = asset_ready.try_send(if error.is_null() {
            Ok(())
        } else {
            Err(io::Error::other("WebKit could not prepare PDF assets"))
        });
    });
    unsafe {
        session
            .view
            .callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                ns_string!(
                    r#"
                document.body.getBoundingClientRect();
                await Promise.all([
                    document.fonts.ready,
                    ...Array.from(document.images, image => image.decode())
                ]);
                document.body.getBoundingClientRect();
                return true;
            "#
                ),
                None,
                None,
                &WKContentWorld::defaultClientWorld(mtm),
                Some(&completion),
            );
    }
    wait(
        ready,
        asset_result,
        LOAD_TIMEOUT_SECONDS,
        "Timed out preparing PDF assets",
    )
    .await?;
    print(session, mtm).await
}

thread_local! {
    static ACTIVE_PRINT: RefCell<Option<ActivePrint>> = const { RefCell::new(None) };
}

struct ActivePrint {
    _session: PrintSession,
    _operation: Retained<NSPrintOperation>,
    _window: Retained<NSWindow>,
    _scratch: Rc<tempfile::TempDir>,
    callback: Retained<PrintResult>,
    completion: Sender<io::Result<()>>,
}

async fn print(session: PrintSession, mtm: MainThreadMarker) -> io::Result<Vec<u8>> {
    let active = ACTIVE_PRINT.with(|active| {
        active
            .borrow()
            .as_ref()
            .map(|print| print.completion.is_closed())
    });
    if let Some(abandoned) = active {
        let message = if abandoned {
            "The previous PDF print has not finished. Try again, or restart Noiets if it remains stuck."
        } else {
            "A PDF print operation is still running"
        };
        return Err(io::Error::new(io::ErrorKind::WouldBlock, message));
    }
    let scratch = Rc::new(
        tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir()?,
    );
    let path = scratch.path().join("print.pdf");
    let destination =
        NSURL::from_file_path(&path).ok_or_else(|| io::Error::other("Invalid PDF scratch path"))?;
    let info = NSPrintInfo::new();
    info.setOrientation(NSPaperOrientation::Portrait);
    info.setPaperSize(A4);
    info.setScalingFactor(1.);
    info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
    info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
    info.setHorizontallyCentered(false);
    info.setVerticallyCentered(false);
    info.setTopMargin(MARGIN);
    info.setBottomMargin(MARGIN);
    info.setLeftMargin(MARGIN);
    info.setRightMargin(MARGIN);
    unsafe {
        info.setJobDisposition(NSPrintSaveJob);
        info.dictionary().insert(NSPrintJobSavingURL, &destination);
    }
    let operation = unsafe { session.view.printOperationWithPrintInfo(&info) };
    operation.setShowsPrintPanel(false);
    operation.setShowsProgressPanel(false);
    let print_view = operation
        .view()
        .ok_or_else(|| io::Error::other("WebKit missing PDF print view"))?;
    print_view.setFrame(PAGE);
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            PAGE,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            true,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    let (completion, result) = async_channel::bounded(1);
    let callback = PrintResult::new();
    operation.setCanSpawnSeparateThread(true);
    ACTIVE_PRINT.with(|active| {
        *active.borrow_mut() = Some(ActivePrint {
            _session: session,
            _operation: operation.clone(),
            _window: window.clone(),
            _scratch: scratch.clone(),
            callback: callback.clone(),
            completion: completion.clone(),
        });
    });
    unsafe {
        operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
            &window,
            Some(&callback),
            Some(objc2::sel!(noietsPrintOperationDidRun:success:contextInfo:)),
            std::ptr::null_mut(),
        );
    }
    wait(
        completion,
        result,
        PRINT_TIMEOUT_SECONDS,
        "Timed out printing PDF",
    )
    .await?;
    std::fs::read(path)
}

define_class!(
    #[unsafe(super(NSObject))]
    struct PrintResult;

    impl PrintResult {
        #[unsafe(method(noietsPrintOperationDidRun:success:contextInfo:))]
        fn did_run(&self, _: *mut NSPrintOperation, success: Bool, _: *mut std::ffi::c_void) {
            let success = NSNumber::numberWithBool(success.as_bool());
            unsafe {
                self.performSelectorOnMainThread_withObject_waitUntilDone(
                    objc2::sel!(noietsFinishPrint:), Some(&success), false,
                );
            }
        }

        #[unsafe(method(noietsFinishPrint:))]
        fn finish_on_main(&self, success: &NSNumber) {
            let active = ACTIVE_PRINT.with(|active| {
                let mut active = active.borrow_mut();
                if active.as_ref().is_some_and(|job| std::ptr::eq(&*job.callback, self)) {
                    active.take()
                } else {
                    None
                }
            });
            if let Some(active) = active {
                let _ = active.completion.try_send(if success.boolValue() {
                    Ok(())
                } else {
                    Err(io::Error::other("WebKit PDF print operation failed"))
                });
            }
        }
    }
);

impl PrintResult {
    fn new() -> Retained<Self> {
        unsafe { objc2::msg_send![Self::class(), new] }
    }
}

struct PrintSession {
    view: Retained<WKWebView>,
    delegate: Retained<PrintNavigation>,
}

impl Drop for PrintSession {
    fn drop(&mut self) {
        unsafe {
            self.view.setNavigationDelegate(None);
            self.view.stopLoading();
        }
    }
}

struct NavigationState {
    allowed_initial_load: Cell<bool>,
    navigation: RefCell<Option<Retained<WKNavigation>>>,
    loaded: Sender<io::Result<()>>,
    assets_ready: Sender<io::Result<()>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = NavigationState]
    struct PrintNavigation;

    unsafe impl NSObjectProtocol for PrintNavigation {}

    unsafe impl WKNavigationDelegate for PrintNavigation {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_navigation(
            &self,
            _: &WKWebView,
            action: &WKNavigationAction,
            decision: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let allow = !self.ivars().allowed_initial_load.get()
                && unsafe {
                    action
                        .targetFrame()
                        .is_some_and(|frame| frame.isMainFrame())
                        && action
                            .request()
                            .URL()
                            .and_then(|url| url.absoluteString())
                            .as_deref()
                            == Some(ns_string!("about:blank"))
                };
            if allow {
                self.ivars().allowed_initial_load.set(true);
            }
            decision.call((if allow {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _: &WKWebView, navigation: Option<&WKNavigation>) {
            self.finish_navigation(navigation, Ok(()));
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            _: &WKWebView,
            navigation: Option<&WKNavigation>,
            _: &NSError,
        ) {
            self.finish_navigation(
                navigation,
                Err(io::Error::other(
                    "WebKit could not start loading PDF content",
                )),
            );
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _: &WKWebView, navigation: Option<&WKNavigation>, _: &NSError) {
            self.finish_navigation(
                navigation,
                Err(io::Error::other("WebKit could not load PDF content")),
            );
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_terminated(&self, _: &WKWebView) {
            for sender in [&self.ivars().loaded, &self.ivars().assets_ready] {
                let _ = sender.try_send(Err(io::Error::other(
                    "WebKit PDF content process terminated",
                )));
            }
        }
    }
);

impl PrintNavigation {
    fn new(
        mtm: MainThreadMarker,
        loaded: Sender<io::Result<()>>,
        assets_ready: Sender<io::Result<()>>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(NavigationState {
            allowed_initial_load: Cell::new(false),
            navigation: RefCell::new(None),
            loaded,
            assets_ready,
        });
        unsafe { objc2::msg_send![super(this), init] }
    }

    fn finish_navigation(&self, navigation: Option<&WKNavigation>, result: io::Result<()>) {
        if let (Some(expected), Some(actual)) =
            (self.ivars().navigation.borrow().as_deref(), navigation)
            && std::ptr::eq(expected, actual)
        {
            let _ = self.ivars().loaded.try_send(result);
        }
    }
}

async fn wait(
    sender: Sender<io::Result<()>>,
    receiver: Receiver<io::Result<()>>,
    seconds: f64,
    timeout: &'static str,
) -> io::Result<()> {
    let expired = RcBlock::new(move |_: std::ptr::NonNull<NSTimer>| {
        let _ = sender.try_send(Err(io::Error::new(io::ErrorKind::TimedOut, timeout)));
    });
    let _timer = Deadline(unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &expired)
    });
    receiver.recv().await.map_err(io::Error::other)?
}

struct Deadline(Retained<NSTimer>);

impl Drop for Deadline {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}
