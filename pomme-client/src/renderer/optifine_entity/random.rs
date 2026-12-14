//! OptiFine's random entity textures (`optifine/random/entity/**`, and the
//! older `optifine/mob/**`): a texture's numbered alternatives
//! (`pig2.png`, `pig3.png`...) and the `.properties` rules that pick one per
//! entity, from its UUID so a mob keeps its texture.

use super::properties::{Properties, parse_ranges};

/// What the rules can ask about an entity. Taken as it spawns, is renamed or
/// changes one of these, never per frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntityProps {
    pub uuid: uuid::Uuid,
    pub name: Option<String>,
    /// Bare biome id at the spawn position, e.g. `plains`.
    pub biome: Option<String>,
    /// Block y of the spawn position.
    pub y: i32,
    /// Bare profession id and level, e.g. (`farmer`, 2).
    pub profession: Option<(String, u32)>,
    /// Dye colour id (0 white .. 15 black): wool, collar.
    pub color: Option<u8>,
    pub baby: bool,
    pub health: f32,
    pub max_health: f32,
    /// 0..7.
    pub moon_phase: u8,
    /// 0..24000.
    pub day_time: u32,
    pub weather: Weather,
    /// Slime, magma cube or phantom size.
    pub size: Option<u32>,
    /// Bare id of the block under the spawn position.
    pub block: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Weather {
    #[default]
    Clear,
    Rain,
    Thunder,
}

/// OptiFine's dye colour names, by dye id.
pub const COLOR_NAMES: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

#[derive(Debug, Clone)]
enum NameMatch {
    Exact(String),
    Pattern { glob: String, ignore_case: bool },
    Regex(regex::Regex),
}

impl NameMatch {
    fn parse(value: &str) -> Option<Self> {
        if let Some(r) = value.strip_prefix("regex:") {
            return regex::Regex::new(&format!("^(?:{r})$"))
                .ok()
                .map(Self::Regex);
        }
        if let Some(r) = value.strip_prefix("iregex:") {
            return regex::Regex::new(&format!("(?i)^(?:{r})$"))
                .ok()
                .map(Self::Regex);
        }
        if let Some(p) = value.strip_prefix("pattern:") {
            return Some(Self::Pattern {
                glob: p.to_owned(),
                ignore_case: false,
            });
        }
        if let Some(p) = value.strip_prefix("ipattern:") {
            return Some(Self::Pattern {
                glob: p.to_lowercase(),
                ignore_case: true,
            });
        }
        Some(Self::Exact(value.to_owned()))
    }

    fn matches(&self, name: &str) -> bool {
        match self {
            Self::Exact(s) => s == name,
            Self::Regex(r) => r.is_match(name),
            Self::Pattern { glob, ignore_case } => {
                if *ignore_case {
                    glob_match(glob, &name.to_lowercase())
                } else {
                    glob_match(glob, name)
                }
            }
        }
    }
}

