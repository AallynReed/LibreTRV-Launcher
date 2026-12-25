//! Colours, type and the styles of the window's few controls.

use iced::border::Radius;
use iced::font::Weight;
use iced::widget::{button, checkbox, container, progress_bar, scrollable, text, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, theme::Palette};

const fn hex(rgb: u32) -> Color {
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const GROUND: Color = hex(0x101a16);
pub const PANEL: Color = hex(0x18251f);
pub const FIELD: Color = hex(0x0c1411);
pub const INK: Color = hex(0xe5ede6);
pub const INK_2: Color = hex(0xa3b5a9);
pub const LINE: Color = hex(0x2b3d34);
pub const EDGE: Color = hex(0x698274);
pub const BOARD: Color = hex(0x16382d);
pub const BOARD_HOVER: Color = hex(0x205544);
pub const LAMP: Color = hex(0xf3b63a);
pub const LAMP_HOVER: Color = hex(0xffcb5e);
pub const LAMP_INK: Color = hex(0x1c1a08);
pub const LINK: Color = hex(0x93d3b4);
pub const BAD: Color = hex(0xf2a79c);
pub const LIT: Color = hex(0x3a3216);

const ROUND: f32 = 4.0;

pub const FONT: Font = Font::with_name("Segoe UI");

pub fn theme() -> Theme {
    let palette = Palette {
        background: GROUND,
        text: INK,
        primary: LAMP,
        success: LINK,
        warning: LAMP,
        danger: BAD,
    };
    Theme::custom("LibreTRV", palette)
}

pub fn words<'a>(words: impl text::IntoFragment<'a>, size: f32, colour: Color) -> text::Text<'a> {
    text(words).size(size).color(colour).line_height(1.4)
}

pub fn strong<'a>(words: impl text::IntoFragment<'a>, size: f32) -> text::Text<'a> {
    let font = Font { weight: Weight::Semibold, ..FONT };
    text(words).size(size).font(font).line_height(1.3)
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
pub fn main_button(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active | button::Status::Pressed => {
            pressed(LAMP, LAMP_INK, edge(LAMP, 0.0))
        }
        button::Status::Hovered => pressed(LAMP_HOVER, LAMP_INK, edge(LAMP, 0.0)),
        button::Status::Disabled => pressed(PANEL, INK_2, edge(LINE, 1.0)),
    }
}

pub fn plain_button(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => pressed(BOARD, INK, edge(LINE, 1.0)),
        button::Status::Hovered => pressed(BOARD_HOVER, INK, edge(EDGE, 1.0)),
        button::Status::Pressed => pressed(BOARD_HOVER, INK, edge(LAMP, 1.0)),
        button::Status::Disabled => pressed(PANEL, EDGE, edge(LINE, 1.0)),
    }
}

pub fn link(_: &Theme, status: button::Status) -> button::Style {
    let ink = match status {
        button::Status::Hovered | button::Status::Pressed => INK,
        button::Status::Active => LINK,
        button::Status::Disabled => EDGE,
    };
    pressed(Color::TRANSPARENT, ink, Border::default())
}

/// A tab, lit when it is the one shown.
pub fn tab(shown: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| match status {
        _ if shown => pressed(BOARD, INK, edge(LINE, 1.0)),
        button::Status::Hovered | button::Status::Pressed => {
            pressed(Color::TRANSPARENT, INK, edge(LINE, 1.0))
        }
        _ => pressed(Color::TRANSPARENT, INK_2, edge(Color::TRANSPARENT, 1.0)),
    }
}

pub fn card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: edge(LINE, 1.0),
        ..container::Style::default()
    }
}

pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    let hot = matches!(
        status,
        scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. }
            | scrollable::Status::Dragged { is_vertical_scrollbar_dragged: true, .. }
    );
    style.vertical_rail.background = Some(Background::Color(FIELD));
    style.vertical_rail.scroller.background = Background::Color(if hot { INK_2 } else { EDGE });
    style
}

pub fn field(_: &Theme, status: text_input::Status) -> text_input::Style {
    let border = match status {
        text_input::Status::Focused { .. } => edge(LAMP, 2.0),
        text_input::Status::Hovered => edge(INK_2, 1.0),
        text_input::Status::Active => edge(EDGE, 1.0),
        text_input::Status::Disabled => edge(LINE, 1.0),
    };
    text_input::Style {
        background: Background::Color(FIELD),
        border,
        icon: INK_2,
        placeholder: INK_2,
        value: INK,
        selection: Color { a: 0.4, ..LINK },
    }
}

pub fn check(_: &Theme, status: checkbox::Status) -> checkbox::Style {
    let (checked, hot) = match status {
        checkbox::Status::Active { is_checked } | checkbox::Status::Disabled { is_checked } => {
            (is_checked, false)
        }
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
    };
    checkbox::Style {
        background: Background::Color(if checked { LAMP } else { FIELD }),
        icon_color: LAMP_INK,
        border: edge(if hot { INK } else { EDGE }, 1.0),
        text_color: Some(INK),
    }
}

pub fn bar(_: &Theme) -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(FIELD),
        bar: Background::Color(LAMP),
        border: edge(LINE, 1.0),
    }
}

pub fn filled(colour: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(colour)),
        ..container::Style::default()
    }
}

pub fn dialog(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: Border { color: LINE, width: 1.0, radius: Radius::from(6.0) },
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

/// The window's icon: a lamp on a green board, as `assets/icon.ico` has it.
pub fn icon() -> Option<iced::window::Icon> {
    const SIDE: u32 = 64;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let corner = x.min(SIDE - 1 - x) + y.min(SIDE - 1 - y) < 6;
            let block = (18..46).contains(&x) && (18..46).contains(&y);
            let shade = block && (x >= 38 || y >= 38);
            let colour = match () {
                () if corner => Color::TRANSPARENT,
                () if shade => hex(0xc98d1e),
                () if block => LAMP,
                () => BOARD_HOVER,
            };
            rgba.extend(colour.into_rgba8());
        }
    }
    iced::window::icon::from_rgba(rgba, SIDE, SIDE).ok()
}

/// `bytes` as a player reads a download's size.
pub fn size(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    match mib {
        mib if mib >= 1024.0 => format!("{:.1} GB", mib / 1024.0),
        mib if mib >= 10.0 => format!("{mib:.0} MB"),
        mib => format!("{mib:.1} MB"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
