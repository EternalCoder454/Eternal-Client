//! Eternal: vanilla `CodeOfConductScreen` (a `WarningScreen`): the server's
//! code of conduct, which the player acknowledges or disconnects over. The
//! `servers.json` entry remembers the Java `String.hashCode` of an
//! acknowledged text, as vanilla's `ServerData.acceptedCodeOfConduct` does.

use crate::chat_component::Component;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::ui::chat::wrap_spans;
use crate::ui::common::{self, LINE_HEIGHT};
use crate::ui::text::{TextSpan, format_component_spans};

/// `WarningScreen.MESSAGE_PADDING`: the screen's width and height the
/// message gives up.
const MESSAGE_PADDING: i32 = 100;
/// The padding around the message (`LayoutSettings.padding(12)`).
const CELL_PADDING: i32 = 12;
/// `Checkbox.getBoxSize`: a line and 8.
const CHECKBOX_SIZE: i32 = LINE_HEIGHT + 8;
/// `Button.DEFAULT_WIDTH`.
const BUTTON_WIDTH: i32 = 150;

/// Java's `String.hashCode`, which vanilla stores for an acknowledged code.
pub fn java_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// What the player answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Acknowledge, and whether to stop showing this text.
    Accept {
        remember: bool,
    },
    Disconnect,
}

pub struct CodeOfConduct {
    pub text: String,
    stop_showing: bool,
    /// The first visible message row.
    scroll: usize,
    pub answer: Option<Answer>,
}

impl CodeOfConduct {
    pub fn new(text: String) -> Self {
        Self {
            text,
            stop_showing: false,
            scroll: 0,
            answer: None,
        }
    }

    /// Draws the screen and takes this frame's input. `wheel` is the scroll
    /// in lines (up positive).
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        cursor: (f32, f32),
        clicked: bool,
        wheel: f32,
        width0: &dyn Fn(&[TextSpan]) -> f32,
    ) {
        common::push_menu_background(elements, screen_w, screen_h);
        let width = (screen_w / gs).ceil() as i32;
        let height = (screen_h / gs).ceil() as i32;
        let fs = common::FONT_SIZE * gs;
        let text_width = |spans: &[TextSpan]| width0(spans).round() as i32;

        let mut title = Component::translate("multiplayer.codeOfConduct.title", Vec::new());
        title.style.bold = Some(true);
        let title = format_component_spans(&title, common::WHITE);
        let message_width = (width - MESSAGE_PADDING).max(1);
        let lines = wrap_spans(
            &format_component_spans(&Component::text(self.text.clone()), common::WHITE),
            message_width as f32,
            width0,
        );
        // `FittingMultiLineTextWidget.minimizeHeight`: whole rows that fit.
        let max_rows = ((height - MESSAGE_PADDING) / LINE_HEIGHT).max(1) as usize;
        let rows = lines.len().min(max_rows);
        let max_scroll = lines.len() - rows;
        if wheel != 0.0 {
            self.scroll =
                (self.scroll as i32 - wheel.signum() as i32).clamp(0, max_scroll as i32) as usize;
        }
        self.scroll = self.scroll.min(max_scroll);

        // The vertical layout: title, the padded message, the checkbox and
        // the buttons, with 8 between, centred on the screen.
        let message_height = rows as i32 * LINE_HEIGHT;
        let check_label = crate::lang::translate("multiplayer.codeOfConduct.check")
            .unwrap_or("Do not notify again for this Code of Conduct");
        let check_spans = vec![TextSpan::new(check_label.to_owned(), common::WHITE)];
        let check_width = CHECKBOX_SIZE + 4 + text_width(&check_spans);
        let total =
            LINE_HEIGHT + 8 + CELL_PADDING * 2 + message_height + 8 + CHECKBOX_SIZE + 8 + 20;
        let mut y = (height - total) / 2;
        let center = width / 2;

        let title_width = text_width(&title);
        elements.push(MenuElement::McText {
            x: (center - title_width / 2) as f32 * gs,
            y: y as f32 * gs,
            spans: title,
            scale: fs,
            centered: false,
            shadow: true,
        });
        y += LINE_HEIGHT + 8 + CELL_PADDING;
        let message_x = center - message_width / 2;
        for (row, line) in lines.iter().skip(self.scroll).take(rows).enumerate() {
            elements.push(MenuElement::McText {
                x: message_x as f32 * gs,
                y: (y + row as i32 * LINE_HEIGHT) as f32 * gs,
                spans: line.clone(),
                scale: fs,
                centered: false,
                shadow: true,
            });
        }
        y += message_height + CELL_PADDING + 8;

        // `Checkbox`: the box, then the label centred beside it.
        let check_x = center - check_width / 2;
        let check_rect = [
            check_x as f32 * gs,
            y as f32 * gs,
            check_width as f32 * gs,
            CHECKBOX_SIZE as f32 * gs,
        ];
        let hovered = common::hit_test(cursor, check_rect);
        let sprite = match (self.stop_showing, hovered) {
            (true, true) => SpriteId::CheckboxSelectedHighlighted,
            (true, false) => SpriteId::CheckboxSelected,
            (false, true) => SpriteId::CheckboxHighlighted,
            (false, false) => SpriteId::Checkbox,
        };
        elements.push(MenuElement::Image {
            x: check_rect[0],
            y: check_rect[1],
            w: CHECKBOX_SIZE as f32 * gs,
            h: CHECKBOX_SIZE as f32 * gs,
            sprite,
            tint: common::WHITE,
        });
        elements.push(MenuElement::McText {
            x: (check_x + CHECKBOX_SIZE + 4) as f32 * gs,
            y: (y + CHECKBOX_SIZE / 2 - LINE_HEIGHT / 2) as f32 * gs,
            spans: check_spans,
            scale: fs,
            centered: false,
            shadow: true,
        });
        if clicked && hovered {
            self.stop_showing = !self.stop_showing;
        }
        y += CHECKBOX_SIZE + 8;

        // Acknowledge and Disconnect, 8 apart.
        let row_x = center - (BUTTON_WIDTH * 2 + 8) / 2;
        let buttons = [
            ("gui.acknowledge", "Acknowledge", row_x),
            ("menu.disconnect", "Disconnect", row_x + BUTTON_WIDTH + 8),
        ];
        for (index, (key, fallback, x)) in buttons.into_iter().enumerate() {
            let hovered = common::push_button(
                elements,
                cursor,
                x as f32 * gs,
                y as f32 * gs,
                BUTTON_WIDTH as f32 * gs,
                20.0 * gs,
                gs,
                fs,
                crate::lang::translate(key).unwrap_or(fallback),
                true,
            );
            if clicked && hovered && self.answer.is_none() {
                self.answer = Some(if index == 0 {
                    Answer::Accept {
                        remember: self.stop_showing,
                    }
                } else {
                    Answer::Disconnect
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Java's `"hello".hashCode()` and `"".hashCode()`.
    #[test]
    fn the_hash_is_javas_string_hash_code() {
        assert_eq!(java_hash(""), 0);
        assert_eq!(java_hash("hello"), 99_162_322);
        // A text long enough to wrap the 32 bit hash around.
        assert_eq!(
            java_hash("The quick brown fox jumps over the lazy dog"),
            -609_428_141
        );
        // Characters outside the BMP hash as their two UTF-16 units.
        assert_eq!(java_hash("\u{1f600}"), 1_772_899);
    }
}
