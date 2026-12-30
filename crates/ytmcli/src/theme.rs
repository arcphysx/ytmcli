//! Colours. Drawing code only uses the roles below. Every theme is a file that
//! fills them: the ones in the `themes` folder of the project are part of this
//! program, and people can put their own into [`paths::themes`].

use ratatui::{buffer::Buffer, style::Color};
use serde::{Deserialize, Deserializer, de::Error};
use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};
use ytmcli_protocol::{clean_text, paths};

/// The one that ytmcli starts with.
pub const FIRST: &str = "sunset-drive";
/// What comes with this program: the name of each file, and what is in it.
const BUILT_IN: &[(&str, &str)] = &include!(concat!(env!("OUT_DIR"), "/themes.rs"));
const LONGEST_NAME: usize = 24;
/// Tells editors what belongs into a theme.
const SCHEMA: &str = "https://raw.githubusercontent.com/arcphysx/ytmcli/main/themes/schema.json";
const WHITE: Color = rgb(0xffffff);
const BLACK: Color = rgb(0);

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub author: String,
    pub about: String,
    pub background: Color,
    pub panel: Color,
    /// Borders and unlit lamps.
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    /// Headings, the text cursor and the selected tab.
    pub accent: Color,
    /// Artists and other secondary details worth noticing.
    pub detail: Color,
    /// The clock and everything else that glows on the deck.
    pub display: Color,
    /// Lit when something works: playing, signed in.
    pub good: Color,
    pub warning: Color,
    pub selection: Color,
    pub hover: Color,
    /// The deck's keys and the cassette's paper label.
    pub key: Color,
    pub key_hover: Color,
    pub key_shadow: Color,
    pub ink: Color,
    /// From left to right along the progress bar and the cassette's stripe.
    pub gradient: [Color; 4],
    /// The Premium badge.
    pub gold: [Color; 2],
    /// Behind the lyrics, from top to horizon.
    pub sky: [Color; 2],
    /// The floor in front of the lyrics.
    pub grid: Color,
}

/// What a theme's file looks like. `themes/schema.json` describes the same for editors.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: String,
    author: String,
    #[serde(default)]
    about: String,
    #[serde(default, rename = "source")]
    _source: String,
    colors: Colors,
}

/// Whatever is optional follows from the others.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    background: Hex,
    panel: Hex,
    line: Hex,
    text: Hex,
    muted: Hex,
    accent: Hex,
    detail: Hex,
    display: Hex,
    good: Hex,
    warning: Hex,
    selection: Hex,
    gradient: [Hex; 4],
    hover: Option<Hex>,
    key: Option<Hex>,
    key_hover: Option<Hex>,
    key_shadow: Option<Hex>,
    ink: Option<Hex>,
    gold: Option<[Hex; 2]>,
    sky: Option<[Hex; 2]>,
    grid: Option<Hex>,
}

