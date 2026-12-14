//! Pages: a declarative description of a screen, laid out by one GPUI view.
//!
//! A screen builds its [`Page`] from the game's state every frame, as React
//! builds a tree from props. The view diffs nothing itself: it re-renders
//! the page each frame, GPUI lays it out, and the clicks come back as the
//! ids of the widgets clicked. Text fields stay the game's own: the page
//! reserves their box, and the screen draws and edits the field there with
//! the immediate-mode code every theme shares.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eternal_ui::Viewport;
use eternal_ui::gpui::prelude::FluentBuilder;
use eternal_ui::gpui::{
    self, Animation, AnimationExt, AnyElement, AppContext, Context, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseMoveEvent, ParentElement, Pixels, Point,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, StyledImage, Window,
    canvas, div, img, point, px, relative, rgb, rgba,
};

use super::{EternalUi, Paint, Paints, Surface, measure, push_draw_cmds};
use crate::ui::menu::*;

pub(super) type Id = SharedString;

pub(super) const WHITE: u32 = 0xffffff;
pub(super) const HOVER_TEXT: u32 = 0xffffa0;
pub(super) const MUTED: u32 = 0xa0a0a0;
pub(super) const DIM: u32 = 0x808080;
pub(super) const DISABLED_TEXT: u32 = 0x707070;
pub(super) const LABEL: u32 = 0xe0e0e0;

const BUTTON_H: f32 = 20.0;

/// One line of text in runs of colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Line(pub Vec<(SharedString, u32)>);

impl Line {
    pub(super) fn new(text: impl Into<SharedString>, color: u32) -> Self {
        Self(vec![(text.into(), color)])
    }
}

/// A vanilla button.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Btn {
    pub id: Id,
    pub label: SharedString,
    /// Drawn right-aligned, for a setting's value.
    pub value: Option<SharedString>,
    pub enabled: bool,
    pub tooltip: Option<SharedString>,
    /// Leads somewhere else: drawn with a chevron.
    pub nav: bool,
    pub icon: Option<Paint>,
    /// The label the test harness finds it by.
    pub note: SharedString,
}

impl Btn {
    pub(super) fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            id: label.clone(),
            note: label.clone(),
            label,
            value: None,
            enabled: true,
            tooltip: None,
            nav: false,
            icon: None,
        }
    }

    pub(super) fn id(mut self, id: impl Into<SharedString>) -> Self {
        self.id = id.into();
        self
    }

    pub(super) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub(super) fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
}

impl From<Btn> for Node {
    fn from(btn: Btn) -> Self {
        Node::Button(btn)
    }
}

