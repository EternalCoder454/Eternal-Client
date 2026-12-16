// Eternal: the Modrinth search screen. GPL-3.0-or-later.

use eternal_input::input::key_bindings::KeyBindings;
use eternal_modrinth::api::Kind;
use eternal_render::renderer::pipelines::menu_overlay::MenuElement;

use super::state::{Event, Img};
use super::widgets::{self, DIM, GREEN, GREY, RED, YELLOW};
use crate::ui::common::{self, WHITE};
use crate::ui::menu::helpers::{push_field_hint, push_scrollbar};
use crate::ui::menu::servers::TextTarget;
use crate::ui::menu::{MainMenu, MainMenuResult, MenuAction, MenuInput, Screen};

/// Rows of category chips shown at most.
const CHIP_ROWS: usize = 3;

impl MainMenu {
    /// The folder packs of the open kind land in.
    pub fn modrinth_dir(&self) -> std::path::PathBuf {
        match self.modrinth.kind() {
            Kind::ResourcePack => self.packs_dir.clone(),
            Kind::Shader => self.shader_packs_dir.clone(),
        }
    }

    /// What a finished download changes outside the browser.
    pub fn handle_modrinth_events(&mut self, events: Vec<Event>, key_bindings: &KeyBindings) {
        for event in events {
            let Event::Installed {
                kind,
                file_name,
                replaced,
            } = event;
            match kind {
                Kind::ResourcePack => self.rescan_packs = true,
                Kind::Shader => {
                    // An updated pack that was selected stays selected.
                    if let Some(old) = replaced
                        && self.shader_pack.as_deref() == Some(old.as_str())
                    {
                        self.shader_pack = Some(file_name);
                        self.save_settings(key_bindings);
                    }
                }
            }
        }
    }

    pub fn build_modrinth_browse(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        measure: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let dir = self.modrinth_dir();
        let events = self.modrinth.tick(&dir);
        self.handle_modrinth_events(events, key_bindings);
        if input.escape {
            return self.leave_modrinth(key_bindings);
        }

        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;
        let cx = sw / 2.0;
        let col_w = (sw - 16.0 * gs).min(340.0 * gs);
        let col_x = cx - col_w / 2.0;
        let mut elements = vec![MenuElement::BlurBackground];
        let mut hovered_any = false;
        common::push_menu_background(&mut elements, sw, sh);
        elements.push(MenuElement::Rect {
            x: 0.0,
            y: 0.0,
            w: sw,
            h: sh,
            corner_radius: 0.0,
            color: [0.0, 0.0, 0.0, 0.45],
        });

        let kind = self.modrinth.kind();
        elements.push(MenuElement::Text {
            x: cx,
            y: 6.0 * gs,
            text: format!("Modrinth: {}", kind.title()),
            scale: fs,
            color: WHITE,
            centered: true,
        });

        // Search, sort and version.
        let row_h = 18.0 * gs;
        let ctrl_y = 6.0 * gs + fs + 6.0 * gs;
        let btn_w = 84.0 * gs;
        let gap = 3.0 * gs;
        let field_w = col_w - 2.0 * btn_w - 2.0 * gap;
        self.text_field(
            &mut elements,
            TextTarget::ModrinthSearch,
            0,
            input,
            col_x,
            ctrl_y,
            field_w,
            row_h,
            fs,
            gs,
            measure,
        );
        push_field_hint(
            &mut elements,
            &self.modrinth_search,
            self.focused_field == Some(0),
            col_x,
            ctrl_y,
            row_h,
            fs,
            gs,
            "Search...",
        );
        let text = self.modrinth_search.value().to_owned();
        self.modrinth.typed_text(&text);

        let sort_label = format!("Sort: {}", self.modrinth.sort.label());
        let h = common::push_button(
            &mut elements,
            cursor,
            col_x + field_w + gap,
            ctrl_y,
            btn_w,
            row_h,
            gs,
            fs,
            &sort_label,
            true,
        );
        hovered_any |= h;
        if h && clicked {
            self.modrinth.sort = self.modrinth.sort.next();
        }
        let version_label = match &self.modrinth.game_version {
            Some(v) => format!("Version: {v}"),
            None => "All versions".to_owned(),
        };
        let h = common::push_button(
            &mut elements,
            cursor,
            col_x + field_w + btn_w + 2.0 * gap,
            ctrl_y,
            btn_w,
            row_h,
            gs,
            fs,
            &version_label,
            true,
        );
        hovered_any |= h;
        if h && clicked {
            self.modrinth.toggle_version_filter();
        }

        // Category chips.
        let chip_h = 12.0 * gs;
        let chip_gap = 3.0 * gs;
        let (mut x, mut y, mut rows) = (col_x, ctrl_y + row_h + 4.0 * gs, 1);
        let names: Vec<String> = self.modrinth.category_names().to_vec();
        let mut toggled = None;
        'chips: for name in &names {
            let w = measure(name, fs) + 8.0 * gs;
            if x + w > col_x + col_w {
                rows += 1;
                if rows > CHIP_ROWS {
                    break 'chips;
                }
                x = col_x;
                y += chip_h + chip_gap;
            }
            let selected = self.modrinth.selected.contains(name);
            let h = widgets::chip(&mut elements, cursor, [x, y, w, chip_h], fs, name, selected);
            hovered_any |= h;
            if h && clicked {
                toggled = Some(name.clone());
            }
            x += w + chip_gap;
        }
        if let Some(name) = toggled {
            self.modrinth.toggle_category(&name);
        }
        let chips_bottom = if names.is_empty() {
            ctrl_y + row_h
        } else {
            y + chip_h
        };