/// A colour as in `#ff5cab`.
#[derive(Clone, Copy)]
struct Hex(Color);

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6 && !digits.starts_with('+'));
        let number = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
        let problem = || Error::custom(format!("\"{}\" is not a colour like \"#ff5cab\"", clean_text(&text)));
        number.map(|number| Self(rgb(number))).ok_or_else(problem)
    }
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    pub fn read(text: &str) -> Result<Self, toml::de::Error> {
        let File { name, author, about, colors, .. } = toml::from_str(text)?;
        let [name, author, about] = [name, author, about].map(|text| clean_text(&text));
        if name.is_empty() || name.chars().count() > LONGEST_NAME {
            return Err(Error::custom(format!("the name needs 1 to {LONGEST_NAME} characters")));
        }
        let plain = |hex: Hex| hex.0;
        let or = |hex: Option<Hex>, other: Color| hex.map_or(other, plain);
        let [background, panel, accent, display, selection] =
            [colors.background, colors.panel, colors.accent, colors.display, colors.selection].map(plain);
        let ink = or(colors.ink, background);
        let key = or(colors.key, colors.text.0);
        let bright = if contrast(ink, WHITE) > contrast(ink, BLACK) { WHITE } else { BLACK };
        Ok(Self {
            name,
            author,
            about,
            background,
            panel,
            line: colors.line.0,
            text: colors.text.0,
            muted: colors.muted.0,
            accent,
            detail: colors.detail.0,
            display,
            good: colors.good.0,
            warning: colors.warning.0,
            selection,
            hover: or(colors.hover, mix(panel, selection, 0.45)),
            key,
            key_hover: or(colors.key_hover, mix(key, bright, 0.4)),
            key_shadow: or(colors.key_shadow, mix(key, ink, 0.45)),
            ink,
            gradient: colors.gradient.map(plain),
            gold: colors.gold.map_or([mix(display, bright, 0.45), display], |gold| gold.map(plain)),
            sky: colors.sky.map_or([mix(background, BLACK, 0.2), mix(background, accent, 0.2)], |sky| sky.map(plain)),
            grid: or(colors.grid, accent),
        })
    }

    /// What people could not read well with this theme. The numbers are those of
    /// the Web Content Accessibility Guidelines, where 21 is black on white.
    pub fn problems(&self) -> Vec<String> {
        let pairs = [
            ("text", self.text, "background", self.background, 4.5),
            ("text", self.text, "panel", self.panel, 4.5),
            ("text", self.text, "selection", self.selection, 4.5),
            ("text", self.text, "hover", self.hover, 4.5),
            ("muted", self.muted, "background", self.background, 3.5),
            ("muted", self.muted, "panel", self.panel, 3.5),
            ("accent", self.accent, "panel", self.panel, 3.0),
            ("background", self.background, "accent", self.accent, 3.0),
            ("detail", self.detail, "panel", self.panel, 3.0),
            ("display", self.display, "panel", self.panel, 3.0),
            ("good", self.good, "panel", self.panel, 3.0),
            ("warning", self.warning, "panel", self.panel, 3.0),
            ("line", self.line, "panel", self.panel, 1.4),
            ("ink", self.ink, "key", self.key, 4.5),
            ("ink", self.ink, "key_hover", self.key_hover, 4.5),
            ("ink", self.ink, "gold", self.gold[0], 4.5),
            ("text", self.text, "the top of the sky", self.sky[0], 4.5),
            ("text", self.text, "the horizon of the sky", self.sky[1], 4.5),
        ];
        let is_weak = |(front, front_color, back, back_color, least): (_, _, _, _, f64)| {
            let has = contrast(front_color, back_color);
            (has < least)
                .then(|| format!("{front} is hard to see on {back}: a contrast of {has:.1}, and it needs {least:.1}"))
        };
        pairs.into_iter().filter_map(is_weak).collect()
    }

    /// Whether it has dark text on a light ground.
    pub fn is_light(&self) -> bool {
        contrast(self.background, BLACK) > contrast(self.text, BLACK)
    }

    /// The gradient's colour at a position from 0 to 1.
    pub fn blend(&self, position: f64) -> Color {
        let place = position.clamp(0.0, 1.0) * (self.gradient.len() - 1) as f64;
        let at = (place as usize).min(self.gradient.len() - 2);
        mix(self.gradient[at], self.gradient[at + 1], place - at as f64)
    }
}

