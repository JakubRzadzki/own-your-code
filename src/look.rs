//! How it looks: Hoo the owl, the name in big letters, and the colours of the menu.
//!
//! The pictures are made of pixels. One character shows two of them, one above the other, with the
//! half block. A terminal without colours or without these characters gets a small owl of letters.

use std::io::{self, IsTerminal, Write};
use std::thread::sleep;
use std::time::Duration;

use clap::builder::styling::{Ansi256Color, Color, Style as HelpStyle, Styles};
use cliclack::{Theme, ThemeState};
use console::{Style, Term, measure_text_width, style, truncate_str};

type Rgb = (u8, u8, u8);

const AMBER: u8 = 215;
const VIOLET: u8 = 141;
const GREEN: u8 = 114;
const RED: u8 = 203;
const GREY: u8 = 245;

const TAGLINE: &str = "Understand AI-written code before you ship it.";

/// B body, D dark feathers, C belly, W and K the eyes, O beak and feet.
const OWL: [&str; 14] = [
    "..D........D..",
    "..DB......BD..",
    "..BBBBBBBBBB..",
    ".BBWWWBBWWWBB.",
    ".BBWKKBBKKWBB.",
    ".BBWKKBBKKWBB.",
    ".BBWWWOOWWWBB.",
    ".DBBBBOOBBBBD.",
    ".DDBCCCCCCBDD.",
    ".DDCCDCCDCCDD.",
    ".DDCCCCCCCCDD.",
    "..DBCDCCDCBD..",
    "...BBCCCCBB...",
    "...OO....OO...",
];
/// Where the eyes are in OWL, and what they look like in the other moods.
const EYES: std::ops::Range<usize> = 3..7;
const ASLEEP: [&str; 4] = [".BBBBBBBBBBBB.", ".BBBBBBBBBBBB.", ".BBKKKBBKKKBB.", ".BBBBBOOBBBBB."];
const HAPPY: [&str; 4] = [".BBBBBBBBBBBB.", ".BBBKBBBBKBBB.", ".BBKBKBBKBKBB.", ".BBBBBOOBBBBB."];

#[derive(Clone, Copy, PartialEq)]
pub enum Mood {
    Awake,
    Asleep,
    Happy,
}

impl Mood {
    /// The owl in one word.
    pub fn face(self) -> &'static str {
        match self {
            Mood::Awake => "(o,o)",
            Mood::Asleep => "(-,-)",
            Mood::Happy => "(^,^)",
        }
    }

    fn picture(self) -> Vec<&'static str> {
        let mut picture = OWL.to_vec();
        match self {
            Mood::Awake => {}
            Mood::Asleep => picture[EYES].copy_from_slice(&ASLEEP),
            Mood::Happy => picture[EYES].copy_from_slice(&HAPPY),
        }
        picture
    }
}

/// Five pixels high. Only the letters of the name.
fn letter(letter: char) -> [&'static str; 5] {
    match letter {
        'o' => ["###", "#.#", "#.#", "#.#", "###"],
        'w' => ["#...#", "#...#", "#.#.#", "#.#.#", ".#.#."],
        'n' => ["#..#", "##.#", "#.##", "#..#", "#..#"],
        'y' => ["#.#", "#.#", ".#.", ".#.", ".#."],
        'u' => ["#.#", "#.#", "#.#", "#.#", "###"],
        'r' => ["##.", "#.#", "##.", "#.#", "#.#"],
        'c' => ["###", "#..", "#..", "#..", "###"],
        'd' => ["##.", "#.#", "#.#", "#.#", "##."],
        'e' => ["###", "#..", "##.", "#..", "###"],
        _ => ["..", "..", "..", "..", ".."],
    }
}

/// "own your code" as rows of pixels.
fn name_in_pixels() -> Vec<String> {
    (0..5)
        .map(|row| "own your code".chars().map(|c| letter(c)[row]).collect::<Vec<_>>().join("."))
        .collect()
}

/// NO_COLOR has to win when set to a non-empty value (per no-color.org). `console` treats even
/// an empty NO_COLOR="" as disabled, and lets CLICOLOR_FORCE override non-empty NO_COLOR.
pub fn respect_no_color() {
    match std::env::var_os("NO_COLOR") {
        Some(value) if !value.is_empty() => {
            console::set_colors_enabled(false);
            console::set_colors_enabled_stderr(false);
        }
        Some(_) => {
            let force =
                std::env::var_os("CLICOLOR_FORCE").is_some_and(|v| !v.is_empty() && v != "0");
            let off = std::env::var_os("CLICOLOR").is_some_and(|v| v == "0");
            if !off {
                let is_dumb = std::env::var_os("TERM").is_some_and(|name| name == "dumb");
                console::set_colors_enabled(force || (!is_dumb && io::stdout().is_terminal()));
                console::set_colors_enabled_stderr(
                    force || (!is_dumb && io::stderr().is_terminal()),
                );
            }
        }
        None => {}
    }
}

