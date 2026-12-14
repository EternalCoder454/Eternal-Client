//! Eternal's menus: GPUI views drawn with Minecraft's own textures.
//!
//! GPUI (declarative layout, hover and keyboard focus, animation) runs
//! inside the game through `eternal-ui`. Its frame comes back as draw
//! commands, turned here into the menu renderer's elements: the vanilla
//! widget sprites, the game's font, its player face and server icons.
//!
//! The title screen is a view of its own ([`title`]). Every other screen is
//! a [`page::Page`]: a declarative description each screen builds from the
//! game's state every frame, laid out by one GPUI view. Clicks come back as
//! widget ids that the screen applies after the frame, as its immediate-mode
//! version does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use eternal_ui::gpui::{self, SharedString};
use eternal_ui::{Button as UiButton, DrawCmd, Input, UiHost};

use super::*;

mod page;

/// Game textures the view draws, by `eternal_ui::sprites` tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Tex {
    Button = 1,
    ButtonHover,
    ButtonDisabled,
    Logo,
    Edition,
    Friends,
    Language,
    Accessibility,
    Panel,
    Face,
    HeaderSeparator,
    FooterSeparator,
    Backdrop,
}

impl Tex {
    const ALL: [Tex; 13] = [
        Tex::Button,
        Tex::ButtonHover,
        Tex::ButtonDisabled,
        Tex::Logo,
        Tex::Edition,
        Tex::Friends,
        Tex::Language,
        Tex::Accessibility,
        Tex::Panel,
        Tex::Face,
        Tex::HeaderSeparator,
        Tex::FooterSeparator,
        Tex::Backdrop,
    ];

    fn from_tag(tag: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|tex| *tex as u32 == tag)
    }
}

/// Tags past this draw the icon font's glyph `tag - ICON_TAG`.
pub(super) const ICON_TAG: u32 = 0x1000_0000;

/// Game textures a page draws, interned to `eternal_ui::sprites` tags from
/// [`PAINT_TAG`] up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Paint {
    /// A nine-slice sprite and its border, in GUI pixels.
    Nine(SpriteId, u8),
    /// Vanilla's tooltip frame, hanging past its box as vanilla's does.
    Panel,
}

pub(super) const PAINT_TAG: u32 = 0x100;

#[derive(Default)]
pub(super) struct Paints {
    list: Vec<Paint>,
    index: HashMap<Paint, u32>,
}

impl Paints {
    pub(super) fn tag(&mut self, paint: &Paint) -> u32 {
        if let Some(&tag) = self.index.get(paint) {
            return tag;
        }
        let tag = PAINT_TAG + self.list.len() as u32;
        self.list.push(paint.clone());
        self.index.insert(paint.clone(), tag);
        tag
    }

    fn get(&self, tag: u32) -> Option<&Paint> {
        let index = tag.checked_sub(PAINT_TAG)?;
        // Below the icon tags, which start far above any page's paints.
        if tag >= ICON_TAG {
            return None;
        }
        self.list.get(index as usize)
    }
}

fn push_paint(
    elements: &mut Vec<MenuElement>,
    [x, y, w, h]: [f32; 4],
    paint: &Paint,
    tint: [f32; 4],
    gs: f32,
    _face: Option<&str>,
) {
    match paint {
        Paint::Nine(sprite, border) => elements.push(MenuElement::NineSlice {
            x,
            y,
            w,
            h,
            sprite: *sprite,
            border: f32::from(*border) * gs,
            tint,
        }),
        Paint::Panel => push_panel(elements, [x, y, w, h], tint, gs),
    }
}

/// Vanilla's tooltip sprites carry 9 units of clear margin around the frame
/// (`TooltipRenderUtil`), so they hang past the box.
fn push_panel(elements: &mut Vec<MenuElement>, [x, y, w, h]: [f32; 4], tint: [f32; 4], gs: f32) {
    let m = 9.0 * gs;
    for (sprite, border) in [
        (SpriteId::TooltipBackground, 9.0),
        (SpriteId::TooltipFrame, 10.0),
    ] {
        elements.push(MenuElement::NineSlice {
            x: x - m,
            y: y - m,
            w: w + 2.0 * m,
            h: h + 2.0 * m,
            sprite,
            border: border * gs,
            tint,
        });
    }
}

fn face_element([x, y, w, h]: [f32; 4], tint: [f32; 4], face: Option<&str>) -> MenuElement {
    match face {
        Some(uuid) => MenuElement::SkinFace {
            x,
            y,
            size: w,
            uuid: uuid.to_owned(),
            tint,
        },
        None => MenuElement::Image {
            x,
            y,
            w,
            h,
            sprite: SpriteId::DefaultHead(crate::player::default_skin::STEVE as u8),
            tint,
        },
    }
}

