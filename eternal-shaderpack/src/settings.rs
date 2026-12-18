//! Eternal: a pack's settings screen, as OptiFine and Iris show it. The
//! options come from the pack's GLSL ([`options::discover_detailed`]), their
//! layout from `shaders.properties` (`screen`, `screen.<name>`,
//! `screen.columns`, `sliders`, `profile.<name>`), their names and tooltips
//! from `lang/en_US.lang`, and the player's values live in
//! `shaderpacks/<pack>.txt`, OptiFine's format, so settings carry between
//! clients. Our own code, written from OptiFine's `shaders.txt`.
//! GPL-3.0-or-later.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::options::{self, Found};
use super::preprocess::{self, OptionValue, Overrides};
use super::properties;
use super::source::{PackSource, SourceError};

/// What one cell of a settings page holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// An option, by name.
    Option(String),
    /// A link to the page `screen.<name>`.
    Page(String),
    /// A blank cell, `<empty>`.
    Empty,
    /// The profile chooser, `<profile>`.
    Profile,
}

/// A page's cells and how many sit in a row.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub columns: usize,
}

/// A named bundle of option values.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    /// Raw `NAME=value`, `NAME` and `!NAME` words, and `profile.<other>`
    /// words that include another profile.
    words: Vec<String>,
}

/// A pack's options and their layout.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub options: BTreeMap<String, Found>,
    /// Pages by name; `""` is the main one.
    pages: BTreeMap<String, Vec<Token>>,
    columns: BTreeMap<String, usize>,
    sliders: BTreeSet<String>,
    pub profiles: Vec<Profile>,
    lang: BTreeMap<String, String>,
}

/// A layout word before `*` is resolved.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Entry(Entry),
    /// `*`: every option no page lists.
    Rest,
}

impl Settings {
    /// The pack at `path`'s settings, and the values saved beside it.
    pub fn load(path: &Path) -> Result<(Self, Overrides), SourceError> {
        let source = PackSource::open(path)?;
        let overrides = read_overrides(&overrides_path(path));
        Ok((Self::from_source(&source, &overrides), overrides))
    }

    /// The settings of `source`, its `shaders.properties` read with
    /// `overrides` applied.
    pub fn from_source(source: &PackSource, overrides: &Overrides) -> Self {
        let options = options::discover_detailed(source);
        let defaults: BTreeMap<String, OptionValue> = options
            .iter()
            .filter(|(_, found)| !found.is_const)
            .map(|(name, found)| (name.clone(), found.default.clone()))
            .collect();
        let mut macros = options::macros(&defaults, overrides);
        macros.extend(preprocess::standard_macros());
        let props = source
            .read("shaders.properties")
            .map(|text| properties::parse_ordered(&properties::preprocess_raw(&text, &macros)))
            .unwrap_or_default();
        let lang = ["lang/en_US.lang", "lang/en_us.lang"]
            .iter()
            .find_map(|file| source.read(file))
            .map(|text| parse_lang(&text))
            .unwrap_or_default();
        Self::from_parts(options, &props, lang)
    }

    fn from_parts(
        options: BTreeMap<String, Found>,
        props: &[(String, String)],
        lang: BTreeMap<String, String>,
    ) -> Self {
        let mut settings = Self {
            options,
            lang,
            ..Self::default()
        };
        for (key, value) in props {
            if key == "screen" {
                settings.pages.insert(String::new(), tokens(value));
            } else if key == "screen.columns" {
                if let Ok(n) = value.trim().parse() {
                    settings.columns.insert(String::new(), n);
                }
            } else if key == "sliders" {
                settings
                    .sliders
                    .extend(value.split_whitespace().map(str::to_owned));
            } else if let Some(rest) = key.strip_prefix("screen.") {
                match rest.strip_suffix(".columns") {
                    Some(name) => {
                        if let Ok(n) = value.trim().parse() {
                            settings.columns.insert(name.to_owned(), n);
                        }
                    }
                    None => {
                        settings.pages.insert(rest.to_owned(), tokens(value));
                    }
                }
            } else if let Some(name) = key.strip_prefix("profile.") {
                settings.profiles.push(Profile {
                    name: name.to_owned(),
                    words: value.split_whitespace().map(str::to_owned).collect(),
                });
            }
        }
        settings
    }

    /// Whether page `name` exists (`""` always does).
    pub fn has_page(&self, name: &str) -> bool {
        name.is_empty() || self.pages.contains_key(name)
    }