fn is_vs_code() -> bool {
    std::env::var_os("TERM_PROGRAM").is_some_and(|name| name == "vscode")
        || std::env::var_os("VSCODE_INJECTION").is_some()
        || std::env::var_os("VSCODE_PID").is_some()
}

/// Can this terminal show more than ASCII? console knows only Windows Terminal on Windows, but the
/// terminal inside VS Code can do it too.
fn has_symbols_on(term: &Term) -> bool {
    term.features().wants_emoji() || (cfg!(windows) && is_vs_code())
}

fn has_symbols() -> bool {
    has_symbols_on(&Term::stderr())
}

fn has_pictures_on(term: &Term, colors: bool) -> bool {
    has_symbols_on(term) && colors
}

/// Millions of colours, or only 256?
fn has_all_colours() -> bool {
    let names_them = std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit");
    names_them || std::env::var_os("WT_SESSION").is_some() || is_vs_code()
}

fn code((r, g, b): Rgb, all_colours: bool) -> String {
    if all_colours {
        return format!("2;{r};{g};{b}");
    }
    // The 256 colours have a cube with these six steps in each direction: 0, 95, 135, 175, 215, 255.
    let step = |value: u8| match value {
        0..48 => 0,
        48..115 => 1,
        _ => (u16::from(value) - 35) / 40,
    };
    format!("5;{}", 16 + 36 * step(r) + 6 * step(g) + step(b))
}

/// Two rows of pixels become one line of text.
fn draw<R: AsRef<str>>(
    rows: &[R],
    all_colours: bool,
    colour: impl Fn(char, usize) -> Option<Rgb>,
) -> Vec<String> {
    let code = |rgb| code(rgb, all_colours);
    let line = |pair: &[R]| {
        let below: Vec<char> = pair.get(1).map_or(Vec::new(), |row| row.as_ref().chars().collect());
        let cells = pair[0].as_ref().chars().enumerate().map(|(x, top)| {
            let bottom = below.get(x).and_then(|pixel| colour(*pixel, x));
            match (colour(top, x), bottom) {
                (None, None) => " ".to_string(),
                (Some(top), None) => format!("\x1b[38;{}m▀\x1b[0m", code(top)),
                (None, Some(bottom)) => format!("\x1b[38;{}m▄\x1b[0m", code(bottom)),
                (Some(top), Some(bottom)) => {
                    format!("\x1b[38;{};48;{}m▀\x1b[0m", code(top), code(bottom))
                }
            }
        });
        cells.collect()
    };
    rows.chunks(2).map(line).collect()
}

fn owl(mood: Mood) -> Vec<String> {
    draw(&mood.picture(), has_all_colours(), |pixel, _| match pixel {
        'B' => Some((226, 148, 70)),
        'D' => Some((146, 84, 46)),
        'C' => Some((252, 226, 178)),
        'W' => Some((255, 252, 244)),
        'K' => Some((44, 30, 46)),
        'O' => Some((255, 112, 82)),
        _ => None,
    })
}

/// The name, from amber over coral to violet.
fn big_name() -> Vec<String> {
    let rows = name_in_pixels();
    let last = (rows[0].len() - 1) as f32;
    draw(&rows, has_all_colours(), |pixel, x| {
        let stops = [(255.0, 190.0, 92.0), (255.0, 118.0, 117.0), (168.0, 130.0, 255.0)];
        let place = x as f32 / last * 2.0;
        let (from, to) = if place < 1.0 { (stops[0], stops[1]) } else { (stops[1], stops[2]) };
        let mix = |a: f32, b: f32| (a + (b - a) * place.fract()).round() as u8;
        let end = if place >= 2.0 { stops[2] } else { from };
        let to = if place >= 2.0 { stops[2] } else { to };
        (pixel == '#').then(|| (mix(end.0, to.0), mix(end.1, to.1), mix(end.2, to.2)))
    })
}