/// Which view the host has open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Page,
}

/// GPUI inside the menu: one host and whichever view it shows.
pub(in crate::ui::menu) struct EternalUi {
    host: UiHost,
    pump: InputPump,
    surface: Option<Surface>,
    last_frame: Option<Instant>,
    page: Option<gpui::WindowHandle<page::PageView>>,
    page_shared: Rc<RefCell<page::Shared>>,
    paints: Rc<RefCell<Paints>>,
    /// The slider the mouse is dragging.
    active_slider: Option<SharedString>,
}

impl EternalUi {
    fn new() -> Self {
        Self {
            host: UiHost::new(|url| {
                if let Err(error) = open::that_detached(url) {
                    tracing::warn!("Failed to open {url}: {error}");
                }
            }),
            pump: InputPump::default(),
            surface: None,
            last_frame: None,
            page: None,
            page_shared: Rc::default(),
            paints: Rc::default(),
            active_slider: None,
        }
    }
}

/// Turns the game's per-frame input into the UI's events.
struct InputPump {
    cursor: (f32, f32),
    mouse_held: bool,
}

impl Default for InputPump {
    fn default() -> Self {
        Self {
            cursor: (f32::NAN, f32::NAN),
            mouse_held: false,
        }
    }
}

impl InputPump {
    /// Forgets the pointer, so the next frame moves it afresh.
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// `keys` passes Tab and Enter on, for the view's focus ring.
    fn events(&mut self, input: &MenuInput, keys: bool) -> Vec<Input> {
        let (x, y) = input.cursor;
        let mut events = Vec::new();
        if (x, y) != self.cursor {
            self.cursor = (x, y);
            events.push(Input::MouseMove { x, y });
        }
        if input.clicked {
            events.push(Input::MouseDown {
                x,
                y,
                button: UiButton::Left,
            });
            self.mouse_held = true;
        }
        if self.mouse_held && !input.mouse_held {
            events.push(Input::MouseUp {
                x,
                y,
                button: UiButton::Left,
            });
            self.mouse_held = false;
        }
        if input.scroll_delta != 0.0 {
            events.push(Input::Scroll {
                x,
                y,
                dx: 0.0,
                dy: input.scroll_delta,
            });
        }
        if keys {
            let key = |key: &str| Input::Key {
                key: key.into(),
                shift: input.shift,
                control: false,
            };
            if input.tab {
                events.push(key("tab"));
            }
            if input.enter {
                events.push(key("enter"));
            }
        }
        events
    }
}

/// The game's glyph advance, in font pixels at the default size.
fn measure<'a>(text_width_fn: &'a dyn Fn(&str, f32) -> f32) -> impl Fn(char, bool) -> f32 + 'a {
    move |ch, bold| {
        let mut buf = [0u8; 4];
        text_width_fn(ch.encode_utf8(&mut buf), eternal_ui::text::EM) + if bold { 1.0 } else { 0.0 }
    }
}

