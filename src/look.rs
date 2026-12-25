//! Colours, type and the styles of the window's few controls.

use iced::border::Radius;
use iced::font::Weight;
use iced::theme::palette::{Extended, Pair};
use iced::widget::{
    button, checkbox, container, progress_bar, scrollable, text, text_editor, text_input,
};
use iced::{Background, Border, Color, Font, Shadow, Theme, theme::Palette};

use crate::texts;

pub const fn hex(rgb: u32) -> Color {
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// `a`, and `b` for the `part` of it from 0 to 1.
pub fn mix(a: Color, b: Color, part: f32) -> Color {
    let one = |a: f32, b: f32| a + (b - a) * part;
    Color { r: one(a.r, b.r), g: one(a.g, b.g), b: one(a.b, b.b), a: a.a }
}

/// How well one colour is seen on the other, from 1 to 21.
pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.relative_luminance() + 0.05, b.relative_luminance() + 0.05);
    a.max(b) / a.min(b)
}

/// The colours of a look, by what they are for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colours {
    pub ground: Color,
    pub panel: Color,
    pub field: Color,
    pub ink: Color,
    pub ink_2: Color,
    pub line: Color,
    pub edge: Color,
    pub board: Color,
    pub board_hover: Color,
    pub lamp: Color,
    pub lamp_hover: Color,
    pub lamp_ink: Color,
    /// The lamp's colour for words and thin lines.
    pub mark: Color,
    pub link: Color,
    pub bad: Color,
    pub lit: Color,
}

pub const DARK: Colours = Colours {
    ground: hex(0x101a16),
    panel: hex(0x18251f),
    field: hex(0x0c1411),
    ink: hex(0xe5ede6),
    ink_2: hex(0xa3b5a9),
    line: hex(0x2b3d34),
    edge: hex(0x698274),
    board: hex(0x16382d),
    board_hover: hex(0x205544),
    lamp: hex(0xf3b63a),
    lamp_hover: hex(0xffcb5e),
    lamp_ink: hex(0x1c1a08),
    mark: hex(0xf3b63a),
    link: hex(0x93d3b4),
    bad: hex(0xf2a79c),
    lit: hex(0x3a3216),
};

pub const LIGHT: Colours = Colours {
    ground: hex(0xf3f6f2),
    panel: hex(0xe6ede6),
    field: hex(0xffffff),
    ink: hex(0x15211b),
    ink_2: hex(0x46584e),
    line: hex(0xc2cfc5),
    edge: hex(0x6b7f73),
    board: hex(0xcfe5d9),
    board_hover: hex(0xb8d8c7),
    lamp: hex(0xf3b63a),
    lamp_hover: hex(0xffcb5e),
    lamp_ink: hex(0x1c1a08),
    mark: hex(0x7a5000),
    link: hex(0x11603f),
    bad: hex(0x9e2a1c),
    lit: hex(0xfbeec4),
};

/// What a colour is for; the theme in use says which one that is.
pub type Role = fn(&Colours) -> Color;

pub const GROUND: Role = |colours| colours.ground;
pub const PANEL: Role = |colours| colours.panel;
pub const FIELD: Role = |colours| colours.field;
pub const INK: Role = |colours| colours.ink;
pub const INK_2: Role = |colours| colours.ink_2;
pub const BOARD: Role = |colours| colours.board;
pub const MARK: Role = |colours| colours.mark;
pub const BAD: Role = |colours| colours.bad;
pub const LIT: Role = |colours| colours.lit;

const ROUND: f32 = 4.0;

pub const FONT: Font = Font::with_name("Segoe UI");

/// The font of the language that is spoken.
pub fn font() -> Font {
    Font::with_name(texts::language().font())
}

/// Words in that font. A word that is wider than its place breaks instead of being cut.
pub fn label<'a>(words: impl text::IntoFragment<'a>) -> text::Text<'a> {
    iced::widget::text(words).font(font()).wrapping(text::Wrapping::WordOrGlyph)
}