/// How different two colours are to the eye, from 1 to 21.
fn contrast(one: Color, other: Color) -> f64 {
    let brightness = |color| {
        let Color::Rgb(red, green, blue) = color else { return 0.0 };
        let [red, green, blue] = [red, green, blue].map(|part| {
            let part = f64::from(part) / 255.0;
            if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
    };
    let (one, other) = (brightness(one), brightness(other));
    one.max(other) / one.min(other)
}

// ---- All themes ----

pub struct Entry {
    /// The name of its file, without the ending.
    pub id: String,
    pub theme: Rc<Theme>,
    /// `None` if it came with this program.
    pub file: Option<PathBuf>,
}

/// Every theme that the user can choose.
pub struct Themes {
    pub entries: Vec<Entry>,
    /// The user's files that are no themes, and what is wrong with them.
    pub broken: Vec<(PathBuf, String)>,
    /// Where the user's are, and what was there.
    folder: Option<PathBuf>,
    stamp: Vec<(PathBuf, Option<SystemTime>)>,
}

impl Themes {
    /// The ones that come with this program.
    pub fn built_in() -> Self {
        let entry = |(id, text): &(&str, &str)| {
            let theme = Rc::new(Theme::read(text).expect("a test reads all of them"));
            Entry { id: (*id).into(), theme, file: None }
        };
        let mut entries: Vec<_> = BUILT_IN.iter().map(entry).collect();
        entries.sort_by_key(|entry| entry.id != FIRST);
        Self { entries, broken: Vec::new(), folder: None, stamp: Vec::new() }
    }

    /// Those and the user's own, which come right after the first one.
    pub fn load() -> Self {
        paths::themes().map_or_else(|_| Self::built_in(), Self::load_from)
    }

    fn load_from(folder: PathBuf) -> Self {
        let mut themes = Self::built_in();
        themes.stamp = stamp(&folder);
        themes.folder = Some(folder);
        for (file, _) in themes.stamp.iter().rev() {
            let text = fs::read_to_string(file).map_err(|error| error.to_string());
            match text.and_then(|text| Theme::read(&text).map_err(|error| describe(&error, &text))) {
                Ok(theme) => {
                    let id = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    let place = themes.entries.iter().position(|entry| entry.id == id);
                    let entry = Entry { id, theme: Rc::new(theme), file: Some(file.clone()) };
                    match place {
                        Some(place) => themes.entries[place] = entry,
                        None => themes.entries.insert(1, entry),
                    }
                }
                Err(problem) => themes.broken.push((file.clone(), problem)),
            }
        }
        themes
    }

    /// The place of a theme, or that of the first one if it is gone.
    pub fn position(&self, id: &str) -> usize {
        self.entries.iter().position(|entry| entry.id == id).unwrap_or_default()
    }

    pub fn find(&self, id: &str) -> Rc<Theme> {
        self.entries[self.position(id)].theme.clone()
    }

    /// Whether the user made this one. It may change while they look at it.
    pub fn is_own(&self, id: &str) -> bool {
        self.entries[self.position(id)].file.is_some()
    }

    /// Whether the user has changed something in the folder since.
    pub fn are_outdated(&self) -> bool {
        self.folder.as_ref().is_some_and(|folder| stamp(folder) != self.stamp)
    }

    /// Reads the folder again.
    pub fn reload(&mut self) {
        *self = self.folder.take().map_or_else(Self::built_in, Self::load_from);
    }
}

/// The user's files, and when each has changed.
fn stamp(folder: &Path) -> Vec<(PathBuf, Option<SystemTime>)> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|file| file.path());
    let themes = files.filter(|file| file.extension().is_some_and(|kind| kind == "toml"));
    let mut stamp: Vec<_> = themes
        .map(|file| {
            let changed = fs::metadata(&file).and_then(|data| data.modified()).ok();
            (file, changed)
        })
        .collect();
    stamp.sort();
    stamp
}

/// What is wrong with a file and where, in one line.
pub fn describe(error: &toml::de::Error, text: &str) -> String {
    let line = error.span().map(|span| text[..span.start.min(text.len())].matches('\n').count() + 1);
    let place = line.map(|line| format!("line {line}: ")).unwrap_or_default();
    format!("{place}{}", clean_text(error.message()))
}

/// What [`Themes`] calls a theme with this name.
pub fn id_of(name: &str) -> String {
    let plain = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { ' ' });
    plain.collect::<String>().split_whitespace().collect::<Vec<_>>().join("-")
}

/// The file of the first theme under another name, for people who start their own.
pub fn draft(name: &str, author: &str) -> String {
    let (_, text) = BUILT_IN.iter().find(|(id, _)| *id == FIRST).expect("the first theme is built in");
    let (_, colors) = text.split_once("[colors]").expect("every theme has colours");
    format!("#:schema {SCHEMA}\nname = {name:?}\nauthor = {author:?}\nabout = \"\"\n\n[colors]{colors}")
}