    /// Page `name`'s cells. The main page lists every option when the pack
    /// gives no `screen`; `*` stands for the options no page lists.
    pub fn page(&self, name: &str) -> Page {
        let columns = self
            .columns
            .get(name)
            .or_else(|| self.columns.get(""))
            .copied()
            .filter(|n| *n >= 1)
            .unwrap_or(2);
        let Some(tokens) = self.pages.get(name) else {
            let entries = if name.is_empty() {
                self.options
                    .keys()
                    .map(|n| Entry::Option(n.clone()))
                    .collect()
            } else {
                Vec::new()
            };
            return Page { entries, columns };
        };
        let mut entries = Vec::new();
        for token in tokens {
            match token {
                Token::Entry(Entry::Option(n)) if !self.options.contains_key(n) => {}
                Token::Entry(Entry::Page(n)) if !self.pages.contains_key(n) => {}
                Token::Entry(Entry::Profile) if self.profiles.is_empty() => {}
                Token::Entry(entry) => entries.push(entry.clone()),
                Token::Rest => {
                    let listed = self.listed();
                    entries.extend(
                        self.options
                            .keys()
                            .filter(|n| !listed.contains(n.as_str()))
                            .map(|n| Entry::Option(n.clone())),
                    );
                }
            }
        }
        Page { entries, columns }
    }

    /// The options some page names.
    fn listed(&self) -> BTreeSet<&str> {
        self.pages
            .values()
            .flatten()
            .filter_map(|token| match token {
                Token::Entry(Entry::Option(n)) => Some(n.as_str()),
                _ => None,
            })
            .collect()
    }

    fn text(&self, key: &str) -> Option<String> {
        self.lang
            .get(key)
            .map(|v| clean(v))
            .filter(|v| !v.is_empty())
    }

    /// The option's name on its button.
    pub fn label(&self, name: &str) -> String {
        self.text(&format!("option.{name}"))
            .unwrap_or_else(|| name.to_owned())
    }

    /// What a value reads as: `value.<name>.<value>`, else the value.
    pub fn value_label(&self, name: &str, value: &OptionValue) -> String {
        match value {
            OptionValue::Toggle(on) => {
                let word = if *on { "ON" } else { "OFF" };
                self.text(&format!("value.{name}.{on}"))
                    .unwrap_or_else(|| word.to_owned())
            }
            OptionValue::Value(v) => self
                .text(&format!("value.{name}.{v}"))
                .unwrap_or_else(|| v.clone()),
        }
    }

    /// The option's tooltip, `option.<name>.comment` and its `.1`, `.2`
    /// continuations.
    pub fn comment(&self, name: &str) -> Option<String> {
        self.joined(&format!("option.{name}.comment"))
    }

    /// A page's name: `screen.<name>`, else the name.
    pub fn page_title(&self, name: &str) -> String {
        if name.is_empty() {
            return self
                .text("screen")
                .unwrap_or_else(|| "Shader Settings".to_owned());
        }
        self.text(&format!("screen.{name}"))
            .unwrap_or_else(|| name.to_owned())
    }

    pub fn page_comment(&self, name: &str) -> Option<String> {
        self.joined(&format!("screen.{name}.comment"))
    }

    pub fn profile_label(&self, name: &str) -> String {
        self.text(&format!("profile.{name}"))
            .unwrap_or_else(|| name.to_owned())
    }

    pub fn profile_comment(&self) -> Option<String> {
        self.joined("profile.comment")
    }

    fn joined(&self, key: &str) -> Option<String> {
        let mut text = self.text(key)?;
        for n in 1.. {
            match self.text(&format!("{key}.{n}")) {
                Some(more) => {
                    text.push('\n');
                    text.push_str(&more);
                }
                None => break,
            }
        }
        Some(text)
    }

    /// The option's value now: the player's, else the pack's default. A saved
    /// value of the wrong kind or not in the list counts only when the
    /// option takes any value (a list of one is a label, not a choice).
    pub fn value(&self, name: &str, overrides: &Overrides) -> Option<OptionValue> {
        let found = self.options.get(name)?;
        Some(match (overrides.get(name), &found.default) {
            (Some(v @ OptionValue::Toggle(_)), OptionValue::Toggle(_)) => v.clone(),
            (Some(v @ OptionValue::Value(_)), OptionValue::Value(_)) => v.clone(),
            _ => found.default.clone(),
        })
    }

