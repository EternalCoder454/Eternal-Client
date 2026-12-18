//! The scoreboard: objectives, scores, teams and the sidebar's rows (vanilla
//! `Scoreboard`, `PlayerTeam`) (Eternal: from the HUD, 2026-12-15 crate
//! split).

use std::collections::{HashMap, HashSet};

use eternal_text::text_span::TextSpan;

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// `0xRRGGBB` as an opaque color.
const fn rgb(hex: u32) -> [f32; 4] {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        1.0,
    ]
}

type ScoreKey = (String, String);

/// Vanilla `NumberFormat`: how a score's value renders in the sidebar.
/// Styled keeps only the resolved color; a per-score format overrides the
/// objective's, and no format at all means the styled-red default.
#[derive(Clone)]
pub enum ScoreNumberFormat {
    Blank,
    Styled([f32; 4]),
    Fixed(Vec<TextSpan>),
}

/// Vanilla `Team.CollisionRule`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollisionRule {
    #[default]
    Always,
    Never,
    PushOtherTeams,
    PushOwnTeam,
}

/// Vanilla `Team.Visibility`, a team's `nameTagVisibility`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NameTagVisibility {
    #[default]
    Always,
    Never,
    HideForOtherTeams,
    HideForOwnTeam,
}

struct ScoreEntry {
    score: i32,
    display: Option<Vec<TextSpan>>,
    number_format: Option<ScoreNumberFormat>,
}

struct Objective {
    display: Vec<TextSpan>,
    number_format: Option<ScoreNumberFormat>,
}

/// A sidebar row: the name, then its number text.
pub type SidebarRow = (Vec<TextSpan>, Vec<TextSpan>);

#[derive(Default)]
pub struct Scoreboard {
    sidebar: Option<String>,
    objectives: HashMap<String, Objective>,
    scores: HashMap<ScoreKey, ScoreEntry>,
    teams: HashMap<String, ScoreboardTeam>,
    /// Eternal: each member's team, kept with the rosters, so a lookup per
    /// name tag, push or sidebar row isn't a scan of every team.
    member_team: HashMap<String, String>,
    /// Eternal: [`Self::sidebar`]'s rows as of the last change. The HUD
    /// draws them every frame, and working them out scans every score of
    /// every objective, sorts and formats; they change only with a packet,
    /// and every method taking `&mut self` empties this.
    sidebar_rows: std::sync::OnceLock<Option<Vec<SidebarRow>>>,
}

pub struct ScoreboardTeam {
    pub display_name: Vec<TextSpan>,
    prefix: Vec<TextSpan>,
    suffix: Vec<TextSpan>,
    color: [f32; 4],
    /// None for RESET / non-color formatting (no icon fill in the spectator
    /// menu), like vanilla's `PlayerTeam.getColor()` Optional.
    pub fill_color: Option<u32>,
    collision_rule: CollisionRule,
    name_tag_visibility: NameTagVisibility,
    options: TeamOptions,
    pub members: HashSet<String>,
}

/// `PlayerTeam.unpackOptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TeamOptions {
    pub friendly_fire: bool,
    pub see_friendly_invisibles: bool,
}

impl TeamOptions {
    pub fn unpack(options: u8) -> Self {
        Self {
            friendly_fire: options & 1 != 0,
            see_friendly_invisibles: options & 2 != 0,
        }
    }
}

impl Scoreboard {
    pub fn clear(&mut self) {
        self.changed();
        self.sidebar = None;
        self.objectives.clear();
        self.scores.clear();
        self.teams.clear();
        self.member_team.clear();
    }

    pub fn set_objective(
        &mut self,
        name: String,
        display: Option<Vec<TextSpan>>,
        number_format: Option<ScoreNumberFormat>,
    ) {
        self.changed();
        if let Some(display) = display {
            self.objectives.insert(
                name,
                Objective {
                    display,
                    number_format,
                },
            );
        } else {
            self.objectives.remove(&name);
            self.scores.retain(|(objective, _), _| objective != &name);
            if self.sidebar.as_deref() == Some(&name) {
                self.sidebar = None;
            }
        }
    }