/// A theme with `colours`, which [`of`] reads back in the styles.
pub fn theme(colours: &Colours) -> Theme {
    let palette = Palette {
        background: colours.ground,
        text: colours.ink,
        primary: colours.lamp,
        success: colours.link,
        warning: colours.lamp,
        danger: colours.bad,
    };
    Theme::custom_with_fn("LibreTRV", palette, |palette| {
        let mut all = Extended::generate(palette);
        let pair = |color, text| Pair { color, text };
        all.background.base = pair(colours.ground, colours.ink);
        all.background.weakest = pair(colours.panel, colours.ink_2);
        all.background.weaker = pair(colours.field, colours.line);
        all.background.weak = pair(colours.board, colours.edge);
        all.background.neutral = pair(colours.board_hover, colours.bad);
        all.background.strong = pair(colours.lit, colours.link);
        all.primary.base = pair(colours.lamp, colours.lamp_ink);
        all.primary.strong = pair(colours.lamp_hover, colours.mark);
        all
    })
}

/// The colours that [`theme`] put in `theme`.
fn of(theme: &Theme) -> Colours {
    let all = theme.extended_palette();
    let (back, primary) = (&all.background, &all.primary);
    Colours {
        ground: back.base.color,
        ink: back.base.text,
        panel: back.weakest.color,
        ink_2: back.weakest.text,
        field: back.weaker.color,
        line: back.weaker.text,
        board: back.weak.color,
        edge: back.weak.text,
        board_hover: back.neutral.color,
        bad: back.neutral.text,
        lit: back.strong.color,
        link: back.strong.text,
        lamp: primary.base.color,
        lamp_ink: primary.base.text,
        lamp_hover: primary.strong.color,
        mark: primary.strong.text,
    }
}

pub fn ink(role: Role) -> impl Fn(&Theme) -> text::Style {
    move |theme| text::Style { color: Some(role(&of(theme))) }
}

pub fn words<'a>(words: impl text::IntoFragment<'a>, size: f32, colour: Role) -> text::Text<'a> {
    label(words).size(size).style(ink(colour)).line_height(1.4)
}

/// The ring around what the keyboard presses, and the one that sets it off from a picture.
pub fn ring(theme: &Theme) -> (Border, Border) {
    let c = of(theme);
    (edge(c.ink, 2.0), edge(c.ground, 3.0))
}

pub fn strong<'a>(words: impl text::IntoFragment<'a>, size: f32) -> text::Text<'a> {
    let font = Font { weight: Weight::Semibold, ..font() };
    label(words).size(size).font(font).line_height(1.3)
}

fn edge(colour: Color, width: f32) -> Border {
    Border { color: colour, width, radius: Radius::from(ROUND) }
}

fn pressed(fill: Color, ink: Color, border: Border) -> button::Style {
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: ink,
        border,
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The window's one main button.
pub fn main_button(theme: &Theme, status: button::Status) -> button::Style {
    let c = of(theme);
    match status {
        button::Status::Active | button::Status::Pressed => {
            pressed(c.lamp, c.lamp_ink, edge(c.lamp, 0.0))
        }
        button::Status::Hovered => pressed(c.lamp_hover, c.lamp_ink, edge(c.lamp, 0.0)),
        button::Status::Disabled => pressed(c.panel, c.ink_2, edge(c.line, 1.0)),
    }
}

pub fn plain_button(theme: &Theme, status: button::Status) -> button::Style {
    let c = of(theme);
    match status {
        button::Status::Active => pressed(c.board, c.ink, edge(c.line, 1.0)),
        button::Status::Hovered => pressed(c.board_hover, c.ink, edge(c.edge, 1.0)),
        button::Status::Pressed => pressed(c.board_hover, c.ink, edge(c.mark, 1.0)),
        button::Status::Disabled => pressed(c.panel, c.edge, edge(c.line, 1.0)),
    }
}

pub fn link(theme: &Theme, status: button::Status) -> button::Style {
    let c = of(theme);
    let ink = match status {
        button::Status::Hovered | button::Status::Pressed => c.ink,
        button::Status::Active => c.link,
        button::Status::Disabled => c.edge,
    };
    pressed(Color::TRANSPARENT, ink, Border::default())
}

/// A tab, lit when it is the one shown.
pub fn tab(shown: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let c = of(theme);
        match status {
            _ if shown => pressed(c.board, c.ink, edge(c.line, 1.0)),
            button::Status::Hovered | button::Status::Pressed => {
                pressed(Color::TRANSPARENT, c.ink, edge(c.line, 1.0))
            }
            button::Status::Disabled => {
                pressed(Color::TRANSPARENT, c.edge, edge(Color::TRANSPARENT, 1.0))
            }
            _ => pressed(Color::TRANSPARENT, c.ink_2, edge(Color::TRANSPARENT, 1.0)),
        }
    }
}

