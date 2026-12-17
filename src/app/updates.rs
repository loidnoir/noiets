use std::{
    cell::{Cell, OnceCell},
    env,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::Duration,
};

use gpui::{App, AsyncApp, EntityInputHandler, WindowHandle};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, ffi, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, Sel},
    sel,
};
use objc2_app_kit::NSApplicationTerminateReply;
use objc2_foundation::{NSBundle, NSString};

use super::{CheckForUpdates, WritingWindow};

const BUNDLE_ID: &str = "com.noiets.Noiets";
const UNAVAILABLE: &str = "Updates are unavailable in this build.";
const SAVE_FIRST: &str = "Restart paused. Finish typing, save, and try again.";
const STATUS_DURATION: Duration = Duration::from_secs(12);

thread_local! {
    static NATIVE_RESTART_GUARD: OnceCell<Weak<RestartGuard>> = const { OnceCell::new() };
}

pub(super) fn prepare() -> Option<PathBuf> {
    MainThreadMarker::new()?;
    objc2::rc::autoreleasepool(|_| packaged_sparkle())
}

fn packaged_sparkle() -> Option<PathBuf> {
    let main = NSBundle::mainBundle();
    let bundle_id = main.bundleIdentifier()?.to_string();
    let package_type = main
        .objectForInfoDictionaryKey(&NSString::from_str("CFBundlePackageType"))?
        .downcast::<NSString>()
        .ok()?;
    if package_type.to_string() != "APPL" {
        return None;
    }
    let executable = env::current_exe().ok()?.canonicalize().ok()?;
    let bundle_executable = PathBuf::from(main.executablePath()?.to_string());
    if bundle_executable.canonicalize().ok()? != executable {
        return None;
    }
    let framework = packaged_framework(
        Path::new(&main.bundlePath().to_string()),
        &executable,
        Path::new(&main.privateFrameworksPath()?.to_string()),
        &bundle_id,
    )?;
    if !AnyClass::get(c"GPUIApplicationDelegate").is_some_and(install_termination_hook) {
        eprintln!("Cannot start the updater: the macOS quit guard is unavailable");
        return None;
    }
    Some(framework)
}

fn packaged_framework(
    app: &Path,
    executable: &Path,
    frameworks: &Path,
    id: &str,
) -> Option<PathBuf> {
    if id != BUNDLE_ID || app.extension()? != "app" {
        return None;
    }
    let contents = app.canonicalize().ok()?.join("Contents");
    let executable = executable.canonicalize().ok()?;
    let frameworks = frameworks.canonicalize().ok()?;
    if !executable.is_file()
        || executable.parent()? != contents.join("MacOS")
        || frameworks != contents.join("Frameworks")
    {
        return None;
    }
    let framework = frameworks.join("Sparkle.framework");
    let binary = framework.join("Sparkle").canonicalize().ok()?;
    (framework.canonicalize().ok()? == framework
        && binary.is_file()
        && binary.starts_with(&framework))
    .then_some(framework)
}

fn install_termination_hook(delegate: &AnyClass) -> bool {
    let selector = sel!(applicationShouldTerminate:);
    if delegate.instance_method(selector).is_some() {
        return false;
    }
    type TerminationHook =
        extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> NSApplicationTerminateReply;
    unsafe {
        ffi::class_addMethod(
            delegate as *const AnyClass as *mut AnyClass,
            selector,
            std::mem::transmute::<TerminationHook, Imp>(native_should_terminate),
            c"Q@:@".as_ptr(),
        )
        .as_bool()
    }
}

extern "C-unwind" fn native_should_terminate(
    _: &AnyObject,
    _: Sel,
    _: &AnyObject,
) -> NSApplicationTerminateReply {
    let guard = NATIVE_RESTART_GUARD
        .try_with(|guard| guard.get().and_then(Weak::upgrade))
        .ok()
        .flatten();
    if guard.is_none_or(|guard| guard.permit_quit()) {
        NSApplicationTerminateReply::TerminateNow
    } else {
        NSApplicationTerminateReply::TerminateCancel
    }
}