    pub fn set_display(&mut self, name: Option<String>) {
        self.changed();
        // Vanilla resolves the objective at packet time; an unknown name
        // leaves the slot empty even if the objective arrives later.
        self.sidebar = name.filter(|name| self.objectives.contains_key(name));
    }

    pub fn set_score(
        &mut self,
        owner: String,
        objective: String,
        score: i32,
        display: Option<Vec<TextSpan>>,
        number_format: Option<ScoreNumberFormat>,
    ) {
        self.changed();
        // Vanilla drops scores for objectives it doesn't know.
        if !self.objectives.contains_key(&objective) {
            return;
        }
        self.scores.insert(
            (objective, owner),
            ScoreEntry {
                score,
                display,
                number_format,
            },
        );
    }

    pub fn reset_score(&mut self, owner: &str, objective: Option<&str>) {
        self.changed();
        self.scores.retain(|(entry_objective, entry_owner), _| {
            entry_owner != owner || objective.is_some_and(|objective| entry_objective != objective)
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_team(
        &mut self,
        name: String,
        display_name: Vec<TextSpan>,
        prefix: Vec<TextSpan>,
        suffix: Vec<TextSpan>,
        color: [f32; 4],
        fill_color: Option<u32>,
        collision_rule: CollisionRule,
        name_tag_visibility: NameTagVisibility,
        options: TeamOptions,
        members: Option<Vec<String>>,
    ) {
        self.changed();
        // Vanilla ignores a parameter change for a team it doesn't know;
        // only method ADD creates one.
        if members.is_none() && !self.teams.contains_key(&name) {
            return;
        }
        if let Some(members) = &members {
            self.strip_members(members);
        }
        if let Some(members) = &members {
            for member in members {
                self.member_team.insert(member.clone(), name.clone());
            }
        }
        let team = self.teams.entry(name).or_insert_with(|| ScoreboardTeam {
            display_name: Vec::new(),
            prefix: Vec::new(),
            suffix: Vec::new(),
            color,
            fill_color: None,
            collision_rule,
            name_tag_visibility,
            options,
            members: HashSet::new(),
        });
        team.display_name = display_name;
        team.prefix = prefix;
        team.suffix = suffix;
        team.color = color;
        team.fill_color = fill_color;
        team.collision_rule = collision_rule;
        team.name_tag_visibility = name_tag_visibility;
        team.options = options;
        // ADD unions its player list onto an existing team, like vanilla's
        // addPlayerTeam + per-player addPlayerToTeam.
        if let Some(members) = members {
            team.members.extend(members);
        }
    }

    pub fn update_team_members(&mut self, name: &str, members: Vec<String>, join: bool) {
        self.changed();
        // Vanilla ignores joins/leaves for unknown teams without touching
        // other teams' rosters.
        if !self.teams.contains_key(name) {
            return;
        }
        if join {
            self.strip_members(&members);
        }
        if let Some(team) = self.teams.get_mut(name) {
            for member in members {
                if join {
                    self.member_team.insert(member.clone(), name.to_owned());
                    team.members.insert(member);
                } else if team.members.remove(&member) {
                    self.member_team.remove(&member);
                }
            }
        }
    }

    pub fn remove_team(&mut self, name: &str) {
        self.changed();
        if let Some(team) = self.teams.remove(name) {
            for member in &team.members {
                self.member_team.remove(member);
            }
        }
    }

    /// Eternal: drops the kept sidebar rows; the rows read the objectives,
    /// scores and teams (prefix, suffix and colour), so any change may
    /// alter them.
    fn changed(&mut self) {
        self.sidebar_rows = std::sync::OnceLock::new();
    }

    pub fn teams(&self) -> impl Iterator<Item = (&String, &ScoreboardTeam)> {
        self.teams.iter()
    }

    /// Team membership is exclusive: joining players leave their old team.
    fn strip_members(&mut self, members: &[String]) {
        for team in self.teams.values_mut() {
            team.members.retain(|member| !members.contains(member));
        }
    }

    pub fn player_name(&self, name: &str, display: Option<&[TextSpan]>) -> Vec<TextSpan> {
        display
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.line(name, None))
    }

    fn team_of(&self, member: &str) -> Option<(&str, &ScoreboardTeam)> {
        let name = self.member_team.get(member)?;
        self.teams
            .get_key_value(name)
            .map(|(name, team)| (name.as_str(), team))
    }

    pub fn team_name(&self, member: &str) -> &str {
        self.team_of(member).map_or("", |(name, _)| name)
    }

    /// Vanilla `EntitySelector.pushableBy(pusher)` tested against `target`,
    /// both by scoreboard name. A team is only allied to itself.
    pub fn pushable_by(&self, pusher: &str, target: &str) -> bool {
        let (own, their) = (self.team_of(pusher), self.team_of(target));
        let rule = |team: Option<(&str, &ScoreboardTeam)>| {
            team.map_or(CollisionRule::Always, |(_, team)| team.collision_rule)
        };
        let (own_rule, their_rule) = (rule(own), rule(their));
        if own_rule == CollisionRule::Never || their_rule == CollisionRule::Never {
            return false;
        }
        let same_team = own.is_some_and(|(own, _)| their.is_some_and(|(their, _)| own == their));
        if (own_rule == CollisionRule::PushOwnTeam || their_rule == CollisionRule::PushOwnTeam)
            && same_team
        {
            return false;
        }
        own_rule != CollisionRule::PushOtherTeams && their_rule != CollisionRule::PushOtherTeams
            || same_team
    }

    /// Vanilla `TeamColor`: a real team chat color if the member belongs to a
    /// team whose formatting carries one, otherwise no owner-derived color.
    /// `Entity.isInvisibleTo`'s team rule: `viewer` sees an invisible
    /// `target` on its own team when the team allows it.
    /// `Entity.doTeamsAllowDamage`: `attacker` may hurt `target` unless they
    /// share a team that has friendly fire off.
    pub fn teams_allow_damage(&self, attacker: &str, target: &str) -> bool {
        match self.team_of(attacker) {
            Some((_, team)) if team.members.contains(target) => team.options.friendly_fire,
            _ => true,
        }
    }

    pub fn sees_friendly_invisible(&self, viewer: &str, target: &str) -> bool {
        self.team_of(target).is_some_and(|(_, team)| {
            team.options.see_friendly_invisibles && team.members.contains(viewer)
        })
    }

    /// Eternal: whether [`Self::sees_friendly_invisible`] can hold for
    /// `viewer` and anyone: `viewer` is on a team that sees its invisible
    /// members (a name is on one roster at most). When not, a frame needn't
    /// name each invisible entity to ask.
    pub fn sees_any_friendly_invisible(&self, viewer: &str) -> bool {
        self.team_of(viewer)
            .is_some_and(|(_, team)| team.options.see_friendly_invisibles)
    }

    /// `LivingEntityRenderer.shouldShowName`'s team rule for `target`'s name
    /// tag as `viewer` sees it, `visible` being whether `viewer` can see
    /// `target` at all; `None` when `target` is on no team.
    pub fn name_tag_shown(&self, viewer: &str, target: &str, visible: bool) -> Option<bool> {
        let (team_name, team) = self.team_of(target)?;
        let allied = self.team_of(viewer).map(|(own, _)| own == team_name);
        Some(match team.name_tag_visibility {
            NameTagVisibility::Always => visible,
            NameTagVisibility::Never => false,
            NameTagVisibility::HideForOtherTeams => match allied {
                None => visible,
                Some(allied) => allied && (team.options.see_friendly_invisibles || visible),
            },
            NameTagVisibility::HideForOwnTeam => match allied {
                None => visible,
                Some(allied) => !allied && visible,
            },
        })
    }

    pub fn member_team_color(&self, member: &str) -> Option<u32> {
        self.team_of(member)?.1.fill_color
    }

    /// `PlayerTeam.formatNameForTeam`: `owner`'s name, or `display` in its
    /// place, in its team's prefix, colour and suffix.
    pub fn line(&self, owner: &str, display: Option<&[TextSpan]>) -> Vec<TextSpan> {
        let team = self.team_of(owner).map(|(_, team)| team);
        let mut line = team.map_or_else(Vec::new, |team| team.prefix.clone());
        line.extend(display.map_or_else(
            || {
                vec![TextSpan::new(
                    owner.into(),
                    team.map_or(WHITE, |team| team.color),
                )]
            },
            |display| {
                let mut display = display.to_owned();
                // Vanilla's team color is the root style over the display
                // component too; spans were formatted with a white base, so
                // recolor the base-white ones (an explicitly white-styled
                // span is indistinguishable and rare).
                if let Some(team) = team {
                    for span in &mut display {
                        if span.color == WHITE {
                            span.color = team.color;
                        }
                    }
                }
                display
            },
        ));
        if let Some(team) = team {
            line.extend(team.suffix.clone());
        }
        line
    }

    /// The sidebar objective's title and its rows: sorted by score descending
    /// then owner case-insensitive, `#`-prefixed owners hidden, at most 15,
    /// each number format falling back to the objective's and then to
    /// styled red.
    pub fn sidebar(&self) -> Option<(&[TextSpan], Vec<SidebarRow>)> {
        let (title, rows) = self.sidebar_rows()?;
        Some((title, rows.to_vec()))
    }

    /// [`Self::sidebar`] without copying the rows: worked out once per
    /// change and kept (Eternal).
    pub fn sidebar_rows(&self) -> Option<(&[TextSpan], &[SidebarRow])> {
        let rows = self
            .sidebar_rows
            .get_or_init(|| self.compute_sidebar_rows())
            .as_deref()?;
        let title = &self.objectives.get(self.sidebar.as_ref()?)?.display;
        Some((title, rows))
    }

    fn compute_sidebar_rows(&self) -> Option<Vec<SidebarRow>> {
        let objective = self.sidebar.as_ref()?;
        let obj = self.objectives.get(objective)?;
        let mut entries: Vec<_> = self
            .scores
            .iter()
            .filter(|((entry_objective, owner), _)| {
                entry_objective == objective && !owner.starts_with('#')
            })
            .collect();
        // Eternal: each owner lowercased once, not twice per comparison.
        entries.sort_by_cached_key(|((_, owner), entry)| {
            (std::cmp::Reverse(entry.score), owner.to_lowercase())
        });
        entries.truncate(15);
        let rows = entries
            .iter()
            .map(|((_, owner), entry)| {
                let name = self.line(owner, entry.display.as_deref());
                let number = match entry
                    .number_format
                    .as_ref()
                    .or(obj.number_format.as_ref())
                    .cloned()
                    .unwrap_or(ScoreNumberFormat::Styled(rgb(0xff5555)))
                {
                    ScoreNumberFormat::Blank => Vec::new(),
                    ScoreNumberFormat::Styled(color) => {
                        vec![TextSpan::new(entry.score.to_string(), color)]
                    }
                    ScoreNumberFormat::Fixed(spans) => spans,
                };
                (name, number)
            })
            .collect();
        Some(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_team(scoreboard: &mut Scoreboard, name: &str, rule: CollisionRule, members: &[&str]) {
        scoreboard.set_team(
            name.into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            None,
            rule,
            NameTagVisibility::Always,
            TeamOptions {
                see_friendly_invisibles: true,
                ..Default::default()
            },
            Some(members.iter().map(|m| (*m).into()).collect()),
        );
    }

    /// `Entity.doTeamsAllowDamage`: teammates are spared unless friendly
    /// fire is on; anyone else may be hurt.
    #[test]
    fn teammates_are_spared_without_friendly_fire() {
        let mut scoreboard = Scoreboard::default();
        add_team(&mut scoreboard, "red", CollisionRule::Always, &["a", "b"]);
        assert!(!scoreboard.teams_allow_damage("a", "b"));
        assert!(scoreboard.teams_allow_damage("a", "c"));
        assert!(scoreboard.teams_allow_damage("c", "a"));
        scoreboard.set_team(
            "red".into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            None,
            CollisionRule::Always,
            NameTagVisibility::Always,
            TeamOptions::unpack(1),
            None,
        );
        assert!(scoreboard.teams_allow_damage("a", "b"));
    }

    #[test]
    fn pushable_by_follows_team_collision_rules() {
        let pushable = |own: CollisionRule, their: CollisionRule, same_team: bool| {
            let mut scoreboard = Scoreboard::default();
            if same_team {
                add_team(&mut scoreboard, "a", own, &["pusher", "target"]);
            } else {
                add_team(&mut scoreboard, "a", own, &["pusher"]);
                add_team(&mut scoreboard, "b", their, &["target"]);
            }
            scoreboard.pushable_by("pusher", "target")
        };
        use CollisionRule::*;

        assert!(Scoreboard::default().pushable_by("pusher", "target"));
        assert!(pushable(Always, Always, false));
        assert!(!pushable(Never, Always, false));
        assert!(!pushable(Always, Never, false));
        assert!(!pushable(Never, Never, true));
        assert!(pushable(PushOwnTeam, Always, false));
        assert!(!pushable(PushOwnTeam, PushOwnTeam, true));
        assert!(!pushable(PushOtherTeams, Always, false));
        assert!(!pushable(Always, PushOtherTeams, false));
        assert!(pushable(PushOtherTeams, PushOtherTeams, true));

        // A teamless target is never an ally, so PUSH_OTHER_TEAMS still blocks.
        let mut scoreboard = Scoreboard::default();
        add_team(&mut scoreboard, "a", PushOtherTeams, &["pusher"]);
        assert!(!scoreboard.pushable_by("pusher", "target"));
    }

    #[test]
    fn teammates_see_friendly_invisibles_when_the_team_allows() {
        let mut scoreboard = Scoreboard::default();
        add_team(
            &mut scoreboard,
            "a",
            CollisionRule::Always,
            &["viewer", "mate"],
        );
        add_team(&mut scoreboard, "b", CollisionRule::Always, &["stranger"]);
        assert!(scoreboard.sees_friendly_invisible("viewer", "mate"));
        assert!(!scoreboard.sees_friendly_invisible("viewer", "stranger"));
        assert!(!scoreboard.sees_friendly_invisible("loner", "mate"));
        assert!(scoreboard.sees_any_friendly_invisible("viewer"));
        assert!(!scoreboard.sees_any_friendly_invisible("loner"));

        scoreboard.set_team(
            "a".into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            None,
            CollisionRule::Always,
            NameTagVisibility::Always,
            TeamOptions {
                see_friendly_invisibles: false,
                ..Default::default()
            },
            None,
        );
        assert!(!scoreboard.sees_friendly_invisible("viewer", "mate"));
        assert!(!scoreboard.sees_any_friendly_invisible("viewer"));
    }

    #[test]
    fn a_teams_name_tag_visibility_decides_who_sees_its_names() {
        let shown = |visibility, viewer_team: Option<&str>, visible| {
            let mut scoreboard = Scoreboard::default();
            add_team(&mut scoreboard, "a", CollisionRule::Always, &["target"]);
            scoreboard.teams.get_mut("a").unwrap().name_tag_visibility = visibility;
            match viewer_team {
                Some("a") => {
                    scoreboard.update_team_members("a", vec!["viewer".into()], true);
                    true
                }
                Some(team) => {
                    add_team(&mut scoreboard, team, CollisionRule::Always, &["viewer"]);
                    true
                }
                None => true,
            };
            scoreboard.name_tag_shown("viewer", "target", visible)
        };
        use NameTagVisibility::*;

        assert_eq!(
            Scoreboard::default().name_tag_shown("viewer", "target", true),
            None
        );
        assert_eq!(shown(Always, Some("b"), true), Some(true));
        assert_eq!(shown(Always, None, false), Some(false));
        assert_eq!(shown(Never, Some("a"), true), Some(false));
        assert_eq!(shown(HideForOtherTeams, Some("b"), true), Some(false));
        assert_eq!(shown(HideForOtherTeams, None, true), Some(true));
        // The team sees its own invisible members' names.
        assert_eq!(shown(HideForOtherTeams, Some("a"), false), Some(true));
        assert_eq!(shown(HideForOwnTeam, Some("a"), true), Some(false));
        assert_eq!(shown(HideForOwnTeam, Some("b"), true), Some(true));
    }

    fn add_colored_team(scoreboard: &mut Scoreboard, name: &str, fill: Option<u32>) {
        scoreboard.set_team(
            name.into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            WHITE,
            fill,
            CollisionRule::Always,
            NameTagVisibility::Always,
            TeamOptions {
                see_friendly_invisibles: true,
                ..Default::default()
            },
            Some(vec!["Player".into()]),
        );
    }

    #[test]
    fn member_team_color_matches_scoreboard_team_chat_color() {
        let mut scoreboard = Scoreboard::default();
        add_colored_team(&mut scoreboard, "red", Some(0xAA0000));
        assert_eq!(scoreboard.member_team_color("Player"), Some(0xAA0000));
        assert_eq!(scoreboard.member_team_color("Other"), None);
    }

    #[test]
    fn member_team_color_is_none_for_reset_or_non_color_formatting() {
        let mut scoreboard = Scoreboard::default();
        add_colored_team(&mut scoreboard, "reset", None);
        assert_eq!(scoreboard.member_team_color("Player"), None);
    }

    /// Eternal: the member index follows moves between teams, and a leave
    /// sent for the wrong team changes nothing, as vanilla's rosters do.
    #[test]
    fn the_member_index_follows_the_rosters() {
        let mut scoreboard = Scoreboard::default();
        add_team(&mut scoreboard, "a", CollisionRule::Always, &["p"]);
        add_team(&mut scoreboard, "b", CollisionRule::Always, &[]);
        assert_eq!(scoreboard.team_name("p"), "a");

        scoreboard.update_team_members("b", vec!["p".into()], true);
        assert_eq!(scoreboard.team_name("p"), "b");
        assert!(!scoreboard.teams["a"].members.contains("p"));

        scoreboard.update_team_members("a", vec!["p".into()], false);
        assert_eq!(scoreboard.team_name("p"), "b");

        add_team(&mut scoreboard, "a", CollisionRule::Always, &["p"]);
        assert_eq!(scoreboard.team_name("p"), "a");
        scoreboard.remove_team("b");
        assert_eq!(scoreboard.team_name("p"), "a");
        scoreboard.clear();
        assert_eq!(scoreboard.team_name("p"), "");
    }

    #[test]
    fn member_team_color_tracks_membership_and_team_lifecycle() {
        let mut scoreboard = Scoreboard::default();
        add_colored_team(&mut scoreboard, "red", Some(0xFF5555));
        assert_eq!(scoreboard.member_team_color("Player"), Some(0xFF5555));

        scoreboard.update_team_members("red", vec!["Player".into()], false);
        assert_eq!(scoreboard.member_team_color("Player"), None);

        scoreboard.update_team_members("red", vec!["Player".into()], true);
        assert_eq!(scoreboard.member_team_color("Player"), Some(0xFF5555));

        scoreboard.remove_team("red");
        assert_eq!(scoreboard.member_team_color("Player"), None);
    }

    /// Eternal: the kept sidebar rows follow every change, a team's
    /// colour among them.
    #[test]
    fn kept_sidebar_rows_follow_changes() {
        let mut scoreboard = Scoreboard::default();
        assert!(scoreboard.sidebar_rows().is_none());
        scoreboard.set_objective("obj".into(), Some(Vec::new()), None);
        scoreboard.set_display(Some("obj".into()));
        scoreboard.set_score("a".into(), "obj".into(), 1, None, None);
        let names = |scoreboard: &Scoreboard| -> Vec<String> {
            let (_, rows) = scoreboard.sidebar_rows().unwrap();
            rows.iter()
                .map(|(name, number)| format!("{}={}", name[0].text, number[0].text))
                .collect()
        };
        assert_eq!(names(&scoreboard), ["a=1"]);
        scoreboard.set_score("b".into(), "obj".into(), 5, None, None);
        assert_eq!(names(&scoreboard), ["b=5", "a=1"]);
        scoreboard.reset_score("b", None);
        assert_eq!(names(&scoreboard), ["a=1"]);
        add_team(&mut scoreboard, "t", CollisionRule::Always, &["a"]);
        scoreboard.set_team(
            "t".into(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            rgb(0x55ff55),
            None,
            CollisionRule::Always,
            NameTagVisibility::Always,
            TeamOptions::default(),
            None,
        );
        let (_, rows) = scoreboard.sidebar_rows().unwrap();
        assert_eq!(rows[0].0[0].color, rgb(0x55ff55));
        scoreboard.set_display(None);
        assert!(scoreboard.sidebar_rows().is_none());
    }
}