pub fn card(theme: &Theme) -> container::Style {
    let c = of(theme);
    container::Style {
        background: Some(Background::Color(c.panel)),
        border: edge(c.line, 1.0),
        ..container::Style::default()
    }
}

pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let c = of(theme);
    let mut style = scrollable::default(theme, status);
    let hot = matches!(
        status,
        scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. }
            | scrollable::Status::Dragged { is_vertical_scrollbar_dragged: true, .. }
    );
    style.vertical_rail.background = Some(Background::Color(c.field));
    style.vertical_rail.scroller.background = Background::Color(if hot { c.ink_2 } else { c.edge });
    style
}

pub fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let c = of(theme);
    let border = match status {
        text_input::Status::Focused { .. } => edge(c.mark, 2.0),
        text_input::Status::Hovered => edge(c.ink_2, 1.0),
        text_input::Status::Active => edge(c.edge, 1.0),
        text_input::Status::Disabled => edge(c.line, 1.0),
    };
    text_input::Style {
        background: Background::Color(c.field),
        border,
        icon: c.ink_2,
        placeholder: c.ink_2,
        value: c.ink,
        selection: Color { a: 0.4, ..c.link },
    }
}

pub fn editor(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let status = match status {
        text_editor::Status::Focused { is_hovered } => text_input::Status::Focused { is_hovered },
        text_editor::Status::Hovered => text_input::Status::Hovered,
        text_editor::Status::Active => text_input::Status::Active,
        text_editor::Status::Disabled => text_input::Status::Disabled,
    };
    let text_input::Style { background, border, placeholder, value, selection, .. } =
        field(theme, status);
    text_editor::Style { background, border, placeholder, value, selection }
}

pub fn check(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let c = of(theme);
    let (checked, hot) = match status {
        checkbox::Status::Active { is_checked } | checkbox::Status::Disabled { is_checked } => {
            (is_checked, false)
        }
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
    };
    checkbox::Style {
        background: Background::Color(if checked { c.lamp } else { c.field }),
        icon_color: c.lamp_ink,
        border: edge(if hot { c.ink } else { c.edge }, 1.0),
        text_color: Some(c.ink),
    }
}

pub fn bar(theme: &Theme) -> progress_bar::Style {
    let c = of(theme);
    progress_bar::Style {
        background: Background::Color(c.field),
        bar: Background::Color(c.lamp),
        border: edge(c.line, 1.0),
    }
}

pub fn filled(role: Role) -> impl Fn(&Theme) -> container::Style {
    move |theme| painted(role(&of(theme)))
}

/// A part in `colour`, whatever the theme.
pub fn painted(colour: Color) -> container::Style {
    container::Style { background: Some(Background::Color(colour)), ..container::Style::default() }
}

pub fn dialog(theme: &Theme) -> container::Style {
    let c = of(theme);
    container::Style {
        background: Some(Background::Color(c.panel)),
        border: Border { color: c.line, width: 1.0, radius: Radius::from(6.0) },
        ..container::Style::default()
    }
}

/// A picture as the window draws it, none when `bytes` are not one.
pub fn picture(bytes: &[u8]) -> Option<iced::widget::image::Handle> {
    shrunk(bytes, 1920, 1080)
}