// ---- Colours ----

/// The colour between two others: 0 is the first, 1 is the second.
pub fn mix(from: Color, to: Color, share: f64) -> Color {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (from, to) else { return from };
    let share = share.clamp(0.0, 1.0);
    let mix = |from: u8, to: u8| (f64::from(from) + (f64::from(to) - f64::from(from)) * share).round() as u8;
    Color::Rgb(mix(r1, r2), mix(g1, g2), mix(b1, b2))
}

/// Whether the terminal announces 24-bit colour. Those of Windows all have it.
pub fn has_true_color() -> bool {
    cfg!(windows)
        || std::env::var("COLORTERM").is_ok_and(|value| value.contains("truecolor") || value.contains("24bit"))
}

/// Replaces 24-bit colours by their closest match among the 256 standard ones.
pub fn reduce_colors(buffer: &mut Buffer) {
    for cell in &mut buffer.content {
        cell.fg = reduce(cell.fg);
        cell.bg = reduce(cell.bg);
    }
}

fn reduce(color: Color) -> Color {
    let Color::Rgb(r, g, b) = color else { return color };
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |value: u8| (0..6).min_by_key(|at| LEVELS[*at].abs_diff(value)).unwrap_or_default();
    let distance = |to: [u8; 3]| [r, g, b].iter().zip(to).map(|(a, b)| u32::from(a.abs_diff(b)).pow(2)).sum::<u32>();
    let cube = [level(r), level(g), level(b)];
    let average = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let gray = (average.saturating_sub(3) / 10).min(23) as u8;
    if distance([8 + gray * 10; 3]) < distance(cube.map(|at| LEVELS[at])) {
        Color::Indexed(232 + gray)
    } else {
        Color::Indexed((16 + 36 * cube[0] + 6 * cube[1] + cube[2]) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::{collections::BTreeSet, time::Duration};

    /// Only what a theme can't do without.
    const SMALL: &str = r##"
        name = "Small"
        author = "Me"
        [colors]
        background = "#000000"
        panel = "#101010"
        line = "#606060"
        text = "#ffffff"
        muted = "#a0a0a0"
        accent = "#ff0000"
        detail = "#00ffff"
        display = "#ffff00"
        good = "#00ff00"
        warning = "#ff8000"
        selection = "#303030"
        gradient = ["#ff0000", "#00ff00", "#0000ff", "#ffffff"]
    "##;

    /// This is what checks a theme that someone wants to add.
    #[test]
    fn every_theme_that_comes_with_ytmcli_is_in_order() {
        let (mut names, mut problems) = (BTreeSet::new(), Vec::new());
        for (id, text) in BUILT_IN {
            let theme = Theme::read(text).unwrap_or_else(|error| panic!("themes/{id}.toml: {error}"));
            assert_eq!(*id, id_of(&theme.name), "themes/{id}.toml needs the name of its theme");
            assert!(names.insert(theme.name.clone()), "there are two themes called {}", theme.name);
            problems.extend(theme.problems().into_iter().map(|problem| format!("themes/{id}.toml: {problem}")));
        }
        assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
        assert_eq!(Themes::built_in().entries[0].id, FIRST);
    }

    #[test]
    fn most_colors_follow_from_a_few() {
        let theme = Theme::read(SMALL).unwrap();
        assert_eq!((theme.key, theme.ink, theme.grid), (WHITE, BLACK, rgb(0xff0000)));
        assert_eq!(theme.problems(), [] as [&str; 0]);
    }

    #[test]
    fn mistakes_are_explained() {
        let problem = |from: &str, to: &str| {
            let text = SMALL.replacen(from, to, 1);
            describe(&Theme::read(&text).unwrap_err(), &text)
        };
        assert_eq!(problem("\"#606060\"", "\"gray\""), "line 7: \"gray\" is not a colour like \"#ff5cab\"");
        assert!(problem("muted", "mutde").starts_with("line 9: unknown field `mutde`"));
        assert!(problem("panel = \"#101010\"", "").contains("missing field `panel`"));
        assert!(problem("Small", "").contains("the name needs"));
        let weak = Theme::read(&SMALL.replace("#a0a0a0", "#303030")).unwrap();
        assert_eq!(weak.problems()[0], "muted is hard to see on background: a contrast of 1.6, and it needs 3.5");
    }

    #[test]
    fn people_can_have_their_own() {
        let folder = std::env::temp_dir().join(format!("ytmcli-themes-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("small.toml"), SMALL).unwrap();
        fs::write(folder.join("nord.toml"), SMALL.replace("Small", "My Nord")).unwrap();
        fs::write(folder.join("odd.toml"), "name = 5").unwrap();
        fs::write(folder.join("notes.txt"), "no theme").unwrap();
        let mut themes = Themes::load_from(folder.clone());
        assert_eq!(themes.entries.len(), BUILT_IN.len() + 1);
        assert_eq!((themes.entries[0].id.as_str(), themes.entries[1].id.as_str()), (FIRST, "small"));
        assert_eq!(themes.find("nord").name, "My Nord");
        assert_eq!(themes.find("gone").name, themes.entries[0].theme.name);
        assert!(themes.is_own("small") && !themes.is_own(FIRST));
        assert!(themes.broken.len() == 1 && themes.broken[0].1.starts_with("line 1: "));
        let later = SystemTime::now() + Duration::from_secs(9);
        fs::File::options().write(true).open(folder.join("small.toml")).unwrap().set_modified(later).unwrap();
        assert!(themes.are_outdated());
        themes.reload();
        assert!(!themes.are_outdated() && themes.is_own("small"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_new_theme_starts_as_a_copy() {
        let theme = Theme::read(&draft("My \"own\" one", "Me")).unwrap();
        assert_eq!((theme.name.as_str(), id_of(&theme.name).as_str()), ("My \"own\" one", "my-own-one"));
        assert_eq!(theme.gradient, Themes::built_in().entries[0].theme.gradient);
    }

    /// Editors use the schema to complete and check a theme while someone writes it.
    #[test]
    fn the_schema_knows_the_same_colors() {
        let schema: Value = serde_json::from_str(include_str!("../../../themes/schema.json")).unwrap();
        let colors = &schema["properties"]["colors"];
        let known: Vec<_> = colors["properties"].as_object().unwrap().keys().cloned().collect();
        let error = Theme::read(&SMALL.replacen("line", "nothing", 1)).unwrap_err().to_string();
        for color in &known {
            assert!(error.contains(&format!("`{color}`")), "{color} is only in the schema");
        }
        assert_eq!(error.matches('`').count() / 2, known.len() + 1, "the schema lacks a colour");
        for color in colors["required"].as_array().unwrap() {
            let color = color.as_str().unwrap();
            let text: String =
                SMALL.lines().filter(|line| !line.trim().starts_with(color)).collect::<Vec<_>>().join("\n");
            assert!(Theme::read(&text).is_err(), "{color} is not required");
        }
    }

    #[test]
    fn the_gradient_ends_where_it_should() {
        let theme = Themes::built_in().find(FIRST);
        assert_eq!(theme.blend(0.0), theme.gradient[0]);
        assert_eq!(theme.blend(1.0), theme.gradient[3]);
        assert_eq!(theme.blend(7.0), theme.gradient[3]);
    }

    #[test]
    fn standard_colors_are_the_closest_ones() {
        assert_eq!(reduce(Color::Rgb(255, 0, 0)), Color::Indexed(196));
        assert_eq!(reduce(Color::Rgb(9, 8, 8)), Color::Indexed(232));
        assert_eq!(reduce(Color::Rgb(255, 255, 255)), Color::Indexed(231));
        assert_eq!(reduce(Color::Reset), Color::Reset);
    }
}