/// The menu renderer's elements for GPUI's draw commands.
pub(super) fn push_draw_cmds(
    elements: &mut Vec<MenuElement>,
    cmds: &[DrawCmd],
    gs: f32,
    face: Option<&str>,
    paints: &Paints,
) {
    let mut clipped = false;
    for cmd in cmds {
        match cmd {
            DrawCmd::Clip(clip) => {
                if clipped {
                    elements.push(MenuElement::ScissorPop);
                }
                clipped = clip.is_some();
                if let Some([x, y, w, h]) = *clip {
                    elements.push(MenuElement::ScissorPush { x, y, w, h });
                }
            }
            DrawCmd::Rect {
                rect: [x, y, w, h],
                radius,
                color,
                border,
            } => {
                let (x, y, w, h, radius) = (*x, *y, *w, *h, *radius);
                match *border {
                    None => elements.push(MenuElement::Rect {
                        x,
                        y,
                        w,
                        h,
                        corner_radius: radius,
                        color: *color,
                    }),
                    Some((width, border)) if color[3] > 0.0 => {
                        elements.push(MenuElement::Rect {
                            x,
                            y,
                            w,
                            h,
                            corner_radius: radius,
                            color: border,
                        });
                        elements.push(MenuElement::Rect {
                            x: x + width,
                            y: y + width,
                            w: (w - 2.0 * width).max(0.0),
                            h: (h - 2.0 * width).max(0.0),
                            corner_radius: (radius - width).max(0.0),
                            color: *color,
                        });
                    }
                    Some((width, border)) => {
                        for [ex, ey, ew, eh] in [
                            [x, y, w, width],
                            [x, y + h - width, w, width],
                            [x, y + width, width, h - 2.0 * width],
                            [x + w - width, y + width, width, h - 2.0 * width],
                        ] {
                            elements.push(MenuElement::Rect {
                                x: ex,
                                y: ey,
                                w: ew,
                                h: eh,
                                corner_radius: 0.0,
                                color: border,
                            });
                        }
                    }
                }
            }
            DrawCmd::Shadow {
                rect: [x, y, w, h],
                radius,
                blur,
                color,
            } => {
                // Three widening layers stand in for the blur.
                for step in 1..=3 {
                    let grow = blur * step as f32 / 3.0;
                    elements.push(MenuElement::Rect {
                        x: x - grow,
                        y: y - grow,
                        w: w + 2.0 * grow,
                        h: h + 2.0 * grow,
                        corner_radius: radius + grow,
                        color: [color[0], color[1], color[2], color[3] / 3.0],
                    });
                }
            }
            DrawCmd::Glyph {
                x,
                y,
                ch,
                size,
                style,
                color,
            } => {
                let mut span = crate::ui::text::TextSpan::new(ch.to_string(), *color);
                span.bold = style.bold;
                span.italic = style.italic;
                if style.shadow && !style.bold && !style.italic {
                    elements.push(MenuElement::Text {
                        x: *x,
                        y: *y,
                        text: span.text,
                        scale: *size,
                        color: *color,
                        centered: false,
                    });
                } else if style.shadow {
                    elements.push(MenuElement::TextSpans {
                        x: *x,
                        y: *y,
                        spans: vec![span],
                        scale: *size,
                        centered: false,
                    });
                } else {
                    elements.push(MenuElement::TextFlat {
                        x: *x,
                        y: *y,
                        text: span.text,
                        scale: *size,
                        color: *color,
                    });
                }
            }
            DrawCmd::Sprite {
                rect: [x, y, w, h],
                tag,
                opacity,
            } => push_sprite(elements, [*x, *y, *w, *h], *tag, *opacity, gs, face, paints),
        }
    }
    if clipped {
        elements.push(MenuElement::ScissorPop);
    }
}

fn push_sprite(
    elements: &mut Vec<MenuElement>,
    [x, y, w, h]: [f32; 4],
    tag: u32,
    opacity: f32,
    gs: f32,
    face: Option<&str>,
    paints: &Paints,
) {
    let tint = [1.0, 1.0, 1.0, opacity];
    if let Some(paint) = paints.get(tag) {
        push_paint(elements, [x, y, w, h], paint, tint, gs, face);
        return;
    }
    if tag >= ICON_TAG {
        if let Some(icon) = char::from_u32(tag - ICON_TAG) {
            elements.push(MenuElement::Icon {
                x: x + w / 2.0,
                y: y + h / 2.0,
                icon,
                scale: h,
                color: tint,
            });
        }
        return;
    }
    let Some(tex) = Tex::from_tag(tag) else {
        return;
    };
    let image = |sprite| MenuElement::Image {
        x,
        y,
        w,
        h,
        sprite,
        tint,
    };
    let nine = |sprite, border: f32| MenuElement::NineSlice {
        x,
        y,
        w,
        h,
        sprite,
        border: border * gs,
        tint,
    };
    let element = match tex {
        Tex::Button => nine(SpriteId::ButtonNormal, 3.0),
        Tex::ButtonHover => nine(SpriteId::ButtonHover, 3.0),
        Tex::ButtonDisabled => nine(SpriteId::ButtonDisabled, 1.0),
        Tex::Logo => image(SpriteId::MinecraftLogo),
        Tex::Edition => image(SpriteId::MinecraftEdition),
        Tex::Friends => image(SpriteId::IconFriends),
        Tex::Language => image(SpriteId::IconLanguage),
        Tex::Accessibility => image(SpriteId::IconAccessibility),
        Tex::Panel => return push_panel(elements, [x, y, w, h], tint, gs),
        Tex::Face => face_element([x, y, w, h], tint, face),
        Tex::HeaderSeparator => image(SpriteId::HeaderSeparator),
        Tex::FooterSeparator => image(SpriteId::FooterSeparator),
        // Frosted glass over the blurred panorama (`BlurBackdrop`).
        Tex::Backdrop => MenuElement::FrostedRect {
            x,
            y,
            w,
            h,
            corner_radius: 0.0,
            tint: [0.42, 0.44, 0.5, 0.82 * opacity],
        },
    };
    elements.push(element);
}