/// The owl with text next to it, or None if this terminal is too narrow or cannot draw it.
fn beside_owl(mood: Mood, text: &[String], columns: usize, pictures: bool) -> Option<Vec<String>> {
    let widest = text.iter().map(|line| measure_text_width(line)).max().unwrap_or(0);
    if !pictures || OWL[0].len() + 4 + widest >= columns {
        return None;
    }
    let owl = owl(mood);
    let above = owl.len().saturating_sub(text.len()) / 2;
    let line = |(row, picture): (usize, &String)| {
        let text = row.checked_sub(above).and_then(|row| text.get(row)).map_or("", String::as_str);
        format!(" {picture}   {text}").trim_end().to_string()
    };
    Some(owl.iter().enumerate().map(line).collect())
}

/// The small owl of letters, for every terminal.
fn small_owl(mood: Mood, text: &[String], columns: usize) -> Vec<String> {
    let owl =
        [" ,___, ".to_string(), format!(" {} ", mood.face()), " /)_)  ".into(), "  \" \"  ".into()];
    let line = |(row, picture): (usize, &String)| {
        let text = row.checked_sub(1).and_then(|row| text.get(row)).map_or("", String::as_str);
        let text = if measure_text_width(text) + 10 < columns { text } else { "" };
        format!("{}  {text}", style(picture).color256(AMBER)).trim_end().to_string()
    };
    owl.iter().enumerate().map(line).collect()
}

fn version() -> String {
    format!("own-your-code {}", env!("CARGO_PKG_VERSION"))
}

/// The top of the menu. Hoo wakes up with a quick blink.
pub fn welcome() {
    let stderr = Term::stderr();
    let (rows, columns) = stderr.size();
    let pictures = has_pictures_on(&stderr, console::colors_enabled_stderr());
    let mut full = big_name();
    full.push(String::new());
    full.push(TAGLINE.to_string());
    full.push(style(version()).color256(GREY).to_string());
    let compact = [style(version()).bold().to_string(), TAGLINE.to_string()];

    eprintln!();
    let draw = |mood| {
        beside_owl(mood, &full, columns.into(), pictures)
            .or_else(|| beside_owl(mood, &compact, columns.into(), pictures))
            .map(|lines| lines.join("\n"))
    };
    if rows < 12 || draw(Mood::Awake).is_none() {
        eprintln!("{}\n", small_owl(Mood::Awake, &compact, columns.into()).join("\n"));
        return;
    }
    let height = OWL.len() / 2;
    for (mood, milliseconds) in
        [(Mood::Asleep, 60), (Mood::Awake, 80), (Mood::Asleep, 40), (Mood::Awake, 0)]
    {
        if let Some(lines) = draw(mood) {
            eprintln!("{lines}");
            let _ = io::stderr().flush();
        }
        if milliseconds > 0 {
            sleep(Duration::from_millis(milliseconds));
            let _ = stderr.move_cursor_up(height);
        }
    }
    eprintln!();
}

/// After an installation: a happy owl and what to try first.
pub fn celebrate() {
    let command = |text: &str| style(text.to_string()).color256(AMBER).to_string();
    let text = [
        style("Try this first:").bold().to_string(),
        String::new(),
        format!("{}   say it to your agent before a commit", command("explain-back quick  ")),
        format!("{}   see what is installed", command("own-your-code status")),
    ];
    let stderr = Term::stderr();
    let pictures = has_pictures_on(&stderr, console::colors_enabled_stderr());
    if let Some(lines) = beside_owl(Mood::Happy, &text, stderr.size().1.into(), pictures) {
        eprintln!("\n{}", lines.join("\n"));
    }
}

/// The top of `own-your-code status`, only for people. Scripts get plain lines.
pub fn status_header(text: &[String]) -> Vec<String> {
    let stdout = Term::stdout();
    let owl = if io::stdout().is_terminal() {
        let pictures = has_pictures_on(&stdout, console::colors_enabled());
        beside_owl(Mood::Awake, text, stdout.size().1.into(), pictures)
    } else {
        None
    };
    owl.unwrap_or_else(|| text.to_vec())
}

/// The state of an agent in `own-your-code status`.
pub fn state(state: &str) -> String {
    let colour = if state.starts_with("installed") {
        GREEN
    } else if state.starts_with("found") {
        AMBER
    } else {
        GREY
    };
    style(state).color256(colour).to_string()
}

/// One line of the plan. The sign in front is green for new, red for removed, else amber.
pub fn change(line: &str) -> String {
    let (sign, change) = line.split_once(' ').unwrap_or(("", line));
    let colour = match sign {
        "+" => GREEN,
        "-" => RED,
        _ => AMBER,
    };
    format!("{} {change}", style(sign).color256(colour).bold())
}