/// A vanilla slider, `frac` along.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Slider {
    pub id: Id,
    pub text: SharedString,
    pub frac: f32,
    pub enabled: bool,
    pub tooltip: Option<SharedString>,
    pub note: SharedString,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node {
    /// A small heading over a group.
    Section(SharedString),
    Text(Line),
    /// Wrapped text, centred or not.
    Para(SharedString, u32, bool),
    /// Children side by side, sharing the width.
    Row(Vec<Node>),
    Button(Btn),
    /// A labelled control: the name on the left, the control on the right.
    Setting(SharedString, Box<Node>),
    Slider(Slider),
    Gap(f32),
    /// Muted text centred in the list, for an empty one.
    Note(SharedString),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tab {
    pub id: Id,
    pub label: SharedString,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Page {
    /// The screen's identity: a new key resets the scroll and the keyboard
    /// focus, and replays the entrance.
    pub key: u64,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    pub width: f32,
    pub tabs: Vec<Tab>,
    pub body: Vec<Node>,
    pub footer: Vec<Vec<Node>>,
    /// Centres a body that fits, as a dialog does.
    pub center: bool,
}

impl Page {
    pub(super) fn new(key: u64, title: impl Into<SharedString>, width: f32) -> Self {
        Self {
            key,
            title: title.into(),
            subtitle: None,
            width,
            tabs: Vec::new(),
            body: Vec::new(),
            footer: Vec::new(),
            center: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Button,
    Slider,
}

/// A widget's laid-out box, in GUI pixels.
#[derive(Clone, Debug)]
pub(super) struct Tracked {
    pub id: Id,
    #[cfg_attr(not(feature = "test-harness"), allow(dead_code))]
    pub note: SharedString,
    pub kind: Kind,
    pub enabled: bool,
    pub bounds: [f32; 4],
}

#[derive(Default)]
pub(super) struct Shared {
    clicks: Vec<Id>,
    tracked: Vec<Tracked>,
}

pub(super) struct PageView {
    page: Page,
    shared: Rc<RefCell<Shared>>,
    paints: Rc<RefCell<Paints>>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    hovered: Option<Id>,
    /// The keyboard's focus, an id from `order`.
    focused: Option<Id>,
    /// The enabled clickable widgets of the last render, in order.
    order: Vec<Id>,
    mouse: Point<Pixels>,
    tip: Option<SharedString>,
}

impl PageView {
    fn set_page(&mut self, page: Page) {
        if page.key != self.page.key {
            self.scroll = ScrollHandle::new();
            self.focused = None;
            self.hovered = None;
        }
        self.page = page;
    }

    fn fire(&self, id: Id) {
        self.shared.borrow_mut().clicks.push(id);
    }

    fn paint(&self, paint: &Paint) -> gpui::Img {
        let tag = self.paints.borrow_mut().tag(paint);
        img(eternal_ui::sprites::sprite(tag)).object_fit(gpui::ObjectFit::Fill)
    }

    fn track(&self, id: Id, note: SharedString, kind: Kind, enabled: bool) -> impl IntoElement {
        let shared = self.shared.clone();
        canvas(
            move |bounds, _, _| {
                shared.borrow_mut().tracked.push(Tracked {
                    id,
                    note,
                    kind,
                    enabled,
                    bounds: [
                        bounds.origin.x.as_f32(),
                        bounds.origin.y.as_f32(),
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                    ],
                })
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    fn lit(&self, id: &Id) -> bool {
        self.hovered.as_ref() == Some(id) || self.focused.as_ref() == Some(id)
    }

    fn hover_listener(
        &self,
        id: Id,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.hovered = Some(id.clone());
                this.focused = None;
            } else if this.hovered.as_ref() == Some(&id) {
                this.hovered = None;
            }
            cx.notify();
        })
    }

    fn line(line: &Line) -> gpui::Div {
        div()
            .flex()
            .overflow_hidden()
            .whitespace_nowrap()
            .children(line.0.iter().map(|(text, color)| {
                div()
                    .flex_none()
                    .text_color(rgb(*color))
                    .child(text.clone())
            }))
    }

    fn button(&mut self, btn: &Btn, cx: &mut Context<Self>) -> AnyElement {
        let lit = btn.enabled && self.lit(&btn.id);
        if lit && let Some(tip) = &btn.tooltip {
            self.tip = Some(tip.clone());
        } else if !btn.enabled && self.hovered.as_ref() == Some(&btn.id) {
            self.tip = btn.tooltip.clone();
        }
        let sprite = match (btn.enabled, lit) {
            (false, _) => Paint::Nine(SpriteId::ButtonDisabled, 1),
            (true, true) => Paint::Nine(SpriteId::ButtonHover, 3),
            (true, false) => Paint::Nine(SpriteId::ButtonNormal, 3),
        };
        let color = if !btn.enabled {
            DISABLED_TEXT
        } else if lit {
            HOVER_TEXT
        } else {
            WHITE
        };
        let label = div()
            .min_w(px(0.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(rgb(color))
            .child(btn.label.clone());
        let mut row = div()
            .id(btn.id.clone())
            .relative()
            .w_full()
            .h(px(BUTTON_H))
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(6.0))
            .child(self.paint(&sprite).absolute().top_0().left_0().size_full())
            .child(self.track(btn.id.clone(), btn.note.clone(), Kind::Button, btn.enabled));
        if let Some(icon) = &btn.icon {
            row = row.child(self.paint(icon).flex_none().size(px(12.0)));
        }
        let aside = btn.value.is_some() || btn.nav || btn.icon.is_some();
        if aside {
            row = row.child(label.flex_1());
        } else {
            row = row.justify_center().child(label);
        }
        if let Some(value) = &btn.value {
            let value_color = if btn.enabled {
                if lit { HOVER_TEXT } else { LABEL }
            } else {
                DISABLED_TEXT
            };
            row = row.child(
                div()
                    .flex_none()
                    .text_color(rgb(value_color))
                    .child(value.clone()),
            );
        }
        if btn.nav {
            row = row.child(
                div()
                    .flex_none()
                    .text_color(rgb(if lit { HOVER_TEXT } else { MUTED }))
                    .child(">"),
            );
        }
        let id = btn.id.clone();
        row = row.on_hover(self.hover_listener(id.clone(), cx));
        if btn.enabled {
            self.order.push(id.clone());
            row = row
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, _| this.fire(id.clone())));
        }
        row.into_any_element()
    }

    fn slider(&mut self, slider: &Slider, cx: &mut Context<Self>) -> AnyElement {
        let lit = slider.enabled && self.lit(&slider.id);
        if self.hovered.as_ref() == Some(&slider.id) {
            self.tip = slider.tooltip.clone();
        }
        let track = if lit {
            SpriteId::SliderTrackHover
        } else {
            SpriteId::SliderTrack
        };
        let handle = if lit {
            SpriteId::SliderHandleHover
        } else {
            SpriteId::SliderHandle
        };
        let frac = slider.frac.clamp(0.0, 1.0);
        let color = if !slider.enabled {
            DISABLED_TEXT
        } else if lit {
            HOVER_TEXT
        } else {
            WHITE
        };
        let mut el = div()
            .id(slider.id.clone())
            .relative()
            .w_full()
            .h(px(BUTTON_H))
            .child(
                self.paint(&Paint::Nine(track, 1))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(px(8.0))
                    .left(relative(frac))
                    .ml(px(-8.0 * frac))
                    .child(self.paint(&Paint::Nine(handle, 1)).size_full()),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(color))
                    .child(slider.text.clone()),
            )
            .child(self.track(
                slider.id.clone(),
                slider.note.clone(),
                Kind::Slider,
                slider.enabled,
            ))
            .on_hover(self.hover_listener(slider.id.clone(), cx));
        if slider.enabled {
            el = el.cursor_pointer();
        }
        el.into_any_element()
    }

    fn node(&mut self, node: &Node, cx: &mut Context<Self>) -> AnyElement {
        match node {
            Node::Section(title) => div()
                .pt(px(6.0))
                .pb(px(1.0))
                .text_color(rgb(MUTED))
                .font_family(eternal_ui::FLAT_FAMILY)
                .child(title.clone())
                .into_any_element(),
            Node::Text(line) => Self::line(line).into_any_element(),
            Node::Para(text, color, center) => {
                let el = div().w_full().text_color(rgb(*color)).child(text.clone());
                if *center { el.text_center() } else { el }.into_any_element()
            }
            Node::Row(children) => {
                let mut row = div().w_full().flex().gap(px(6.0));
                for child in children {
                    let child = self.node(child, cx);
                    row = row.child(div().flex_1().min_w(px(0.0)).child(child));
                }
                row.into_any_element()
            }
            Node::Button(btn) => self.button(btn, cx),
            Node::Setting(name, control) => {
                let control = self.node(control, cx);
                div()
                    .w_full()
                    .h(px(BUTTON_H))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(rgb(LABEL))
                            .child(name.clone()),
                    )
                    .child(div().flex_none().w(relative(0.52)).child(control))
                    .into_any_element()
            }
            Node::Slider(slider) => self.slider(slider, cx),
            Node::Gap(h) => div().h(px(*h)).into_any_element(),
            Node::Note(text) => div()
                .w_full()
                .py(px(24.0))
                .flex()
                .justify_center()
                .text_color(rgb(MUTED))
                .child(text.clone())
                .into_any_element(),
        }
    }

    fn tab(&mut self, tab: &Tab, cx: &mut Context<Self>) -> AnyElement {
        let lit = self.lit(&tab.id);
        let sprite = match (tab.active, lit) {
            (true, true) => SpriteId::TabSelectedHighlighted,
            (true, false) => SpriteId::TabSelected,
            (false, true) => SpriteId::TabHighlighted,
            (false, false) => SpriteId::Tab,
        };
        let id = tab.id.clone();
        self.order.push(id.clone());
        div()
            .id(tab.id.clone())
            .relative()
            .flex_1()
            .h(px(BUTTON_H + 2.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(rgb(if tab.active || lit { WHITE } else { MUTED }))
            .child(
                self.paint(&Paint::Nine(sprite, 2))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .child(tab.label.clone())
            .child(self.track(tab.id.clone(), tab.label.clone(), Kind::Button, true))
            .on_hover(self.hover_listener(id.clone(), cx))
            .on_click(cx.listener(move |this, _, _, _| this.fire(id.clone())))
            .into_any_element()
    }

    fn scrollbar(&self) -> Option<AnyElement> {
        let max = self.scroll.max_offset().y.as_f32();
        let view_h = self.scroll.bounds().size.height.as_f32();
        if max < 0.5 || view_h <= 0.0 {
            return None;
        }
        let offset = (-self.scroll.offset().y.as_f32()).clamp(0.0, max);
        let thumb_h = (view_h * view_h / (view_h + max)).max(12.0);
        let top = offset / max * (view_h - thumb_h);
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(2.0))
                .w(px(6.0))
                .child(
                    self.paint(&Paint::Nine(SpriteId::ScrollerBackground, 1))
                        .size_full(),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .top(px(top))
                        .h(px(thumb_h))
                        .child(self.paint(&Paint::Nine(SpriteId::Scroller, 1)).size_full()),
                )
                .into_any_element(),
        )
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.order.is_empty() {
            return;
        }
        let at = self
            .focused
            .as_ref()
            .and_then(|f| self.order.iter().position(|id| id == f));
        let n = self.order.len();
        let step = |forward: bool| match at {
            None if forward => 0,
            None => n - 1,
            Some(at) if forward => (at + 1) % n,
            Some(at) => (at + n - 1) % n,
        };
        match event.keystroke.key.as_str() {
            "tab" => {
                self.focused = Some(self.order[step(!event.keystroke.modifiers.shift)].clone())
            }
            "down" => self.focused = Some(self.order[step(true)].clone()),
            "up" => self.focused = Some(self.order[step(false)].clone()),
            "enter" | "space" => {
                if let Some(id) = self.focused.clone() {
                    self.fire(id);
                }
                return;
            }
            _ => return,
        }
        if let Some(focused) = &self.focused {
            self.hovered = None;
            let _ = focused;
        }
        cx.notify();
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.order.clear();
        self.tip = None;
        self.shared.borrow_mut().tracked.clear();
        let page = self.page.clone();
        let viewport = window.viewport_size();
        let width = page.width.min(viewport.width.as_f32() - 16.0).max(120.0);

        let mut header = div()
            .flex_none()
            .px(px(12.0))
            .pt(px(10.0))
            .pb(px(8.0))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(div().text_color(rgb(WHITE)).child(page.title.clone()));
        if let Some(subtitle) = &page.subtitle {
            header = header.child(
                div()
                    .text_color(rgb(MUTED))
                    .font_family(eternal_ui::FLAT_FAMILY)
                    .child(subtitle.clone()),
            );
        }
        if !page.tabs.is_empty() {
            let mut tabs = div().flex().gap(px(2.0)).pt(px(5.0));
            for tab in &page.tabs {
                tabs = tabs.child(self.tab(tab, cx));
            }
            header = header.child(tabs);
        }

        let mut column = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(10.0))
            .pr(px(12.0));
        for node in &page.body {
            column = column.child(self.node(node, cx));
        }
        // A dialog's panel fits its content; a list's fills the screen and
        // scrolls.
        let body = if page.center {
            div().flex_none().child(column).into_any_element()
        } else {
            div()
                .flex_1()
                .min_h(px(0.0))
                .relative()
                .child(
                    div()
                        .id(("body", page.key as usize))
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(column),
                )
                .children(self.scrollbar())
                .into_any_element()
        };

        let mut footer = div().flex_none().p(px(8.0)).flex().flex_col().gap(px(4.0));
        for row in &page.footer {
            let mut el = div().w_full().flex().gap(px(4.0));
            for node in row {
                let node = self.node(node, cx);
                el = el.child(div().flex_1().min_w(px(0.0)).child(node));
            }
            footer = footer.child(el);
        }

        let separator = || div().flex_none().h(px(1.0)).w_full().bg(rgba(0xffff_ff30));
        let panel = div()
            .w(px(width))
            .when(!page.center, |panel| panel.h_full())
            .when(page.center, |panel| panel.max_h_full())
            .relative()
            .flex()
            .flex_col()
            .bg(rgba(0x0a0c_12c8))
            .border_1()
            .border_color(rgba(0xffff_ff2c))
            .child(header)
            .child(separator())
            .child(body)
            .child(separator())
            .child(footer)
            .with_animation(
                ("page", page.key as usize),
                Animation::new(Duration::from_millis(260)).with_easing(gpui::ease_out_quint()),
                |panel, t| panel.opacity(t).top(px(8.0 * (1.0 - t))),
            );

        let tooltip = self.tip.clone().map(|tip| {
            let right_half = self.mouse.x.as_f32() > viewport.width.as_f32() / 2.0;
            let mut el = div()
                .absolute()
                .top(self.mouse.y - px(14.0))
                .max_w(px(200.0))
                .px(px(4.0))
                .py(px(3.0));
            el = if right_half {
                el.right(viewport.width - self.mouse.x + px(10.0))
            } else {
                el.left(self.mouse.x + px(12.0))
            };
            el.child(
                self.paint(&Paint::Panel)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .child(div().relative().text_color(rgb(WHITE)).child(tip))
        });

        div()
            .id("page-root")
            .size_full()
            .relative()
            .font_family(eternal_ui::FAMILY)
            .text_size(px(8.0))
            .line_height(px(9.0))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.on_key(event, cx)))
            .on_mouse_move(
                cx.listener(|this, event: &MouseMoveEvent, _, _| this.mouse = event.position),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(rgba(0x0000_0050)),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .py(px(10.0))
                    .child(panel),
            )
            .children(tooltip)
    }
}

