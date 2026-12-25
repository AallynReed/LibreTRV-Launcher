//! What a season puts on the board and over the banner: land of blocks, and slow snow or leaves.
//! It moves with a few frames a second, and only while it is told to.

use std::time::{Duration, Instant};

use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, layout, mouse, renderer};
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, window};

use crate::look::mix;
use crate::seasons::{Falls, Season};

const FRAME: Duration = Duration::from_millis(80);
const PIECES: u32 = 64;
/// The width of a block of land.
const BLOCK: f32 = 40.0;

pub struct Scene {
    season: &'static Season,
    /// Whether the land has hills; over a picture it is a low strip.
    hills: bool,
    light: bool,
    moves: bool,
}

/// The scene of `season`, which `moves` or stands still.
pub fn scene<'a, Message: 'a>(
    season: &'static Season,
    hills: bool,
    light: bool,
    moves: bool,
) -> Element<'a, Message> {
    Element::new(Scene { season, hills, light, moves })
}

#[derive(Default)]
struct State {
    /// How long it has moved, in seconds, and when that was last counted.
    moved: f32,
    last: Option<Instant>,
}

/// A number from 0 to 1 that is always the same for `n`.
fn chance(n: u32) -> f32 {
    let mut n = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    n = (n ^ (n >> 15)).wrapping_mul(0x85eb_ca6b);
    ((n ^ (n >> 13)) & 0xffff) as f32 / 65_535.0
}

/// Where the piece `n` is after `moved` seconds, and how large.
fn piece(falls: &Falls, n: u32, moved: f32, bounds: Rectangle) -> Rectangle {
    let own = |k| chance(n * 4 + k);
    let size = falls.size * (0.6 + 0.7 * own(0));
    let speed = falls.speed * (0.6 + 0.8 * own(1));
    let way = bounds.height + size;
    let down = (own(2) * way + moved * speed) % way;
    let sway = (moved * 0.6 + own(3) * std::f32::consts::TAU).sin() * falls.sway;
    let across = (own(3) * bounds.width + sway).rem_euclid(bounds.width);
    Rectangle::new(
        iced::Point::new((bounds.x + across).round(), (bounds.y + down - size).round()),
        Size::new(size.round(), size.round()),
    )
}

impl<Message> Widget<Message, Theme, Renderer> for Scene {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else { return };
        let state = tree.state.downcast_mut::<State>();
        if !self.moves || self.season.falls.is_none() {
            state.last = None;
            return;
        }
        if let Some(last) = state.last {
            // After a pause it goes on from where it was.
            state.moved += now.duration_since(last).min(2 * FRAME).as_secs_f32();
        }
        state.last = Some(*now);
        shell.request_redraw_at(*now + FRAME);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let block = |renderer: &mut Renderer, bounds, colour: Color| {
            renderer.fill_quad(renderer::Quad { bounds, ..renderer::Quad::default() }, colour);
        };
        renderer.with_layer(bounds, |renderer| {
            {
                // Over a picture the land is lit as the picture is.
                let dim = match (self.light, self.hills) {
                    (true, _) => 0.0,
                    (false, true) => 0.45,
                    (false, false) => 0.12,
                };
                let night = |colour| mix(colour, Color::BLACK, dim);
                let columns = (bounds.width / BLOCK).ceil() as u32;
                for n in 0..columns {
                    // Two slow waves make hills, which end on whole steps.
                    let at = n as f32;
                    let hill = (at * 0.42).sin() + (at * 0.17 + 1.0).sin();
                    let (height, top, under) = match self.hills {
                        true => (34.0 + (hill * 1.5).round() * 8.0, 8.0, 12.0),
                        false => (22.0 + hill.round() * 6.0, 6.0, 5.0),
                    };
                    let layers = [(0.0, top), (top, under), (top + under, height)];
                    for ((from, tall), colour) in layers.into_iter().zip(self.season.land) {
                        let part = Rectangle {
                            x: bounds.x + at * BLOCK,
                            y: bounds.y + bounds.height - height + from,
                            width: BLOCK,
                            height: tall,
                        };
                        let shade = mix(night(colour), Color::BLACK, 0.06 * chance(n));
                        block(renderer, part, shade);
                    }
                }
            }
            if let Some(falls) = &self.season.falls {
                let moved = tree.state.downcast_ref::<State>().moved;
                for n in 0..PIECES {
                    let colour = falls.colours[n as usize % falls.colours.len()];
                    let colour = Color { a: 0.75 + 0.25 * chance(n + 900), ..colour };
                    block(renderer, piece(falls, n, moved, bounds), colour);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::tests::Window;
    use crate::look;
    use crate::seasons::ALL;

    #[test]
    fn it_moves_only_when_told_to() {
        let size = Size::new(400.0, 200.0);
        let theme = look::theme(&look::DARK);
        let frames = |moves| {
            let mut window = Window::<()>::new(scene(&ALL[0], true, false, moves), size);
            let first = window.picture(&theme);
            let next = window.next_frame();
            std::thread::sleep(3 * FRAME);
            (next, first == window.picture(&theme))
        };
        assert_eq!(frames(false), (false, true));
        assert_eq!(frames(true), (true, false));
    }

    #[test]
    #[ignore = "a measurement, not a check"]
    fn a_frame_costs_little() {
        let mut window =
            Window::<()>::new(scene(&ALL[0], true, false, true), Size::new(1000.0, 316.0));
        let theme = look::theme(&look::DARK);
        window.picture(&theme);
        let since = Instant::now();
        (0..50).for_each(|_| drop(window.picture(&theme)));
        println!("{:?} for a frame that draws everything", since.elapsed() / 50);
    }

    #[test]
    fn pieces_stay_over_the_banner() {
        let bounds = Rectangle::new(iced::Point::new(10.0, 48.0), Size::new(900.0, 300.0));
        for season in ALL.iter().filter(|season| season.falls.is_some()) {
            let falls = season.falls.unwrap();
            for n in 0..PIECES {
                for moved in [0.0, 7.3, 4000.0] {
                    let at = piece(&falls, n, moved, bounds);
                    assert!(at.x >= 10.0 && at.x <= 910.0 && at.y >= 30.0 && at.y <= 349.0);
                }
            }
        }
    }
}