/// The plan inside the frame of the menu.
pub fn show_plan(lines: &[String]) {
    let theme = Hoo;
    let submitted = ThemeState::Submit;
    let bar = theme.bar_color(&submitted).apply_to(symbols().bar);
    eprint!("{}", theme.format_header(&submitted, "This is what will change"));
    for line in lines {
        eprintln!("{bar}  {}", change(line));
    }
    eprintln!("{bar}");
}

/// The colours of `own-your-code --help`.
pub const fn help_styles() -> Styles {
    const fn colour(number: u8) -> HelpStyle {
        HelpStyle::new().fg_color(Some(Color::Ansi256(Ansi256Color(number))))
    }
    Styles::styled()
        .header(colour(AMBER).bold())
        .usage(colour(AMBER).bold())
        .literal(colour(VIOLET).bold())
        .placeholder(colour(GREY))
}

struct Symbols {
    start: &'static str,
    bar: &'static str,
    end: &'static str,
    active: &'static str,
    done: &'static str,
    cancelled: &'static str,
    pointer: &'static str,
    radio: [&'static str; 2],
    checkbox: [&'static str; 2],
    keys: &'static str,
}

/// Only characters that the usual terminal fonts have: Cascadia, Consolas, JetBrains Mono. In a font
/// without them, like JetBrains Mono for U+25FB and U+25FC, they become boxes with a question mark.
fn symbols() -> Symbols {
    if has_symbols() {
        Symbols {
            start: "╭",
            bar: "│",
            end: "╰",
            active: "●",
            done: "●",
            cancelled: "●",
            pointer: "›",
            radio: ["○", "●"],
            checkbox: ["□", "■"],
            keys: "arrows move · enter confirm · esc leave",
        }
    } else {
        Symbols {
            start: "+",
            bar: "|",
            end: "+",
            active: "*",
            done: "o",
            cancelled: "x",
            pointer: ">",
            radio: ["( )", "(*)"],
            checkbox: ["[ ]", "[+]"],
            keys: "arrows move, enter confirm, esc leave",
        }
    }
}

/// The menu in the colours of the owl.
pub struct Hoo;

/// Cuts what does not fit. The menu is drawn again after every key, so no line of it may wrap.
fn one_line(text: &str) -> String {
    truncate_str(text, Term::stderr().size().1.into(), "...").into_owned()
}

/// Breaks a long text into lines that are easy to read, with `indent` spaces before all but the
/// first.
pub fn wrap(text: &str, indent: usize) -> String {
    let width = usize::from(Term::stdout().size().1).min(100);
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line)
                if indent + measure_text_width(line) + 1 + measure_text_width(word) <= width =>
            {
                *line += &format!(" {word}");
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines.join(&format!("\n{}", " ".repeat(indent)))
}

fn is_open(state: &ThemeState) -> bool {
    matches!(state, ThemeState::Active | ThemeState::Error(_))
}

impl Hoo {
    fn item(
        &self,
        state: &ThemeState,
        is_here: bool,
        sign: &str,
        label: &str,
        hint: &str,
    ) -> String {
        let bar = self.bar_color(state).apply_to(symbols().bar);
        if !is_open(state) {
            return format!("{bar}  {}\n", style(label).color256(GREY));
        }
        let pointer = if is_here { symbols().pointer } else { " " };
        let pointer = style(pointer).color256(VIOLET).bold();
        let hint = if is_here && !hint.is_empty() { format!("({hint})") } else { String::new() };
        format!("{bar}{pointer} {sign} {label} {}\n", style(hint).color256(GREY))
    }

    fn label(&self, text: &str, is_here: bool, is_chosen: bool) -> String {
        match (is_here, is_chosen) {
            (true, _) => style(text).color256(AMBER).bold(),
            (false, true) => style(text),
            (false, false) => style(text).color256(GREY),
        }
        .to_string()
    }
}

impl Theme for Hoo {
    fn bar_color(&self, state: &ThemeState) -> Style {
        Style::new().color256(match state {
            ThemeState::Active => VIOLET,
            ThemeState::Cancel => RED,
            ThemeState::Submit => GREY,
            ThemeState::Error(_) => AMBER,
        })
    }

    fn state_symbol(&self, state: &ThemeState) -> String {
        let symbols = symbols();
        let (symbol, colour) = match state {
            ThemeState::Active | ThemeState::Error(_) => (symbols.active, AMBER),
            ThemeState::Submit => (symbols.done, GREEN),
            ThemeState::Cancel => (symbols.cancelled, RED),
        };
        style(symbol).color256(colour).to_string()
    }

    fn format_intro(&self, title: &str) -> String {
        let colour = self.bar_color(&ThemeState::Submit);
        let symbols = symbols();
        format!("{}  {title}\n{}\n", colour.apply_to(symbols.start), colour.apply_to(symbols.bar))
    }

    fn format_outro(&self, message: &str) -> String {
        let colour = self.bar_color(&ThemeState::Submit);
        format!("{}  {message}\n", colour.apply_to(symbols().end))
    }

    fn format_header(&self, state: &ThemeState, prompt: &str) -> String {
        let line = format!("{}  {}", self.state_symbol(state), style(prompt).bold());
        one_line(&line) + "\n"
    }

    fn format_footer_with_message(&self, state: &ThemeState, message: &str) -> String {
        let symbols = symbols();
        let colour = self.bar_color(state);
        let end = colour.apply_to(symbols.end);
        match state {
            ThemeState::Submit => format!("{}\n", colour.apply_to(symbols.bar)),
            ThemeState::Cancel => format!("{end}  {}\n", Mood::Asleep.face()),
            ThemeState::Error(problem) => format!("{end}  {problem}\n"),
            ThemeState::Active => {
                let room = usize::from(Term::stderr().size().1).saturating_sub(4);
                let space = if message.is_empty() { "" } else { "  " };
                let width = measure_text_width(message) + space.len();
                let keys = if width + measure_text_width(symbols.keys) <= room {
                    symbols.keys
                } else {
                    ""
                };
                one_line(&format!("{end}  {message}{space}{}", style(keys).color256(GREY))) + "\n"
            }
        }
    }

    fn format_select_item(
        &self,
        state: &ThemeState,
        selected: bool,
        label: &str,
        hint: &str,
    ) -> String {
        if !is_open(state) && !selected {
            return String::new();
        }
        let sign = style(symbols().radio[usize::from(selected)]);
        let sign = sign.color256(if selected { AMBER } else { GREY }).to_string();
        let label =
            if is_open(state) { self.label(label, selected, selected) } else { label.into() };
        self.item(state, selected, &sign, &label, hint)
    }

    fn format_multiselect_item(
        &self,
        state: &ThemeState,
        selected: bool,
        active: bool,
        label: &str,
        hint: &str,
    ) -> String {
        if !is_open(state) && !selected {
            return String::new();
        }
        let sign = style(symbols().checkbox[usize::from(selected)]);
        let sign = sign.color256(if selected { GREEN } else { GREY }).to_string();
        let label = if is_open(state) { self.label(label, active, selected) } else { label.into() };
        self.item(state, active, &sign, &label, hint)
    }

    fn format_confirm(&self, state: &ThemeState, confirm: bool) -> String {
        let bar = self.bar_color(state).apply_to(symbols().bar);
        if !is_open(state) {
            return format!(
                "{bar}  {}\n",
                style(if confirm { "Yes" } else { "No" }).color256(GREY)
            );
        }
        let option = |text: &str, is_here: bool| {
            let sign = style(symbols().radio[usize::from(is_here)]);
            let sign = sign.color256(if is_here { AMBER } else { GREY });
            format!("{sign} {}", self.label(text, is_here, is_here))
        };
        format!("{bar}  {}   {}\n", option("Yes", confirm), option("No", !confirm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_is_a_rectangle() {
        for mood in [Mood::Awake, Mood::Asleep, Mood::Happy] {
            for row in mood.picture() {
                assert_eq!(row.len(), OWL[0].len(), "{row}");
            }
        }
        let name = name_in_pixels();
        assert!(name.iter().all(|row| row.len() == name[0].len()), "{name:#?}");
    }

    #[test]
    fn two_pixels_become_one_character() {
        let red = |pixel: char, _| (pixel == '#').then_some((255, 0, 0));
        let lines = draw(&["##..", "#.#."], true, red);
        assert_eq!(console::strip_ansi_codes(&lines[0]), "▀▀▄ ");
        // An odd number of rows has nothing below the last one.
        assert_eq!(console::strip_ansi_codes(&draw(&["#"], true, red)[0]), "▀");
    }

    #[test]
    fn a_terminal_with_256_colours_gets_the_nearest_one() {
        assert_eq!(code((255, 255, 255), false), "5;231");
        assert_eq!(code((0, 0, 0), false), "5;16");
        assert_eq!(code((255, 0, 0), false), "5;196");
        assert_eq!(code((1, 2, 3), true), "2;1;2;3");
    }
}