struct RestartGuard {
    app: AsyncApp,
    window: WindowHandle<WritingWindow>,
    closed: Rc<Cell<bool>>,
}

impl RestartGuard {
    fn new(window: WindowHandle<WritingWindow>, cx: &App) -> Self {
        let closed = Rc::new(Cell::new(false));
        cx.on_window_closed({
            let closed = closed.clone();
            move |_, id| {
                if id == window.window_id() {
                    closed.set(true);
                }
            }
        })
        .detach();
        Self {
            app: cx.to_async(),
            window,
            closed,
        }
    }

    fn permit_quit(&self) -> bool {
        if !self.closed.get()
            && self
                .window
                .update(&mut self.app.clone(), |shell, window, cx| {
                    if shell.editor.read(cx).has_unsaved_changes() {
                        shell.close(window, cx);
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(true)
        {
            return false;
        }
        self.permit_restart()
    }

    fn permit_restart(&self) -> bool {
        if self.closed.get() {
            return true;
        }
        let mut app = self.app.clone();
        let result = self.window.update(&mut app, |shell, window, cx| {
            !shell.editor.read(cx).has_unsaved_changes()
                && !shell.editor.update(cx, |editor, cx| {
                    editor.marked_text_range(window, cx).is_some()
                })
        });
        if result.is_ok_and(|clean| clean) {
            return true;
        }
        let window = self.window;
        self.app
            .foreground_executor()
            .spawn(async move {
                set_status(window, &mut app, Some(SAVE_FIRST));
            })
            .detach();
        false
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NoietsSparkleUpdaterDelegate"]
    #[ivars = Rc<RestartGuard>]
    struct UpdaterDelegate;

    impl UpdaterDelegate {
        #[unsafe(method(updaterShouldRelaunchApplication:))]
        fn should_relaunch(&self, _: &AnyObject) -> Bool {
            Bool::new(self.ivars().permit_restart())
        }
    }
);

struct Updater {
    controller: Retained<AnyObject>,
    _delegate: Retained<UpdaterDelegate>,
    _framework: Retained<NSBundle>,
}

impl Updater {
    fn start(path: &Path, guard: Rc<RestartGuard>) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let framework = NSBundle::bundleWithPath(&NSString::from_str(path.to_str()?))?;
        let binary = path.join("Sparkle").canonicalize().ok()?;
        if bundle_executable(&framework)? != binary || !binary.starts_with(path) {
            return None;
        }
        if let Err(error) = unsafe { framework.loadAndReturnError() } {
            eprintln!("Cannot load Sparkle: {}", error.localizedDescription());
            return None;
        }
        let class = framework.classNamed(&NSString::from_str("SPUStandardUpdaterController"))?;
        let class_bundle = unsafe { NSBundle::bundleForClass(class) };
        if bundle_executable(&class_bundle)? != binary
            || [
                sel!(initWithStartingUpdater:updaterDelegate:userDriverDelegate:),
                sel!(checkForUpdates:),
            ]
            .iter()
            .any(|&selector| class.instance_method(selector).is_none())
        {
            return None;
        }
        let delegate: Retained<UpdaterDelegate> =
            unsafe { msg_send![super(UpdaterDelegate::alloc(mtm).set_ivars(guard)), init] };
        let controller: Option<Retained<AnyObject>> = unsafe {
            let allocated: Allocated<AnyObject> = msg_send![class, alloc];
            msg_send![allocated,
                initWithStartingUpdater: Bool::YES,
                updaterDelegate: &*delegate,
                userDriverDelegate: None::<&AnyObject>,
            ]
        };
        Some(Self {
            controller: controller?,
            _delegate: delegate,
            _framework: framework,
        })
    }

    fn check(&self) -> bool {
        unsafe {
            let updater: Retained<AnyObject> = msg_send![&self.controller, updater];
            let ready: Bool = msg_send![&updater, canCheckForUpdates];
            if ready.as_bool() {
                let _: () = msg_send![&self.controller, checkForUpdates: None::<&AnyObject>];
            }
            ready.as_bool()
        }
    }
}

fn bundle_executable(bundle: &NSBundle) -> Option<PathBuf> {
    PathBuf::from(bundle.executablePath()?.to_string())
        .canonicalize()
        .ok()
}

fn set_status(
    window: WindowHandle<WritingWindow>,
    app: &mut AsyncApp,
    status: Option<&'static str>,
) {
    let _ = window.update(app, |shell, window, cx| {
        shell.update_status = status.map(|text| {
            let timer = cx.background_executor().timer(STATUS_DURATION);
            let task = cx.spawn_in(window, async move |this, cx| {
                timer.await;
                let _ = this.update_in(cx, |shell, _, cx| {
                    shell.update_status = None;
                    cx.notify();
                });
            });
            (text, task)
        });
        cx.notify();
    });
}

fn on_check_for_updates(cx: &mut App, check: impl Fn(&mut App) + 'static) {
    cx.on_action(move |_: &CheckForUpdates, cx| check(cx));
}

pub(super) fn register(path: Option<PathBuf>, window: WindowHandle<WritingWindow>, cx: &mut App) {
    let updater = path.and_then(|path| {
        let guard = Rc::new(RestartGuard::new(window, cx));
        NATIVE_RESTART_GUARD
            .with(|slot| slot.set(Rc::downgrade(&guard)))
            .ok()?;
        Updater::start(&path, guard).map(Rc::new).or_else(|| {
            eprintln!("Cannot start the updater from {}", path.display());
            None
        })
    });
    on_check_for_updates(cx, move |cx| {
        let updater = updater.clone();
        cx.spawn(async move |cx| {
            let status = match updater {
                None => Some(UNAVAILABLE),
                Some(updater) if updater.check() => None,
                Some(_) => Some("An update check is already in progress."),
            };
            set_status(window, cx, status);
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use std::{fs, io, path::Path};

    use gpui::{EntityInputHandler, OwnedMenuItem, TestAppContext};
    use noiets_core::Vault;
    use objc2::{ClassType, runtime::ClassBuilder};

    use super::*;

    #[test]
    fn framework_must_be_inside_the_running_noiets_bundle() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let app = root.path().join("Noiets.app");
        let frameworks = app.join("Contents/Frameworks");
        let framework = frameworks.join("Sparkle.framework");
        let executable = app.join("Contents/MacOS/noiets");
        fs::create_dir_all(framework.join("Versions/B"))?;
        fs::create_dir_all(executable.parent().unwrap())?;
        fs::write(&executable, [])?;
        fs::write(framework.join("Versions/B/Sparkle"), [])?;
        std::os::unix::fs::symlink("Versions/B/Sparkle", framework.join("Sparkle"))?;
        assert_eq!(
            packaged_framework(&app, &executable, &frameworks, BUNDLE_ID),
            Some(framework.canonicalize()?)
        );
        assert_eq!(
            packaged_framework(&app, &executable, &frameworks, "dev.noiets"),
            None
        );
        assert_eq!(
            packaged_framework(&app, &framework.join("Sparkle"), &frameworks, BUNDLE_ID),
            None
        );
        let outside = root.path().join("Sparkle");
        fs::write(&outside, [])?;
        fs::remove_file(framework.join("Sparkle"))?;
        std::os::unix::fs::symlink(outside, framework.join("Sparkle"))?;
        assert_eq!(
            packaged_framework(&app, &executable, &frameworks, BUNDLE_ID),
            None
        );
        Ok(())
    }

    #[test]
    fn restart_guard_checks_hidden_drafts_and_uncommitted_ime() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        fs::write(root.path().join("One.md"), "One")?;
        fs::write(root.path().join("Two.md"), "Two")?;
        let mut vault = Vault::with_cache(root.path(), cache.path())?;
        vault.open_note("One.md")?;
        vault.edit("Draft")?;
        vault.open_note("Two.md")?;
        let mut app = TestAppContext::single();
        let window = app.add_window(|w, cx| {
            WritingWindow::with_layouts(
                vault,
                "Two".into(),
                |_| Ok(noiets_store::LayoutStore::new(cache.path())),
                w,
                cx,
            )
        });
        let guard = Rc::new(app.update(|cx| RestartGuard::new(window, cx)));
        NATIVE_RESTART_GUARD.with(|slot| assert!(slot.set(Rc::downgrade(&guard)).is_ok()));
        let class = ClassBuilder::new(c"NoietsTestQuitDelegate", NSObject::class())
            .unwrap()
            .register();
        assert!(install_termination_hook(class));
        assert!(!install_termination_hook(class));
        let delegate: Retained<AnyObject> = unsafe { msg_send![class, new] };
        let terminate = || -> NSApplicationTerminateReply {
            unsafe { msg_send![&delegate, applicationShouldTerminate: &*delegate] }
        };
        assert!(!guard.permit_restart());
        app.run_until_parked();
        assert!(!app.has_pending_prompt());
        assert_eq!(terminate(), NSApplicationTerminateReply::TerminateCancel);
        app.run_until_parked();
        assert!(app.has_pending_prompt());
        app.simulate_prompt_answer("Cancel");
        app.run_until_parked();
        window
            .update(&mut app, |shell, _, cx| {
                assert!(shell.update_status.is_some());
                assert_eq!(
                    shell
                        .editor
                        .read(cx)
                        .vault()
                        .draft_text(Path::new("One.md")),
                    Some("Draft")
                );
                assert!(shell.editor.update(cx, |editor, cx| editor.save_all(cx)));
            })
            .unwrap();
        assert!(guard.permit_restart());
        window
            .update(&mut app, |shell, w, cx| {
                shell.editor.update(cx, |editor, cx| {
                    editor.replace_and_mark_text_in_range(Some(0..3), "Two", None, w, cx);
                    assert!(!editor.has_unsaved_changes());
                    assert!(editor.marked_text_range(w, cx).is_some());
                });
            })
            .unwrap();
        assert_eq!(terminate(), NSApplicationTerminateReply::TerminateCancel);
        app.run_until_parked();
        window
            .update(&mut app, |shell, _, _| {
                assert!(shell.update_status.is_some())
            })
            .unwrap();
        app.executor()
            .advance_clock(std::time::Duration::from_secs(20));
        app.run_until_parked();
        window
            .update(&mut app, |shell, _, _| {
                assert!(shell.update_status.is_none())
            })
            .unwrap();
        window
            .update(&mut app, |shell, w, cx| {
                shell.editor.update(cx, |editor, cx| {
                    assert!(editor.marked_text_range(w, cx).is_some());
                    editor.unmark_text(w, cx);
                });
            })
            .unwrap();
        assert_eq!(terminate(), NSApplicationTerminateReply::TerminateNow);
        app.update(|_| assert!(!guard.permit_restart()));
        window
            .update(&mut app, |_, w, _| w.remove_window())
            .unwrap();
        assert_eq!(terminate(), NSApplicationTerminateReply::TerminateNow);
        Ok(())
    }

    #[test]
    fn noiets_menu_dispatches_the_update_action_without_a_focused_window() {
        let app = TestAppContext::single();
        let checked = std::rc::Rc::new(std::cell::Cell::new(false));
        app.update(|cx| {
            let checked = checked.clone();
            on_check_for_updates(cx, move |_| checked.set(true));
            super::super::set_menus(cx);
            let menu = cx
                .get_menus()
                .unwrap()
                .into_iter()
                .find(|menu| menu.name == "Noiets")
                .unwrap();
            let action = menu
                .items
                .into_iter()
                .find_map(|item| match item {
                    OwnedMenuItem::Action {
                        name,
                        action,
                        disabled: false,
                        ..
                    } if name == "Check for Updates…" => Some(action),
                    _ => None,
                })
                .unwrap();
            cx.dispatch_action(action.as_ref());
        });
        assert!(checked.get());
    }
}