    /// Whether `name` draws as a slider: the pack lists it in `sliders` and
    /// it has a list of values to slide along.
    pub fn is_slider(&self, name: &str) -> bool {
        self.sliders.contains(name)
            && self
                .options
                .get(name)
                .is_some_and(|found| found.values.len() > 1)
    }

    /// `current` moved `step` along the option's values, wrapping.
    pub fn cycle(&self, name: &str, current: &OptionValue, step: i32) -> OptionValue {
        match (self.options.get(name), current) {
            (_, OptionValue::Toggle(on)) => OptionValue::Toggle(!on),
            (Some(found), OptionValue::Value(v)) if !found.values.is_empty() => {
                let len = found.values.len() as i32;
                let at = found.values.iter().position(|x| x == v).unwrap_or(0) as i32;
                OptionValue::Value(found.values[(at + step).rem_euclid(len) as usize].clone())
            }
            _ => current.clone(),
        }
    }

    /// Where `current` sits along the option's values, 0 to 1.
    pub fn slider_fraction(&self, name: &str, current: &OptionValue) -> f32 {
        let Some(found) = self.options.get(name) else {
            return 0.0;
        };
        let OptionValue::Value(v) = current else {
            return 0.0;
        };
        let last = found.values.len().saturating_sub(1).max(1);
        found.values.iter().position(|x| x == v).unwrap_or(0) as f32 / last as f32
    }

    /// The value `fraction` of the way along the option's values.
    pub fn slider_value(&self, name: &str, fraction: f32) -> Option<OptionValue> {
        let found = self.options.get(name)?;
        let last = found.values.len().checked_sub(1)?;
        let at = (fraction.clamp(0.0, 1.0) * last as f32).round() as usize;
        Some(OptionValue::Value(found.values[at.min(last)].clone()))
    }

    /// `profile`'s values, with the profiles it includes.
    pub fn profile_values(&self, profile: &Profile) -> Overrides {
        self.profile_values_in(profile, 0)
    }

    fn profile_values_in(&self, profile: &Profile, depth: usize) -> Overrides {
        let mut out = Overrides::new();
        for word in &profile.words {
            if let Some(other) = word.strip_prefix("profile.") {
                if depth < 4
                    && let Some(other) = self.profiles.iter().find(|p| p.name == other)
                {
                    out.extend(self.profile_values_in(other, depth + 1));
                }
                continue;
            }
            let (name, value) = match word.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => match word.strip_prefix('!') {
                    Some(name) => (name, Some("false")),
                    None => (word.as_str(), Some("true")),
                },
            };
            let Some(found) = self.options.get(name) else {
                continue;
            };
            let value = value.unwrap_or("true");
            out.insert(
                name.to_owned(),
                match found.default {
                    OptionValue::Toggle(_) => OptionValue::Toggle(value != "false" && value != "0"),
                    OptionValue::Value(_) => OptionValue::Value(value.to_owned()),
                },
            );
        }
        out
    }

    /// The profile whose values all hold in `overrides`, if one does.
    pub fn current_profile(&self, overrides: &Overrides) -> Option<&Profile> {
        self.profiles.iter().find(|profile| {
            let values = self.profile_values(profile);
            !values.is_empty()
                && values
                    .iter()
                    .all(|(name, want)| self.value(name, overrides).as_ref() == Some(want))
        })
    }

    /// `overrides` after choosing the profile `step` along from the current
    /// one (none is one before the first), wrapping through Custom.
    pub fn step_profile(&self, overrides: &Overrides, step: i32) -> Overrides {
        let at = self
            .current_profile(overrides)
            .and_then(|p| self.profiles.iter().position(|q| q.name == p.name));
        let len = self.profiles.len() as i32 + 1;
        // Index 0 is Custom, which keeps the values as they are.
        let now = at.map_or(0, |i| i as i32 + 1);
        let next = (now + step).rem_euclid(len);
        let mut out = overrides.clone();
        if next > 0 {
            let profile = &self.profiles[next as usize - 1];
            out.extend(self.profile_values(profile));
        }
        out
    }

    /// `overrides` without values equal to their default, so the saved file
    /// holds only what the player changed.
    pub fn minimal(&self, overrides: &Overrides) -> Overrides {
        overrides
            .iter()
            .filter(|(name, value)| {
                self.options
                    .get(*name)
                    .is_none_or(|found| &found.default != *value)
            })
            .map(|(n, v)| (n.clone(), v.clone()))
            .collect()
    }
}

