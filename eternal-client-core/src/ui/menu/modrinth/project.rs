// Eternal: a Modrinth project's page: its description, gallery and versions,
// with the install and update buttons. GPL-3.0-or-later.

use eternal_input::input::key_bindings::KeyBindings;
use eternal_modrinth::api::Version;
use eternal_modrinth::markdown;
use eternal_render::renderer::pipelines::menu_overlay::MenuElement;
use eternal_text::text_span::TextSpan;

use super::state::{Img, Tab};
use super::widgets::{self, DIM, GREEN, GREY, LINK, RED, YELLOW};
use crate::ui::common::{self, WHITE};
use crate::ui::menu::helpers::push_scrollbar;
use crate::ui::menu::{MainMenu, MainMenuResult, MenuAction, MenuInput, Screen};

impl MainMenu {
    pub fn build_modrinth_project(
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
        let Some(mut p) = self.modrinth.project.take() else {
            self.set_screen(Screen::ModrinthBrowse, key_bindings);
            return crate::ui::menu::helpers::empty_result();
        };
        if input.escape {
            return self.close_modrinth_project(key_bindings);
        }

        let kind = self.modrinth.kind();
        let gs = self.gui_scale(sw, sh);
        let fs = common::FONT_SIZE * gs;
        let cursor = input.cursor;
        let clicked = input.clicked;
        let cx = sw / 2.0;
        let col_w = (sw - 16.0 * gs).min(340.0 * gs);
        let col_x = cx - col_w / 2.0;
        let mut elements = vec![MenuElement::BlurBackground];
        let mut hovered_any = false;
        self.modrinth.hover_link = None;
        common::push_menu_background(&mut elements, sw, sh);
        elements.push(MenuElement::Rect {
            x: 0.0,
            y: 0.0,
            w: sw,
            h: sh,
            corner_radius: 0.0,
            color: [0.0, 0.0, 0.0, 0.45],
        });

        // Header: icon, names and numbers.
        let top = 6.0 * gs;
        let icon = 40.0 * gs;
        match p.hit.icon_url.clone() {
            Some(url)
                if matches!(
                    self.modrinth.image(&url, widgets::icon_cell(gs)),
                    Some(Img::Ready(..))
                ) =>
            {
                elements.push(MenuElement::Favicon {
                    x: col_x,
                    y: top,
                    size: icon,
                    address: url,
                });
            }
            _ => elements.push(MenuElement::Rect {
                x: col_x,
                y: top,
                w: icon,
                h: icon,
                corner_radius: 0.0,
                color: [1.0, 1.0, 1.0, 0.08],
            }),
        }
        let tx = col_x + icon + 6.0 * gs;
        let text_w = col_w - icon - 6.0 * gs;
        widgets::text(
            &mut elements,
            tx,
            top,
            fs,
            WHITE,
            widgets::fit(&p.hit.title, text_w, fs, measure),
        );
        widgets::text(
            &mut elements,
            tx,
            top + fs + 2.0 * gs,
            fs,
            GREY,
            widgets::fit(&format!("by {}", p.hit.author), text_w, fs, measure),
        );
        let counts = format!(
            "{}  {} follows",
            widgets::downloads(p.hit.downloads),
            eternal_modrinth::api::short_count(p.hit.follows)
        );
        widgets::text(
            &mut elements,
            tx,
            top + 2.0 * (fs + 2.0 * gs),
            fs,
            DIM,
            widgets::fit(&counts, text_w, fs, measure),
        );
        let summary = p
            .detail
            .as_ref()
            .map_or(&p.hit.description, |d| &d.description);
        let summary_y = top + icon + 4.0 * gs;
        widgets::text(
            &mut elements,
            col_x,
            summary_y,
            fs,
            GREY,
            widgets::fit(summary, col_w, fs, measure),
        );

        // Install, update, open on Modrinth.
        let btn_h = 18.0 * gs;
        let btn_y = summary_y + fs + 5.0 * gs;
        let installed = self.modrinth.installed_for_project(&p.id).cloned();
        let job_progress = self.modrinth.job_for(&p.id).map(|j| j.progress.fraction());
        // Eternal: with nothing made for this game version, the newest
        // version for any game version, as the Versions tab offers it.
        let newest: Option<Version> = p
            .versions
            .as_ref()
            .and_then(|v| v.first().cloned())
            .or_else(|| p.versions_all.as_ref().and_then(|v| v.first().cloned()));
        let main_w = 110.0 * gs;
        let mut start: Option<(Version, Option<String>)> = None;
        // Eternal: a world server's add-on goes in through the world, which
        // keeps the record and picks the build for its server.
        let mut toggle_addon = None;
        if kind.is_server() {
            let added = self.addon_added(&p.id);
            let label = if added {
                "Remove from World"
            } else {
                "Add to World"
            };
            let h = common::push_button(
                &mut elements,
                cursor,
                col_x,
                btn_y,
                main_w,
                btn_h,
                gs,
                fs,
                label,
                true,
            );
            hovered_any |= h;
            if h && clicked {
                toggle_addon = Some(added);
            }
        } else if let Some(fraction) = job_progress {
            let label = format!("Installing {}%", (fraction * 100.0) as u32);
            common::push_button(
                &mut elements,
                cursor,
                col_x,
                btn_y,
                main_w,
                btn_h,
                gs,
                fs,
                &label,
                false,
            );
            widgets::progress_bar(
                &mut elements,
                [col_x, btn_y + btn_h + 2.0 * gs, main_w, 3.0 * gs],
                fraction,
            );
        } else if let Some(update) = installed
            .as_ref()
            .and_then(|i| i.update.clone().map(|u| (u, i.file_name.clone())))
        {
            let h = common::push_button(
                &mut elements,
                cursor,
                col_x,
                btn_y,
                main_w,
                btn_h,
                gs,
                fs,
                "Update",
                true,
            );
            hovered_any |= h;
            if h && clicked {
                start = Some((update.0, Some(update.1)));
            }
        } else if installed.is_some() {
            common::push_button(
                &mut elements,
                cursor,
                col_x,
                btn_y,
                main_w,
                btn_h,
                gs,
                fs,
                "Installed",
                false,
            );
        } else {
            let ready = newest.is_some();
            // Eternal: say which game version a fallback was made for.
            let for_other = p.versions.as_ref().is_some_and(Vec::is_empty);
            let label = match newest.as_ref().and_then(|v| v.game_versions.last()) {
                Some(game) if for_other => format!("Install (for {game})"),
                _ => "Install Latest".to_owned(),
            };
            let h = common::push_button(
                &mut elements,
                cursor,
                col_x,
                btn_y,
                main_w,
                btn_h,
                gs,
                fs,
                &label,
                ready,
            );
            hovered_any |= h;
            if h && clicked
                && let Some(v) = newest.clone()
            {
                start = Some((v, None));
            }
        }
        let page_w = 110.0 * gs;
        let h = common::push_button(
            &mut elements,
            cursor,
            col_x + main_w + 4.0 * gs,
            btn_y,
            page_w,
            btn_h,
            gs,
            fs,
            "Open on Modrinth",
            true,
        );
        hovered_any |= h;
        if h && clicked
            && let Some(d) = &p.detail
        {
            let url = d.page_url(kind);
            if markdown::openable(&url) {
                let _ = open::that_detached(url);
            }
        }
        if let Some((version, replaces)) = start {
            self.modrinth
                .start_install(&p.id, &p.hit.title, &version, dir.clone(), replaces);
        }
        if let Some(added) = toggle_addon {
            self.toggle_addon(&p.id, &p.hit.title, added);
        }

        // Tabs.
        let tab_y = btn_y + btn_h + 8.0 * gs;
        let tab_h = 14.0 * gs;
        let tab_w = (col_w - 8.0 * gs) / 3.0;
        for (i, (tab, label)) in [
            (Tab::Description, "Description"),
            (Tab::Gallery, "Gallery"),
            (Tab::Versions, "Versions"),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = [col_x + i as f32 * (tab_w + 4.0 * gs), tab_y, tab_w, tab_h];
            let h = widgets::chip(&mut elements, cursor, rect, fs, label, p.tab == tab);
            hovered_any |= h;
            if h && clicked && p.tab != tab {
                p.tab = tab;
                self.scroll_offset = 0.0;
                self.glide_reset();
                self.modrinth.touch_atlas();
            }
        }

        // The content, scrolled.
        let footer_h = common::BTN_H * gs + 13.0 * gs;
        let list_top = tab_y + tab_h + 5.0 * gs;
        let list_bottom = sh - footer_h - fs - 6.0 * gs;
        let list_h = (list_bottom - list_top).max(0.0);
        let list_w = col_w - 8.0 * gs;
        widgets::panel(&mut elements, [col_x, list_top, list_w, list_h], gs);
        let inner_x = col_x + 6.0 * gs;
        let inner_w = list_w - 12.0 * gs;
        let in_list = common::hit_test(cursor, [col_x, list_top, list_w + 8.0 * gs, list_h]);
        let line_h = fs + 2.0 * gs;
        let all_versions = p.all_versions;
        let versions: Vec<Version> = if all_versions {
            p.versions_all.clone()
        } else {
            p.versions.clone()
        }
        .unwrap_or_default();

        let total_h = match p.tab {
            Tab::Description => match &p.lines {
                Some((_, lines)) => {
                    lines.iter().map(|l| line_h + l.gap * line_h).sum::<f32>() + 8.0 * gs
                }
                None => 0.0,
            },
            Tab::Gallery => {
                let cell = 100.0 * gs;
                let rows = p.detail.as_ref().map_or(0, |d| d.gallery.len()).div_ceil(2);
                rows as f32 * (cell + fs + 8.0 * gs) + 8.0 * gs
            }
            Tab::Versions => versions.len() as f32 * 34.0 * gs + 8.0 * gs + 20.0 * gs,
        };
        self.glide_list(
            in_list,
            -input.scroll_delta * line_h * 2.0,
            (total_h - list_h).max(0.0),
        );
        let bar_x = col_x + list_w + 2.0 * gs;
        hovered_any |= self.drag_scrollbar(input, bar_x, list_top, list_h, total_h, gs, 32.0 * gs);
        let scroll = self.scroll_offset;

        elements.push(MenuElement::ScissorPush {
            x: col_x,
            y: list_top,
            w: list_w,
            h: list_h,
        });
        let cursor_in = common::hit_test(cursor, [col_x, list_top, list_w, list_h]);
        match p.tab {
            Tab::Description => {
                if let Some(error) = &p.error {
                    widgets::text(
                        &mut elements,
                        inner_x,
                        list_top + 6.0 * gs,
                        fs,
                        RED,
                        widgets::fit(error, inner_w, fs, measure),
                    );
                } else if p.detail.is_none() {
                    widgets::text(
                        &mut elements,
                        inner_x,
                        list_top + 6.0 * gs,
                        fs,
                        GREY,
                        "Loading...",
                    );
                } else {
                    let key = inner_w as i32;
                    if p.lines.as_ref().is_none_or(|(k, _)| *k != key) {
                        let lines = markdown::layout(&p.blocks, inner_w, gs, &|s| measure(s, fs));
                        p.lines = Some((key, lines));
                    }
                    let mut y = list_top + 4.0 * gs - scroll;
                    for line in &p
                        .lines
                        .as_ref()
                        .map(|(_, l)| l.as_slice())
                        .unwrap_or_default()
                        .to_vec()
                    {
                        y += line.gap * line_h;
                        if y > list_bottom {
                            break;
                        }
                        if y + line_h >= list_top {
                            if line.rule {
                                elements.push(MenuElement::Rect {
                                    x: inner_x,
                                    y: y + line_h / 2.0,
                                    w: inner_w,
                                    h: gs,
                                    corner_radius: 0.0,
                                    color: [1.0, 1.0, 1.0, 0.25],
                                });
                            }
                            if line.quote {
                                elements.push(MenuElement::Rect {
                                    x: inner_x,
                                    y,
                                    w: gs,
                                    h: line_h,
                                    corner_radius: 0.0,
                                    color: [1.0, 1.0, 1.0, 0.4],
                                });
                            }
                            for run in &line.runs {
                                let w = measure(&run.text, fs);
                                let rx = inner_x + run.x;
                                let over_link = run.link.as_ref().is_some_and(|_| {
                                    cursor_in && common::hit_test(cursor, [rx, y, w, line_h])
                                });
                                let color = if run.link.is_some() {
                                    if over_link { WHITE } else { LINK }
                                } else if line.heading > 0 {
                                    [1.0, 1.0, 0.75, 1.0]
                                } else if run.code {
                                    [0.8, 0.9, 0.7, 1.0]
                                } else if line.quote {
                                    GREY
                                } else {
                                    [0.9, 0.9, 0.9, 1.0]
                                };
                                let mut span = TextSpan::new(run.text.clone(), color);
                                span.bold = run.bold;
                                span.italic = run.italic;
                                span.underline = run.link.is_some();
                                elements.push(MenuElement::TextSpans {
                                    x: rx,
                                    y,
                                    spans: vec![span],
                                    scale: fs,
                                    centered: false,
                                });
                                if over_link && let Some(url) = &run.link {
                                    hovered_any = true;
                                    self.modrinth.hover_link = Some(url.clone());
                                    if clicked && markdown::openable(url) {
                                        let _ = open::that_detached(url.clone());
                                    }
                                }
                            }
                        }
                        y += line_h;
                    }
                }
            }
            Tab::Gallery => {
                let gallery = p.detail.as_ref().map(|d| d.gallery.clone());
                match gallery {
                    None => widgets::text(
                        &mut elements,
                        inner_x,
                        list_top + 6.0 * gs,
                        fs,
                        GREY,
                        "Loading...",
                    ),
                    Some(g) if g.is_empty() => widgets::text(
                        &mut elements,
                        inner_x,
                        list_top + 6.0 * gs,
                        fs,
                        GREY,
                        "This project has no gallery images.",
                    ),
                    Some(g) => {
                        let cell = 100.0 * gs;
                        let gap = 6.0 * gs;
                        for (i, image) in g.iter().enumerate() {
                            let (col, row) = (i % 2, i / 2);
                            let x = inner_x + col as f32 * (cell + gap);
                            let y =
                                list_top + 4.0 * gs + row as f32 * (cell + fs + 8.0 * gs) - scroll;
                            if y > list_bottom || y + cell + fs < list_top {
                                continue;
                            }
                            elements.push(MenuElement::Rect {
                                x,
                                y,
                                w: cell,
                                h: cell,
                                corner_radius: 0.0,
                                color: [1.0, 1.0, 1.0, 0.06],
                            });
                            if matches!(self.modrinth.image(&image.url, 256), Some(Img::Ready(..)))
                            {
                                elements.push(MenuElement::Favicon {
                                    x,
                                    y,
                                    size: cell,
                                    address: image.url.clone(),
                                });
                            } else {
                                widgets::text(
                                    &mut elements,
                                    x + 4.0 * gs,
                                    y + 4.0 * gs,
                                    fs,
                                    DIM,
                                    "Loading...",
                                );
                            }
                            if let Some(title) = &image.title {
                                widgets::text(
                                    &mut elements,
                                    x,
                                    y + cell + 2.0 * gs,
                                    fs,
                                    GREY,
                                    widgets::fit(title, cell, fs, measure),
                                );
                            }
                        }
                    }
                }
            }
            Tab::Versions => {
                let toggle = if all_versions {
                    "Showing: all versions".to_owned()
                } else {
                    format!(
                        "Showing: {} only",
                        self.modrinth
                            .game_version
                            .clone()
                            .unwrap_or_else(|| eternal_modrinth::DEFAULT_GAME_VERSION.to_owned())
                    )
                };
                let ty = list_top + 4.0 * gs - scroll;
                let h = widgets::chip(
                    &mut elements,
                    cursor,
                    [inner_x, ty, 120.0 * gs, 12.0 * gs],
                    fs,
                    &toggle,
                    false,
                );
                hovered_any |= h && cursor_in;
                if h && cursor_in && clicked {
                    p.all_versions = !p.all_versions;
                }
                let row_h = 34.0 * gs;
                if let Some(e) = &p.versions_error {
                    widgets::text(
                        &mut elements,
                        inner_x,
                        ty + 18.0 * gs,
                        fs,
                        RED,
                        widgets::fit(e, inner_w, fs, measure),
                    );
                } else if versions.is_empty() {
                    let loading = if all_versions {
                        p.versions_all.is_none()
                    } else {
                        p.versions.is_none()
                    };
                    let msg = if loading {
                        "Loading..."
                    } else {
                        "No versions for this game version."
                    };
                    widgets::text(&mut elements, inner_x, ty + 18.0 * gs, fs, GREY, msg);
                }
                let mut install: Option<(Version, Option<String>)> = None;
                for (i, v) in versions.iter().enumerate() {
                    let y = ty + 18.0 * gs + i as f32 * row_h;
                    if y > list_bottom || y + row_h < list_top {
                        continue;
                    }
                    let btn_w = 54.0 * gs;
                    let name = if v.name.is_empty() {
                        &v.version_number
                    } else {
                        &v.name
                    };
                    widgets::text(
                        &mut elements,
                        inner_x,
                        y,
                        fs,
                        WHITE,
                        widgets::fit(name, inner_w - btn_w - 6.0 * gs, fs, measure),
                    );
                    let games: Vec<&str> =
                        v.game_versions.iter().take(3).map(String::as_str).collect();
                    let detail = format!(
                        "{} - {} - {} - {}",
                        v.version_number,
                        v.version_type,
                        games.join(", "),
                        widgets::downloads(v.downloads)
                    );
                    widgets::text(
                        &mut elements,
                        inner_x,
                        y + fs + 2.0 * gs,
                        fs,
                        DIM,
                        widgets::fit(&detail, inner_w - btn_w - 6.0 * gs, fs, measure),
                    );
                    // Eternal: a server's add-on is added from the header,
                    // which picks the build for the world's server.
                    if kind.is_server() {
                        continue;
                    }
                    let have = self.modrinth.has_version(&p.id, v);
                    let other = installed.as_ref().filter(|_| !have);
                    let label = if have {
                        "Installed"
                    } else if other.is_some() {
                        "Switch"
                    } else {
                        "Install"
                    };
                    let busy = job_progress.is_some();
                    let hovered = common::push_button(
                        &mut elements,
                        if cursor_in { cursor } else { (-1.0, -1.0) },
                        inner_x + inner_w - btn_w,
                        y,
                        btn_w,
                        16.0 * gs,
                        gs,
                        fs,
                        label,
                        !have && !busy,
                    );
                    hovered_any |= hovered;
                    if hovered && clicked && !have && !busy {
                        install = Some((v.clone(), other.map(|i| i.file_name.clone())));
                    }
                }
                if let Some((v, replaces)) = install {
                    self.modrinth
                        .start_install(&p.id, &p.hit.title, &v, dir.clone(), replaces);
                }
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

        // Status, link under the cursor, and Back.
        let status_y = list_bottom + 3.0 * gs;
        if let Some(link) = self.modrinth.hover_link.clone() {
            widgets::text(
                &mut elements,
                col_x,
                status_y,
                fs,
                LINK,
                widgets::fit(&link, col_w, fs, measure),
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
        } else if let Some(i) = &installed {
            let note = if i.update.is_some() {
                ("An update is available", YELLOW)
            } else {
                ("Installed", GREEN)
            };
            widgets::text(&mut elements, col_x, status_y, fs, note.1, note.0);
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
            "Back",
            true,
        );
        hovered_any |= h;
        let back = h && clicked;

        self.modrinth.project = Some(p);
        if back {
            return self.close_modrinth_project(key_bindings);
        }
        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: hovered_any,
            clicked_button: false,
        }
    }

    fn close_modrinth_project(&mut self, key_bindings: &KeyBindings) -> MainMenuResult {
        self.modrinth.close_project();
        self.scroll_offset = self.modrinth.browse_scroll;
        self.glide_reset();
        self.set_screen(Screen::ModrinthBrowse, key_bindings);
        crate::ui::menu::helpers::empty_result()
    }

    fn glide_reset(&mut self) {
        self.glide.clear();
    }
}