        // The list.
        let footer_h = common::BTN_H * gs + 13.0 * gs;
        let list_top = chips_bottom + 5.0 * gs;
        let list_bottom = sh - footer_h - fs - 6.0 * gs;
        let list_h = (list_bottom - list_top).max(0.0);
        let list_w = col_w - 8.0 * gs;
        widgets::panel(&mut elements, [col_x, list_top, list_w, list_h], gs);
        let item_h = 44.0 * gs;
        let item_gap = 2.0 * gs;
        let pitch = item_h + item_gap;
        let n = self.modrinth.results.len();
        let total_h = n as f32 * pitch + 2.0 * gs;
        let in_list = common::hit_test(cursor, [col_x, list_top, list_w + 8.0 * gs, list_h]);
        self.glide_list(
            in_list,
            -input.scroll_delta * pitch / 2.0,
            (total_h - list_h).max(0.0),
        );
        let bar_x = col_x + list_w + 2.0 * gs;
        hovered_any |= self.drag_scrollbar(input, bar_x, list_top, list_h, total_h, gs, 32.0 * gs);

        elements.push(MenuElement::ScissorPush {
            x: col_x,
            y: list_top,
            w: list_w,
            h: list_h,
        });
        let scroll = self.scroll_offset;
        let mut opened = None;
        let first = ((scroll / pitch) as usize).saturating_sub(1);
        let hits = self.modrinth.results.clone();
        for (i, hit) in hits.iter().enumerate().skip(first) {
            let ry = list_top + 1.0 * gs + i as f32 * pitch - scroll;
            if ry > list_bottom {
                break;
            }
            let rect = [col_x + gs, ry, list_w - 2.0 * gs, item_h];
            let over = in_list
                && common::hit_test(cursor, rect)
                && common::hit_test(cursor, [col_x, list_top, list_w, list_h]);
            if over {
                elements.push(MenuElement::Rect {
                    x: rect[0],
                    y: rect[1],
                    w: rect[2],
                    h: rect[3],
                    corner_radius: 0.0,
                    color: [1.0, 1.0, 1.0, 0.16],
                });
                hovered_any = true;
            }
            #[cfg(feature = "test-harness")]
            crate::ui::harness_buttons::note(&format!("Project: {}", hit.title), rect);
            if over && clicked {
                opened = Some(hit.clone());
            }
            let icon = 36.0 * gs;
            let (ix, iy) = (rect[0] + 4.0 * gs, ry + (item_h - icon) / 2.0);
            match hit.icon_url.as_deref() {
                Some(url) => {
                    // Only rows in view ask for their picture.
                    if matches!(self.modrinth.image(url, 64), Some(Img::Ready(..))) {
                        elements.push(MenuElement::Favicon {
                            x: ix,
                            y: iy,
                            size: icon,
                            address: url.to_owned(),
                        });
                    } else {
                        elements.push(MenuElement::Rect {
                            x: ix,
                            y: iy,
                            w: icon,
                            h: icon,
                            corner_radius: 0.0,
                            color: [1.0, 1.0, 1.0, 0.08],
                        });
                    }
                }
                None => elements.push(MenuElement::Rect {
                    x: ix,
                    y: iy,
                    w: icon,
                    h: icon,
                    corner_radius: 0.0,
                    color: [1.0, 1.0, 1.0, 0.08],
                }),
            }
            let tx = ix + icon + 6.0 * gs;
            let badge = self
                .modrinth
                .installed_for_project(&hit.project_id)
                .map(|i| i.update.is_some());
            let badge_w = badge.map_or(0.0, |_| 44.0 * gs);
            let text_w = rect[0] + rect[2] - tx - 4.0 * gs - badge_w;
            let by = format!("by {}", hit.author);
            let title = widgets::fit(
                &hit.title,
                text_w - measure(&by, fs) - 6.0 * gs,
                fs,
                measure,
            );
            widgets::text(&mut elements, tx, ry + 4.0 * gs, fs, WHITE, title.clone());
            widgets::text(
                &mut elements,
                tx + measure(&title, fs) + 5.0 * gs,
                ry + 4.0 * gs,
                fs,
                DIM,
                by,
            );
            let desc = widgets::fit(&hit.description, text_w, fs, measure);
            widgets::text(
                &mut elements,
                tx,
                ry + 4.0 * gs + fs + 2.0 * gs,
                fs,
                GREY,
                desc,
            );
            let mut stats = format!(
                "{}  {} follows",
                widgets::downloads(hit.downloads),
                eternal_modrinth::api::short_count(hit.follows)
            );
            if !hit.categories.is_empty() {
                stats.push_str("  ");
                stats.push_str(
                    &hit.categories
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
            let stats = widgets::fit(&stats, text_w, fs, measure);
            widgets::text(
                &mut elements,
                tx,
                ry + 4.0 * gs + 2.0 * (fs + 2.0 * gs),
                fs,
                DIM,
                stats,
            );
            if let Some(update) = badge {
                let (label, color) = if update {
                    ("Update", YELLOW)
                } else {
                    ("Installed", GREEN)
                };
                let bw = measure(label, fs) + 8.0 * gs;
                let bx = rect[0] + rect[2] - bw - 4.0 * gs;
                elements.push(MenuElement::Rect {
                    x: bx,
                    y: ry + 4.0 * gs,
                    w: bw,
                    h: fs + 4.0 * gs,
                    corner_radius: 0.0,
                    color: [0.0, 0.0, 0.0, 0.6],
                });
                widgets::text(
                    &mut elements,
                    bx + 4.0 * gs,
                    ry + 6.0 * gs,
                    fs,
                    color,
                    label,
                );
            }
        }
        // Empty and error states, inline.
        let note_y = list_top + 8.0 * gs;
        if n == 0 {
            if let Some(error) = self.modrinth.error.clone() {
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    note_y,
                    fs,
                    RED,
                    widgets::fit(&error, list_w - 12.0 * gs, fs, measure),
                );
                let h = common::push_button(
                    &mut elements,
                    cursor,
                    cx - 40.0 * gs,
                    note_y + fs + 8.0 * gs,
                    80.0 * gs,
                    row_h,
                    gs,
                    fs,
                    "Retry",
                    true,
                );
                hovered_any |= h;
                if h && clicked {
                    self.modrinth.retry();
                }
            } else if self.modrinth.searching() {
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    note_y,
                    fs,
                    GREY,
                    "Searching...",
                );
            } else {
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    note_y,
                    fs,
                    GREY,
                    "No packs match.",
                );
            }
        } else {
            // Infinite scroll: more when the list's end is near.
            let end_in_view = scroll + list_h >= total_h - 3.0 * pitch;
            if end_in_view && self.modrinth.wants_more() {
                self.modrinth.load_more();
            }
            if self.modrinth.searching() {
                let ly = list_top + 1.0 * gs + n as f32 * pitch - scroll + 2.0 * gs;
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    ly,
                    fs,
                    GREY,
                    "Loading more...",
                );
            } else if let Some(error) = self.modrinth.error.clone() {
                let ly = list_top + 1.0 * gs + n as f32 * pitch - scroll + 2.0 * gs;
                widgets::text(
                    &mut elements,
                    col_x + 6.0 * gs,
                    ly,
                    fs,
                    RED,
                    widgets::fit(&error, list_w - 12.0 * gs, fs, measure),
                );
            }
        }
        elements.push(MenuElement::ScissorPop);
        push_scrollbar(
            &mut elements,
            bar_x,
            list_top,
            list_h,
            total_h,
            self.scroll_offset,
            gs,
            32.0 * gs,
        );

        // The status line and the footer.
        let status_y = list_bottom + 3.0 * gs;
        if !self.modrinth.jobs.is_empty() {
            let line: Vec<String> = self
                .modrinth
                .jobs
                .iter()
                .map(|j| format!("{} {}%", j.label, (j.progress.fraction() * 100.0) as u32))
                .collect();
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                GREY,
                format!("Installing {}", line.join(", ")),
            );
        } else if let Some(status) = &self.modrinth.status {
            let color = if status.error { RED } else { GREEN };
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                color,
                widgets::fit(&status.text, col_w, fs, measure),
            );
        } else if self.modrinth.total > 0 {
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                DIM,
                format!("{} packs", self.modrinth.total),
            );
        }
        let done_w = 150.0 * gs;
        let done_y = sh - footer_h + (footer_h - common::BTN_H * gs) / 2.0;
        let h = common::push_button(
            &mut elements,
            cursor,
            cx - done_w / 2.0,
            done_y,
            done_w,
            common::BTN_H * gs,
            gs,
            fs,
            "Done",
            true,
        );
        hovered_any |= h;
        if h && clicked {
            return self.leave_modrinth(key_bindings);
        }
        // Eternal: every update the check found, in one click.
        let updates = self.modrinth.update_count();
        if updates > 0 {
            let update_w = 100.0 * gs;
            let h = common::push_button(
                &mut elements,
                cursor,
                cx - done_w / 2.0 - gap - update_w,
                done_y,
                update_w,
                common::BTN_H * gs,
                gs,
                fs,
                &format!("Update All ({updates})"),
                true,
            );
            hovered_any |= h;
            if h && clicked {
                self.modrinth.update_all(&dir);
            }
        }

        if let Some(hit) = opened {
            self.modrinth.browse_scroll = self.scroll_offset;
            self.modrinth.open_project(&hit);
            self.scroll_offset = 0.0;
            self.set_screen(Screen::ModrinthProject, key_bindings);
        }

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: hovered_any,
            clicked_button: false,
        }
    }

    pub fn leave_modrinth(&mut self, key_bindings: &KeyBindings) -> MainMenuResult {
        self.modrinth.leave();
        let back = self.modrinth_back_screen();
        self.set_screen(back, key_bindings);
        crate::ui::menu::helpers::empty_result()
    }
}