/// `screen`'s words.
fn tokens(value: &str) -> Vec<Token> {
    value
        .split_whitespace()
        .map(|word| match word {
            "*" => Token::Rest,
            "<empty>" => Token::Entry(Entry::Empty),
            "<profile>" => Token::Entry(Entry::Profile),
            _ => match word.strip_prefix('[').and_then(|w| w.strip_suffix(']')) {
                Some(page) => Token::Entry(Entry::Page(page.to_owned())),
                None => Token::Entry(Entry::Option(word.to_owned())),
            },
        })
        .collect()
}

/// `key=value` lines of a `.lang` file, `#` lines skipped.
pub fn parse_lang(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            Some((key.trim().to_owned(), value.trim().to_owned()))
        })
        .collect()
}

/// A lang value without `§x` colour codes, with `\n` as line breaks.
fn clean(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '§' => {
                chars.next();
            }
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out
}

/// `shaderpacks/<pack>.txt`, beside the pack.
pub fn overrides_path(pack: &Path) -> PathBuf {
    let name = pack
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    pack.with_file_name(format!("{name}.txt"))
}

/// The values saved at `path`, none if there's no file.
pub fn read_overrides(path: &Path) -> Overrides {
    std::fs::read_to_string(path)
        .map(|text| preprocess::parse_overrides(&text))
        .unwrap_or_default()
}