/// What a page's frame came to.
pub(in crate::ui::menu) struct Frame {
    pub elements: Vec<MenuElement>,
    /// The ids clicked, in order. A list entry clicked twice in a row fires
    /// `"{id}#double"` the second time.
    pub clicks: Vec<Id>,
    /// Slider ids the mouse set, and where.
    pub slides: Vec<(Id, f32)>,
    pub pointer: bool,
}

impl Frame {
    pub(super) fn result(self, action: MenuAction) -> MainMenuResult {
        MainMenuResult {
            clicked_button: !self.clicks.is_empty(),
            elements: self.elements,
            action,
            cursor_pointer: self.pointer,
        }
    }
}

impl MainMenu {
    /// Lays `page` out and draws it, delivering this frame's input.
    pub(super) fn run_page(
        &mut self,
        screen_w: f32,
        screen_h: f32,
        input: &MenuInput,
        text_width_fn: &dyn Fn(&str, f32) -> f32,
        page: Page,
    ) -> Frame {
        let gs = self.gui_scale(screen_w, screen_h);
        let measure = measure(text_width_fn);
        let viewport = Viewport {
            width: screen_w,
            height: screen_h,
            scale: gs,
        };
        let face = self.player_face.clone();
        // Tab and Enter drive the view's focus ring: a page has no text
        // fields to take them.
        let keys = true;
        let ui = self.eternal.get_or_insert_with(EternalUi::new);
        ui.last_frame = Some(Instant::now());
        if ui.surface != Some(Surface::Page) || !ui.host.is_open() || ui.page.is_none() {
            ui.surface = Some(Surface::Page);
            let shared = ui.page_shared.clone();
            let paints = ui.paints.clone();
            ui.page = ui.host.open(&measure, viewport, move |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    PageView {
                        page,
                        shared,
                        paints,
                        focus,
                        scroll: ScrollHandle::new(),
                        hovered: None,
                        focused: None,
                        order: Vec::new(),
                        mouse: point(px(-100.0), px(-100.0)),
                        tip: None,
                    }
                })
            });
            ui.pump.reset();
            ui.active_slider = None;
        } else if let Some(view) = ui.page {
            ui.host.update(&measure, |cx| {
                let _ = view.update(cx, |view, _, cx| {
                    view.set_page(page);
                    cx.notify();
                });
            });
        }

        let events = ui.pump.events(input, keys);
        let cmds = ui.host.frame(&measure, viewport, &events);
        let pointer = ui.host.cursor_pointer();
        let (raw_clicks, tracked) = {
            let mut shared = ui.page_shared.borrow_mut();
            (std::mem::take(&mut shared.clicks), shared.tracked.clone())
        };

        let clicks = raw_clicks;

        // Sliders drag on the game side: GPUI only lays them out.
        let device = |t: &Tracked| t.bounds.map(|v| v * gs);
        let (cx, cy) = input.cursor;
        if input.clicked
            && let Some(t) = tracked.iter().find(|t| {
                let [x, y, w, h] = device(t);
                t.kind == Kind::Slider
                    && t.enabled
                    && cx >= x
                    && cx < x + w
                    && cy >= y
                    && cy < y + h
            })
        {
            ui.active_slider = Some(t.id.clone());
        }
        let mut slides = Vec::new();
        if let Some(id) = ui.active_slider.clone() {
            if input.mouse_held || input.clicked {
                if let Some(t) = tracked.iter().find(|t| t.id == id) {
                    let [x, _, w, _] = device(t);
                    let handle = 8.0 * gs;
                    let frac = ((cx - x - handle / 2.0) / (w - handle).max(1.0)).clamp(0.0, 1.0);
                    slides.push((id, frac));
                }
            } else {
                ui.active_slider = None;
            }
        }

        let mut elements = Vec::with_capacity(cmds.len() + 4);
        elements.push(MenuElement::BlurBackground);
        push_draw_cmds(
            &mut elements,
            &cmds,
            gs,
            face.as_deref(),
            &ui.paints.borrow(),
        );

        #[cfg(feature = "test-harness")]
        for t in &tracked {
            crate::harness::buttons::note(&t.note, device(t));
        }

        Frame {
            elements,
            clicks,
            slides,
            pointer,
        }
    }
}
