//! Eternal: the player list screen while Tab is held, for a lobby-sized
//! list. Widths use a per-glyph stand-in for the font, so this times the
//! layout, sort and element building, not glyph lookups.

use std::hint::black_box;

use criterion::Criterion;
use eternal_client_core::ui::hud::{CollisionRule, NameTagVisibility, Scoreboard, TeamOptions};
use eternal_game::player::tab_list::{PlayerInfoEntry, TabList};
use eternal_text::text_span::TextSpan;
use pomme_protocol::player_info::Actions;
use uuid::Uuid;

fn fixture(players: usize) -> (TabList, Scoreboard) {
    let mut tab = TabList::new();
    let mut board = Scoreboard::default();
    let colors = [[1.0, 0.33, 0.33, 1.0], [0.33, 1.0, 1.0, 1.0]];
    let entries: Vec<PlayerInfoEntry> = (0..players)
        .map(|i| {
            let name = format!("Player{i:03}");
            if i < 12 {
                board.set_team(
                    format!("team{i}"),
                    vec![],
                    vec![TextSpan::new("[MVP+] ".into(), colors[i % 2])],
                    vec![TextSpan::new(" *".into(), [1.0, 0.67, 0.0, 1.0])],
                    colors[i % 2],
                    None,
                    CollisionRule::Always,
                    NameTagVisibility::Always,
                    TeamOptions::default(),
                    None,
                );
            }
            board.update_team_members(&format!("team{}", i % 12), vec![name.clone()], true);
            PlayerInfoEntry {
                uuid: Uuid::from_u128(i as u128 + 1),
                name,
                textures: Some("skin".into()),
                game_mode: (i % 4) as u8,
                listed: true,
                latency: (i as i32 * 37) % 400,
                display_name: (i % 3 == 0)
                    .then(|| vec![TextSpan::new(format!("Display {i}"), colors[i % 2])]),
                list_order: 0,
                chat_session: None,
            }
        })
        .collect();
    let actions = Actions {
        add_player: true,
        ..Actions::default()
    };
    tab.apply_update(&actions, &entries);
    (tab, board)
}

pub fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("tab_list");
    for players in [80, 200] {
        let (tab, board) = fixture(players);
        let width = |spans: &[TextSpan], scale: f32| -> f32 {
            spans
                .iter()
                .flat_map(|s| s.text.chars())
                .map(|c| 5.0 + (c as u32 % 3) as f32)
                .sum::<f32>()
                * scale
                / 8.0
        };
        group.bench_function(format!("overlay/{players}"), |b| {
            let mut elements = Vec::new();
            b.iter(|| {
                elements.clear();
                eternal_client_core::ui::player_tab::build_player_tab_overlay(
                    &mut elements,
                    854.0,
                    black_box(&tab),
                    &board,
                    true,
                    2.0,
                    &width,
                );
                black_box(&elements);
            })
        });
    }
    group.finish();
}