/// The text of a settings file: `NAME=value` lines, toggles as
/// `true`/`false`. Lines of `existing` for names this pack doesn't declare
/// (another client's, another version's) stay as they were.
pub fn render_overrides(settings: &Settings, overrides: &Overrides, existing: &str) -> String {
    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    for line in existing.lines() {
        if let Some((name, _)) = line.split_once('=')
            && !settings.options.contains_key(name.trim())
        {
            lines.insert(name.trim().to_owned(), line.trim_end().to_owned());
        }
    }
    for (name, value) in settings.minimal(overrides) {
        let value = match value {
            OptionValue::Toggle(on) => on.to_string(),
            OptionValue::Value(v) => v,
        };
        lines.insert(name.clone(), format!("{name}={value}"));
    }
    let mut out: String = lines.into_values().collect::<Vec<_>>().join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// Saves `overrides` for the pack at `pack`, keeping lines it doesn't know.
pub fn write_overrides(
    settings: &Settings,
    pack: &Path,
    overrides: &Overrides,
) -> std::io::Result<()> {
    let path = overrides_path(pack);
    // Eternal: a file that can't be read is left alone rather than saved
    // over without the lines this build doesn't know.
    let existing = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let text = render_overrides(settings, overrides, &existing);
    if text.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    // Eternal: through a flushed temp file, so a full disk or a crash
    // can't leave the pack's settings empty.
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    let mut result = std::fs::rename(&tmp, &path);
    for _ in 0..24 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        result = std::fs::rename(&tmp, &path);
    }
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn pack(files: &[(&str, &str)]) -> PackSource {
        PackSource::Zip(
            files
                .iter()
                .map(|(n, t)| ((*n).to_owned(), t.as_bytes().to_vec()))
                .collect::<HashMap<_, _>>(),
        )
    }

    fn sample() -> (Settings, Overrides) {
        let source = pack(&[
            (
                "lib/settings.glsl",
                "#define BLOOM // soft glow\n//#define FOG\n#define QUALITY 2 // [1 2 3]\n\
                 #define STRENGTH 1.5 // [0.5 1.0 1.5 2.0]\n#define ODD 7 // [1 2]\n\
                 const float shadowDistance = 128.0; // [64.0 128.0 256.0]\n",
            ),
            (
                "composite.fsh",
                "#include \"/lib/settings.glsl\"\n#ifdef BLOOM\n#endif\n#ifndef FOG\n#endif\n",
            ),
            (
                "shaders.properties",
                "screen = <profile> <empty> [Look] BLOOM * [Nowhere]\n\
                 screen.columns = 1\n\
                 screen.Look = FOG QUALITY STRENGTH\n\
                 screen.Look.columns = 3\n\
                 sliders = STRENGTH QUALITY\n\
                 profile.Low = QUALITY=1 !BLOOM FOG\n\
                 profile.High = profile.Low QUALITY=3 BLOOM\n\
                 #ifdef FOG\nscreen.Extra = BLOOM\n#endif\n",
            ),
            (
                "lang/en_US.lang",
                "# comment\noption.BLOOM=§aBloom Glow\noption.BLOOM.comment=Soft.\\nVery soft.\n\
                 option.BLOOM.comment.1=Second line.\nvalue.QUALITY.2=Medium\n\
                 screen.Look=Looks\nprofile.Low=Low Preset\nvalue.FOG.true=Heavy\n",
            ),
        ]);
        let overrides = Overrides::new();
        (Settings::from_source(&source, &overrides), overrides)
    }

    #[test]
    fn finds_value_lists_and_consts() {
        let (s, _) = sample();
        assert_eq!(s.options["QUALITY"].values, ["1", "2", "3"]);
        // A default that isn't in its list goes first.
        assert_eq!(s.options["ODD"].values, ["7", "1", "2"]);
        assert!(s.options["shadowDistance"].is_const);
        assert!(s.options["BLOOM"].values.is_empty());
    }

    #[test]
    fn pages_columns_and_the_rest() {
        let (s, _) = sample();
        let main = s.page("");
        assert_eq!(main.columns, 1);
        assert_eq!(
            main.entries[..4],
            [
                Entry::Profile,
                Entry::Empty,
                Entry::Page("Look".into()),
                Entry::Option("BLOOM".into())
            ]
        );
        // `*` fills in what no page lists; a link to no page is dropped.
        let rest: Vec<_> = main.entries[4..].to_vec();
        assert!(rest.contains(&Entry::Option("ODD".into())));
        assert!(rest.contains(&Entry::Option("shadowDistance".into())));
        assert!(!rest.contains(&Entry::Option("QUALITY".into())));
        assert!(!rest.contains(&Entry::Page("Nowhere".into())));
        let look = s.page("Look");
        assert_eq!(look.columns, 3);
        assert_eq!(look.entries.len(), 3);
        // FOG is off, so the #ifdef'd page doesn't exist.
        assert!(!s.has_page("Extra"));
        assert!(s.page("Missing").entries.is_empty());
    }

    #[test]
    fn a_pack_without_screens_lists_every_option() {
        let source = pack(&[("a.fsh", "#define X 1 // [1 2]\n")]);
        let s = Settings::from_source(&source, &Overrides::new());
        assert_eq!(s.page("").entries, [Entry::Option("X".into())]);
        assert_eq!(s.page("").columns, 2);
    }

    #[test]
    fn labels_and_tooltips_fall_back_to_names() {
        let (s, _) = sample();
        assert_eq!(s.label("BLOOM"), "Bloom Glow");
        assert_eq!(s.label("QUALITY"), "QUALITY");
        assert_eq!(
            s.comment("BLOOM").unwrap(),
            "Soft.\nVery soft.\nSecond line."
        );
        assert_eq!(s.comment("QUALITY"), None);
        assert_eq!(
            s.value_label("QUALITY", &OptionValue::Value("2".into())),
            "Medium"
        );
        assert_eq!(
            s.value_label("QUALITY", &OptionValue::Value("3".into())),
            "3"
        );
        assert_eq!(s.value_label("BLOOM", &OptionValue::Toggle(false)), "OFF");
        assert_eq!(s.value_label("FOG", &OptionValue::Toggle(true)), "Heavy");
        assert_eq!(s.page_title("Look"), "Looks");
        assert_eq!(s.page_title("Other"), "Other");
        assert_eq!(s.page_title(""), "Shader Settings");
    }

    #[test]
    fn values_cycle_and_slide() {
        let (s, _) = sample();
        let two = OptionValue::Value("2".into());
        assert_eq!(s.cycle("QUALITY", &two, 1), OptionValue::Value("3".into()));
        let three = OptionValue::Value("3".into());
        assert_eq!(
            s.cycle("QUALITY", &three, 1),
            OptionValue::Value("1".into())
        );
        assert_eq!(
            s.cycle("QUALITY", &OptionValue::Value("1".into()), -1),
            three
        );
        assert_eq!(
            s.cycle("BLOOM", &OptionValue::Toggle(true), 1),
            OptionValue::Toggle(false)
        );
        assert!(s.is_slider("STRENGTH"));
        assert!(!s.is_slider("ODD"));
        let one_five = OptionValue::Value("1.5".into());
        assert!((s.slider_fraction("STRENGTH", &one_five) - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(
            s.slider_value("STRENGTH", 0.0).unwrap(),
            OptionValue::Value("0.5".into())
        );
        assert_eq!(
            s.slider_value("STRENGTH", 0.7).unwrap(),
            OptionValue::Value("1.5".into())
        );
        assert_eq!(
            s.slider_value("STRENGTH", 1.0).unwrap(),
            OptionValue::Value("2.0".into())
        );
    }

    #[test]
    fn profiles_set_values_and_are_recognised() {
        let (s, none) = sample();
        let low = s.profile_values(&s.profiles[0]);
        assert_eq!(low["QUALITY"], OptionValue::Value("1".into()));
        assert_eq!(low["BLOOM"], OptionValue::Toggle(false));
        assert_eq!(low["FOG"], OptionValue::Toggle(true));
        // High includes Low, then overrides it.
        let high = s.profile_values(&s.profiles[1]);
        assert_eq!(high["QUALITY"], OptionValue::Value("3".into()));
        assert_eq!(high["BLOOM"], OptionValue::Toggle(true));
        assert_eq!(high["FOG"], OptionValue::Toggle(true));

        assert!(s.current_profile(&none).is_none());
        let applied = s.step_profile(&none, 1);
        assert_eq!(s.current_profile(&applied).unwrap().name, "Low");
        let next = s.step_profile(&applied, 1);
        assert_eq!(s.current_profile(&next).unwrap().name, "High");
        // Past the last is Custom: values stay.
        assert_eq!(s.step_profile(&next, 1), next);
        assert_eq!(s.profile_label("Low"), "Low Preset");
        assert_eq!(s.profile_label("High"), "High");
    }

    #[test]
    fn saved_files_round_trip_in_optifine_format() {
        let (s, _) = sample();
        let mut set = Overrides::new();
        set.insert("QUALITY".into(), OptionValue::Value("3".into()));
        set.insert("BLOOM".into(), OptionValue::Toggle(false));
        // The default is not saved.
        set.insert("FOG".into(), OptionValue::Toggle(false));
        let text = render_overrides(&s, &set, "OTHER_CLIENT=5\nQUALITY=1\n");
        assert_eq!(text, "BLOOM=false\nOTHER_CLIENT=5\nQUALITY=3\n");
        let back = preprocess::parse_overrides(&text);
        assert_eq!(back["BLOOM"], OptionValue::Toggle(false));
        assert_eq!(back["QUALITY"], OptionValue::Value("3".into()));
        assert_eq!(
            s.value("QUALITY", &back).unwrap(),
            OptionValue::Value("3".into())
        );
        assert_eq!(s.value("FOG", &back).unwrap(), OptionValue::Toggle(false));
        // Back to all defaults, nothing of ours is left.
        assert_eq!(render_overrides(&s, &Overrides::new(), "QUALITY=2\n"), "");
    }

    #[test]
    fn const_overrides_reach_the_program_text() {
        let overrides = preprocess::parse_overrides("shadowDistance=256.0\n");
        let out = preprocess::prepare(
            "#version 120\nconst float shadowDistance = 128.0; // [64.0 128.0 256.0]\n",
            &overrides,
        );
        assert!(out.contains("const float shadowDistance = 256.0; // [64.0 128.0 256.0]"));
    }

    /// The pack the user supplies for the in-game tests, when it's here.
    #[test]
    fn reads_the_real_complementary_pack_when_present() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/ingame/fixtures/shaderpacks/ComplementaryReimagined_r5.10.1.zip");
        let Ok((s, none)) = Settings::load(&path) else {
            return;
        };
        let main = s.page("");
        assert!(main.entries.contains(&Entry::Profile));
        assert!(
            main.entries
                .contains(&Entry::Page("PERFORMANCE_SETTINGS".into()))
        );
        assert_eq!(s.page_title("PERFORMANCE_SETTINGS"), "Performance Settings");
        assert_eq!(s.label("SHADOW_QUALITY"), "Real-Time Shadows");
        assert!(s.is_slider("shadowDistance"));
        assert!(s.options["SHADOW_QUALITY"].values.len() > 3);
        assert!(s.profiles.len() >= 7);
        assert!(s.current_profile(&none).is_some());
        for e in main.entries.iter().take(12) {
            if let Entry::Option(n) = e {
                eprintln!("{n}: {}", s.label(n));
            }
        }
        eprintln!(
            "profile: {:?}; perf page: {:?}",
            s.current_profile(&none).map(|p| s.profile_label(&p.name)),
            s.page("PERFORMANCE_SETTINGS").entries.len()
        );
    }
}