/// A picture for a list.
pub fn small_picture(bytes: &[u8]) -> Option<iced::widget::image::Handle> {
    shrunk(bytes, 192, 108)
}

/// `words` cut to `most` characters at a space.
pub fn short(words: &str, most: usize) -> String {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(most) {
        None => words,
        Some((end, _)) => {
            let cut = words[..end].rsplit_once(' ').map_or(&words[..end], |(cut, _)| cut);
            format!("{}...", cut.trim_end_matches(['.', ',', ';', ':']))
        }
    }
}

fn shrunk(bytes: &[u8], wide: u32, high: u32) -> Option<iced::widget::image::Handle> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let picture = reader.with_guessed_format().ok()?.decode().ok()?;
    let large = picture.width() > wide || picture.height() > high;
    let picture = if large { picture.thumbnail(wide, high) } else { picture };
    let pixels = picture.to_rgba8();
    let (width, height) = pixels.dimensions();
    Some(iced::widget::image::Handle::from_rgba(width, height, pixels.into_raw()))
}

/// The window's icon, as `assets/icon.ico` has it.
pub fn icon() -> Option<iced::window::Icon> {
    let picture = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
    let (width, height) = picture.dimensions();
    iced::window::icon::from_rgba(picture.into_raw(), width, height).ok()
}

/// `bytes` as a player reads a download's size.
pub fn size(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    let tenths = |size: f64| format!("{size:.1}").replace('.', t!("look.point"));
    match mib {
        mib if mib >= 1024.0 => t!("look.gb", size = tenths(mib / 1024.0)),
        mib if mib >= 10.0 => t!("look.mb", size = format!("{mib:.0}")),
        mib => t!("look.mb", size = tenths(mib)),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn a_theme_keeps_every_colour() {
        for colours in [DARK, LIGHT] {
            assert_eq!(of(&theme(&colours)), colours);
        }
    }

    /// Every colour of words on every colour that they stand on.
    pub fn assert_readable(c: &Colours, which: &str) {
        let grounds = [c.ground, c.panel, c.board, c.board_hover, c.lit, c.field];
        let words = [
            ("ink", c.ink, &grounds[..]),
            ("ink_2", c.ink_2, &[c.ground, c.panel, c.field]),
            ("link", c.link, &[c.ground, c.panel]),
            ("bad", c.bad, &[c.ground, c.panel]),
            ("mark", c.mark, &[c.ground, c.panel]),
            ("lamp_ink", c.lamp_ink, &[c.lamp, c.lamp_hover]),
        ];
        for (name, ink, grounds) in words {
            for (at, ground) in grounds.iter().enumerate() {
                let contrast = contrast(ink, *ground);
                assert!(contrast >= 4.5, "{which}: {name} on ground {at} has {contrast:.2}");
            }
        }
        for (name, line) in [("edge", c.edge), ("mark", c.mark), ("ink", c.ink)] {
            for ground in [c.ground, c.panel, c.field] {
                let contrast = contrast(line, ground);
                assert!(contrast >= 3.0, "{which}: the line {name} has {contrast:.2}");
            }
        }
    }

    #[test]
    fn words_are_readable() {
        assert_readable(&DARK, "dark");
        assert_readable(&LIGHT, "light");
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(size(1_648_896_278), "1.5 GB");
        assert_eq!(size(25 * 1024 * 1024), "25 MB");
        assert_eq!(size(300 * 1024), "0.3 MB");
    }

    #[test]
    fn long_words_are_cut_at_a_space() {
        assert_eq!(short("A hat.", 10), "A hat.");
        assert_eq!(short("A hat, and\n more", 9), "A hat...");
    }

    #[test]
    fn what_is_no_picture_is_left_out() {
        assert!(picture(b"<html>").is_none() && picture(b"").is_none());
    }

    #[test]
    fn the_icon_is_whole() {
        assert!(icon().is_some());
    }
}
