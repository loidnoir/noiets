use super::WritingWindow;
use gpui::{prelude::*, *};
use noiets_editor::theme::Palette;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pane {
    Tree,
    List,
    Content,
}

pub(super) const SHELL: &str = "NoietsVimShell";
pub(super) const FILTER_CONTEXT: &str = "NoietsVimFilter";

#[derive(Action, Clone, Copy, PartialEq)]
#[action(namespace = noiets, no_json, no_register)]
pub(super) enum ShellKey {
    Down,
    Up,
    First,
    Last,
    Enter,
    Open,
    SaveLayout,
    Filter,
    TreeSearch,
    TreeNextMatch,
    TreePreviousMatch,
    TreeLeft,
    PaneLeft,
    PaneRight,
}

pub(super) fn bind_keys(cx: &mut App) {
    use ShellKey::*;
    for (keys, context) in [
        (
            &[
                ("down", Down),
                ("up", Up),
                ("ctrl-j", Down),
                ("ctrl-k", Up),
                ("ctrl-n", Down),
                ("ctrl-p", Up),
            ][..],
            "Commands",
        ),
        (
            &[
                ("ctrl-h", PaneLeft),
                ("ctrl-l", PaneRight),
                ("cmd-enter", SaveLayout),
            ][..],
            FILTER_CONTEXT,
        ),
        (&[("ctrl-h", PaneLeft), ("ctrl-l", PaneRight)][..], SHELL),
        (
            &[
                ("j", Down),
                ("k", Up),
                ("g g", First),
                ("shift-g", Last),
                ("h", TreeLeft),
                ("l", Open),
                ("ctrl-w h", PaneLeft),
                ("ctrl-w l", PaneRight),
            ][..],
            "NoietsVimShell && !tree-search",
        ),
        (
            &[("enter", Enter), ("/", Filter)][..],
            "NoietsVimShell && !tree",
        ),
        (
            &[
                ("/", TreeSearch),
                ("n", TreeNextMatch),
                ("shift-n", TreePreviousMatch),
            ][..],
            "NoietsVimShell && tree && !tree-search",
        ),
    ] {
        cx.bind_keys(
            keys.iter()
                .map(|&(key, action)| KeyBinding::new(key, action, Some(context))),
        );
    }
}

impl ShellKey {
    pub(super) fn row(self, current: Option<usize>, len: usize) -> Option<usize> {
        let last = len.checked_sub(1)?;
        Some(match self {
            Self::Down => current.map_or(0, |i| i.saturating_add(1).min(last)),
            Self::Up => current.map_or(0, |i| i.saturating_sub(1).min(last)),
            Self::First => 0,
            Self::Last => last,
            _ => return None,
        })
    }
}

impl WritingWindow {
    pub(super) fn pulse_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !cx.reduce_motion() && self.editor.read(cx).vim_enabled() {
            self.focus_pulse = window
                .focused(cx)
                .map(|focus| (focus, cx.background_executor().now()));
            cx.notify();
        }
    }

    pub(super) fn focus_border(
        &mut self,
        palette: Palette,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> impl Fn(Pane) -> Option<Div> + use<> {
        let mut target = None;
        if let Some((focus, started)) = &self.focus_pulse {
            let t = cx
                .background_executor()
                .now()
                .saturating_duration_since(*started)
                .as_secs_f32()
                / 0.4;
            if t < 1.
                && focus.is_focused(window)
                && !cx.reduce_motion()
                && self.editor.read(cx).vim_enabled()
            {
                let pane = self
                    .sidebar
                    .as_ref()
                    .map_or(Pane::Content, |bar| bar.focused_pane(window, cx));
                let eased = 1. - (1. - t).powi(2);
                let alpha = (eased / 0.2).min((1. - eased) / 0.8) * 0.55;
                target = Some((pane, alpha));
                window.request_animation_frame();
            } else {
                self.focus_pulse = None;
            }
        }
        move |pane| {
            target
                .filter(|(active, _)| *active == pane)
                .map(|(_, alpha)| {
                    div()
                        .absolute()
                        .inset(px(6.))
                        .rounded(px(10.))
                        .border_2()
                        .border_color(rgb(palette.heading).opacity(alpha))
                })
        }
    }

    pub(super) fn vim_status(&self, window: &Window, cx: &App) -> Option<String> {
        let status = self.editor.read(cx).vim_status()?;
        if let Some(pane_status) = self
            .sidebar
            .as_ref()
            .and_then(|bar| bar.tree_status(window).or_else(|| bar.list_status(window)))
        {
            return Some(pane_status);
        }
        Some(
            match self
                .sidebar
                .as_ref()
                .and_then(|bar| bar.vim_pane_label(window))
            {
                Some(pane) => format!("{pane} · {status}"),
                None => status,
            },
        )
    }

    pub(super) fn shell_key(&mut self, key: ShellKey, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.commands {
            panel.step(key);
            cx.notify();
            return;
        }
        if !self.editor.read(cx).vim_enabled() {
            return;
        }
        match key {
            ShellKey::PaneLeft | ShellKey::PaneRight => {
                self.transfer_pane(key == ShellKey::PaneLeft, window, cx)
            }
            ShellKey::Filter => self.focus_filter(window, cx),
            _ => self.navigate_sidebar(key, window, cx),
        }
    }
}