/// `*` any run, `?` any one character.
fn glob_match(glob: &str, s: &str) -> bool {
    let g: Vec<char> = glob.chars().collect();
    let t: Vec<char> = s.chars().collect();
    let (mut gi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if gi < g.len() && (g[gi] == '?' || g[gi] == t[ti]) {
            gi += 1;
            ti += 1;
        } else if gi < g.len() && g[gi] == '*' {
            star = Some(gi);
            mark = ti;
            gi += 1;
        } else if let Some(s) = star {
            gi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    g[gi..].iter().all(|&c| c == '*')
}

#[derive(Debug, Clone)]
enum Condition {
    Biomes(Vec<String>, bool),
    Heights(Vec<(i64, i64)>),
    Name(NameMatch),
    Professions(Vec<(String, Vec<(i64, i64)>)>),
    Colors(Vec<u8>),
    Baby(bool),
    Health(Vec<(i64, i64)>, bool),
    MoonPhase(Vec<(i64, i64)>),
    DayTime(Vec<(i64, i64)>),
    Weather(Vec<Weather>),
    Sizes(Vec<(i64, i64)>),
    Blocks(Vec<String>, bool),
}

fn in_ranges(ranges: &[(i64, i64)], v: i64) -> bool {
    ranges.iter().any(|&(lo, hi)| lo <= v && v <= hi)
}

fn bare(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

/// A list value with an optional leading `!` that negates it.
fn negatable(value: &str) -> (&str, bool) {
    match value.trim().strip_prefix('!') {
        Some(rest) => (rest, true),
        None => (value.trim(), false),
    }
}

impl Condition {
    fn matches(&self, e: &EntityProps) -> bool {
        match self {
            Self::Biomes(list, neg) => {
                let hit = e
                    .biome
                    .as_deref()
                    .is_some_and(|b| list.iter().any(|l| l == bare(b)));
                hit != *neg
            }
            Self::Heights(r) => in_ranges(r, i64::from(e.y)),
            Self::Name(m) => e.name.as_deref().is_some_and(|n| m.matches(n)),
            Self::Professions(list) => e.profession.as_ref().is_some_and(|(p, level)| {
                list.iter().any(|(name, levels)| {
                    name == bare(p) && (levels.is_empty() || in_ranges(levels, i64::from(*level)))
                })
            }),
            Self::Colors(c) => e.color.is_some_and(|c2| c.contains(&c2)),
            Self::Baby(b) => e.baby == *b,
            Self::Health(r, percent) => {
                let h = if *percent {
                    if e.max_health > 0.0 {
                        (e.health / e.max_health * 100.0) as i64
                    } else {
                        100
                    }
                } else {
                    e.health as i64
                };
                in_ranges(r, h)
            }
            Self::MoonPhase(r) => in_ranges(r, i64::from(e.moon_phase)),
            Self::DayTime(r) => in_ranges(r, i64::from(e.day_time)),
            Self::Weather(w) => w.contains(&e.weather),
            Self::Sizes(r) => e.size.is_some_and(|s| in_ranges(r, i64::from(s))),
            Self::Blocks(list, neg) => {
                let hit = e.block.as_deref().is_some_and(|b| {
                    let b = bare(b.split('[').next().unwrap_or(b));
                    list.iter().any(|l| l == b)
                });
                hit != *neg
            }
        }
    }
}

/// One numbered rule: its textures (1 is the base texture), their weights,
/// and what an entity must match.
#[derive(Debug, Clone)]
pub struct Rule {
    pub textures: Vec<u32>,
    weights: Vec<u32>,
    conditions: Vec<Condition>,
}

impl Rule {
    fn matches(&self, e: &EntityProps) -> bool {
        self.conditions.iter().all(|c| c.matches(e))
    }

    /// Weighted, else uniform, by the entity's random number.
    fn pick(&self, random: u32) -> u32 {
        if self.textures.is_empty() {
            return 1;
        }
        let total: u64 = self.weights.iter().map(|&w| u64::from(w)).sum();
        if self.weights.len() == self.textures.len() && total > 0 {
            let mut r = u64::from(random) % total;
            for (i, &w) in self.weights.iter().enumerate() {
                if r < u64::from(w) {
                    return self.textures[i];
                }
                r -= u64::from(w);
            }
        }
        self.textures[random as usize % self.textures.len()]
    }
}

/// One texture's random alternatives.
#[derive(Debug, Clone, Default)]
pub struct RandomTexture {
    /// How many textures there are, the base (1) included.
    pub count: u32,
    /// The rules, in their number order; none means uniform over `count`.
    pub rules: Vec<Rule>,
}

/// An entity's random number, from its UUID as OptiFine's
/// `RandomEntity.getId` takes it: the low bits.
pub fn entity_random(uuid: &uuid::Uuid) -> u32 {
    let (_, lo) = uuid.as_u64_pair();
    (lo as i32).unsigned_abs()
}

impl RandomTexture {
    /// The texture number (1 = base) the entity draws with.
    pub fn choose(&self, e: &EntityProps) -> u32 {
        let random = entity_random(&e.uuid);
        let n = if self.rules.is_empty() {
            1 + random % self.count.max(1)
        } else {
            self.rules
                .iter()
                .find(|r| r.matches(e))
                .map_or(1, |r| r.pick(random))
        };
        if (1..=self.count).contains(&n) { n } else { 1 }
    }

    /// The textures the rules name, which must exist; `max_index` is the
    /// highest one any rule names.
    pub fn max_index(&self) -> u32 {
        self.rules
            .iter()
            .flat_map(|r| r.textures.iter().copied())
            .max()
            .unwrap_or(1)
    }

    /// The rules of a `.properties` file. `count` is set by the caller once
    /// it knows which textures exist.
    pub fn parse(props: &Properties) -> Self {
        let mut numbers: Vec<u32> = props
            .iter()
            .filter_map(|(k, _)| {
                let (head, n) = k.rsplit_once('.')?;
                matches!(head, "textures" | "skins")
                    .then(|| n.parse().ok())
                    .flatten()
            })
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        let rules = numbers
            .into_iter()
            .filter_map(|n| parse_rule(props, n))
            .collect();
        Self { count: 0, rules }
    }
}

fn parse_rule(p: &Properties, n: u32) -> Option<Rule> {
    let get = |key: &str| p.get(&format!("{key}.{n}"));
    let textures: Vec<u32> = parse_ranges(get("textures").or_else(|| get("skins"))?)
        .into_iter()
        .flat_map(|(lo, hi)| {
            let hi = hi.min(lo.saturating_add(255));
            (lo.max(1)..=hi).map(|i| i as u32)
        })
        .collect();
    if textures.is_empty() {
        return None;
    }
    let weights = get("weights")
        .map(|w| {
            w.split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    let mut conditions = Vec::new();
    let list = |v: &str| -> Vec<String> {
        v.split_whitespace()
            .map(|s| bare(&s.to_lowercase()).to_owned())
            .collect()
    };
    if let Some(v) = get("biomes") {
        let (v, neg) = negatable(v);
        conditions.push(Condition::Biomes(list(v), neg));
    }
    if let Some(v) = get("heights") {
        conditions.push(Condition::Heights(parse_ranges(v)));
    } else {
        let lo = get("minHeight").and_then(|v| v.trim().parse().ok());
        let hi = get("maxHeight").and_then(|v| v.trim().parse().ok());
        if lo.is_some() || hi.is_some() {
            conditions.push(Condition::Heights(vec![(
                lo.unwrap_or(i64::MIN),
                hi.unwrap_or(i64::MAX),
            )]));
        }
    }
    if let Some(m) = get("name").and_then(NameMatch::parse) {
        conditions.push(Condition::Name(m));
    }
    if let Some(v) = get("professions") {
        let list = v
            .split_whitespace()
            .map(|item| match item.split_once(':') {
                // `minecraft:farmer:1-2` and `farmer:1-2`.
                Some(("minecraft", rest)) => match rest.split_once(':') {
                    Some((p, levels)) => (p.to_owned(), parse_ranges(levels)),
                    None => (rest.to_owned(), Vec::new()),
                },
                Some((p, levels)) => (p.to_owned(), parse_ranges(levels)),
                None => (item.to_owned(), Vec::new()),
            })
            .collect();
        conditions.push(Condition::Professions(list));
    }
    if let Some(v) = get("colors").or_else(|| get("collarColors")) {
        let colors = v
            .split_whitespace()
            .filter_map(|c| {
                let c = if c == "silver" { "light_gray" } else { c };
                COLOR_NAMES.iter().position(|&n| n == c).map(|i| i as u8)
            })
            .collect();
        conditions.push(Condition::Colors(colors));
    }
    if let Some(v) = get("baby") {
        conditions.push(Condition::Baby(v.trim() == "true"));
    }
    if let Some(v) = get("health") {
        let percent = v.contains('%');
        conditions.push(Condition::Health(
            parse_ranges(&v.replace('%', "")),
            percent,
        ));
    }
    if let Some(v) = get("moonPhase") {
        conditions.push(Condition::MoonPhase(parse_ranges(v)));
    }
    if let Some(v) = get("dayTime") {
        conditions.push(Condition::DayTime(parse_ranges(v)));
    }
    if let Some(v) = get("weather") {
        let w = v
            .split_whitespace()
            .filter_map(|w| match w {
                "clear" => Some(Weather::Clear),
                "rain" => Some(Weather::Rain),
                "thunder" => Some(Weather::Thunder),
                _ => None,
            })
            .collect();
        conditions.push(Condition::Weather(w));
    }
    if let Some(v) = get("sizes") {
        conditions.push(Condition::Sizes(parse_ranges(v)));
    }
    if let Some(v) = get("blocks") {
        let (v, neg) = negatable(v);
        conditions.push(Condition::Blocks(list(v), neg));
    }
    Some(Rule {
        textures,
        weights,
        conditions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str, count: u32) -> RandomTexture {
        RandomTexture {
            count,
            ..RandomTexture::parse(&Properties::parse(text))
        }
    }

    fn entity(lo: u64) -> EntityProps {
        EntityProps {
            uuid: uuid::Uuid::from_u64_pair(0x1234, lo),
            health: 20.0,
            max_health: 20.0,
            ..Default::default()
        }
    }

    #[test]
    fn first_matching_rule_wins() {
        let r = rules(
            "textures.1=3\nname.1=Bob\n\
             textures.2=2\nbiomes.2=desert minecraft:badlands\n\
             textures.3=1\n",
            3,
        );
        let mut e = entity(7);
        assert_eq!(r.choose(&e), 1);
        e.biome = Some("minecraft:badlands".into());
        assert_eq!(r.choose(&e), 2);
        e.name = Some("Bob".into());
        assert_eq!(r.choose(&e), 3);
    }

    #[test]
    fn name_patterns_and_regexes() {
        let r = rules(
            "textures.1=2\nname.1=regex:Dinner(bone)?\ntextures.2=3\nname.2=ipattern:*GRUMM?\n",
            3,
        );
        let named = |n: &str| EntityProps {
            name: Some(n.into()),
            ..entity(1)
        };
        assert_eq!(r.choose(&named("Dinnerbone")), 2);
        assert_eq!(r.choose(&named("Dinner")), 2);
        assert_eq!(r.choose(&named("xDinner")), 1);
        assert_eq!(r.choose(&named("old grumms")), 3);
        assert_eq!(r.choose(&named("grumm")), 1);
    }

    #[test]
    fn conditions_on_heights_professions_colors_health_and_more() {
        let r = rules(
            "textures.1=2\nheights.1=100-\n\
             textures.2=3\nprofessions.2=librarian:2-3 farmer\n\
             textures.3=4\ncolors.3=red silver\n\
             textures.4=5\nhealth.4=0-50%\n\
             textures.5=6\nbaby.5=true\nweather.5=rain thunder\n\
             textures.6=7\nsizes.6=3-\nmoonPhase.6=0\ndayTime.6=13000-23000\n\
             textures.7=8\nblocks.7=sand\n",
            8,
        );
        let base = entity(3);
        assert_eq!(r.choose(&base), 1);
        assert_eq!(
            r.choose(&EntityProps {
                y: 120,
                ..base.clone()
            }),
            2
        );
        let lib = |level| EntityProps {
            profession: Some(("minecraft:librarian".into(), level)),
            ..base.clone()
        };
        assert_eq!(r.choose(&lib(2)), 3);
        assert_eq!(r.choose(&lib(5)), 1);
        let farmer = EntityProps {
            profession: Some(("farmer".into(), 5)),
            ..base.clone()
        };
        assert_eq!(r.choose(&farmer), 3);
        assert_eq!(
            r.choose(&EntityProps {
                color: Some(8),
                ..base.clone()
            }),
            4
        );
        assert_eq!(
            r.choose(&EntityProps {
                health: 5.0,
                ..base.clone()
            }),
            5
        );
        let rainy_baby = EntityProps {
            baby: true,
            weather: Weather::Rain,
            ..base.clone()
        };
        assert_eq!(r.choose(&rainy_baby), 6);
        assert_eq!(
            r.choose(&EntityProps {
                baby: true,
                ..base.clone()
            }),
            1
        );
        let night_slime = EntityProps {
            size: Some(4),
            day_time: 18000,
            ..base.clone()
        };
        assert_eq!(r.choose(&night_slime), 7);
        let on_sand = EntityProps {
            block: Some("minecraft:sand".into()),
            ..base.clone()
        };
        assert_eq!(r.choose(&on_sand), 8);
    }

    #[test]
    fn weighted_choice_follows_the_weights_and_is_stable() {
        let r = rules("textures.1=1 2 3\nweights.1=1 0 3\n", 3);
        let mut counts = [0u32; 4];
        for lo in 0..4000u64 {
            let e = entity(lo.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let a = r.choose(&e);
            assert_eq!(
                a,
                r.choose(&e),
                "the same entity always gets the same texture"
            );
            counts[a as usize] += 1;
        }
        assert_eq!(counts[2], 0, "weight 0 never picks");
        let ratio = f64::from(counts[3]) / f64::from(counts[1]);
        assert!((2.4..3.6).contains(&ratio), "{counts:?}");
    }

    #[test]
    fn without_rules_every_texture_is_uniform() {
        let r = RandomTexture {
            count: 4,
            rules: Vec::new(),
        };
        let mut seen = [false; 5];
        for lo in 0..64u64 {
            seen[r.choose(&entity(lo)) as usize] = true;
        }
        assert_eq!(seen, [false, true, true, true, true]);
    }

    #[test]
    fn a_rule_naming_a_missing_texture_falls_back_to_the_base() {
        let r = rules("textures.1=9\n", 3);
        assert_eq!(r.choose(&entity(1)), 1);
        assert_eq!(r.max_index(), 9);
    }

    #[test]
    fn negated_biomes() {
        let r = rules("textures.1=2\nbiomes.1=!plains\n", 2);
        let in_biome = |b: &str| EntityProps {
            biome: Some(b.into()),
            ..entity(1)
        };
        assert_eq!(r.choose(&in_biome("plains")), 1);
        assert_eq!(r.choose(&in_biome("desert")), 2);
    }
}
