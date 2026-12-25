//! The looks of the seasons and of the game's events, by the names that the website has for them.

use chrono::{DateTime, Datelike, TimeDelta, Utc};
use iced::Color;
use serde::{Deserialize, Serialize};

use crate::look::{Colours, DARK, LIGHT, contrast, hex, mix};

/// What falls over the banner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Falls {
    pub colours: [Color; 3],
    /// How large a piece is, how fast it falls, in pixels a second, and how far it sways.
    pub size: f32,
    pub speed: f32,
    pub sway: f32,
}

const SNOW: Option<Falls> = falls([0xffffff, 0xf4f8fb, 0xffffff], 7.0, 24.0, 12.0);
const PETALS: Option<Falls> = falls([0xf0b4c8, 0xf8d3df, 0xe59ab4], 7.0, 26.0, 26.0);
const LEAVES: Option<Falls> = falls([0xb8452f, 0xcf6a35, 0xdd9145], 8.0, 30.0, 30.0);
const HEARTS: Option<Falls> = falls([0xf58ac9, 0xffb5dd, 0xe86bb4], 7.0, 22.0, 14.0);

const fn falls(colours: [u32; 3], size: f32, speed: f32, sway: f32) -> Option<Falls> {
    let [a, b, c] = colours;
    Some(Falls { colours: [hex(a), hex(b), hex(c)], size, speed, sway })
}

#[derive(Debug, PartialEq)]
pub struct Season {
    pub key: &'static str,
    /// The main button's colour.
    lamp: u32,
    /// The board behind the banner, in the dark and in the light.
    board: (u32, u32),
    /// The blocks of land on the board, from the top one down.
    pub land: [Color; 3],
    pub falls: Option<Falls>,
}

const fn season(
    key: &'static str,
    lamp: u32,
    board: (u32, u32),
    land: [u32; 3],
    falls: Option<Falls>,
) -> Season {
    let land = [hex(land[0]), hex(land[1]), hex(land[2])];
    Season { key, lamp, board, land, falls }
}

const SNOWY: [u32; 3] = [0xb4cfe0, 0xa3c0d4, 0x8dacc3];
const GRASS: [u32; 3] = [0x86bd74, 0x6fa55f, 0x9b7f60];
const SAGE: [u32; 3] = [0xa5ab7e, 0x8f9268, 0x8a6a4c];
const BEACH: [u32; 3] = [0xefdeb8, 0xdcc398, 0xc7ab7d];

pub const ALL: [Season; 14] = [
    season("winter", 0x8ec9ea, (0x1b3346, 0xcfe2ee), SNOWY, SNOW),
    season("spring", 0xf0a3bf, (0x1f3d2a, 0xd3ead0), GRASS, PETALS),
    season("summer", 0xf7c948, (0x114049, 0xc9ecec), BEACH, None),
    season("autumn", 0xe58a3c, (0x43291a, 0xf0dcc4), SAGE, LEAVES),
    season("renewus", 0xe2b35e, (0x1d3350, 0xd6e2ef), SNOWY, SNOW),
    season("lunar", 0xf2c14e, (0x5a1a1c, 0xf6d5cd), [0xa9b0a2, 0x8f978b, 0x7a8177], PETALS),
    season("hearts", 0xf58ac9, (0x47203c, 0xf8d6e8), [0x6b4c50, 0x5d4045, 0x53383d], HEARTS),
    season("qubeslick", 0x5fcf7a, (0x14452a, 0xc8e9cf), [0x69b083, 0x559a6f, 0x47855e], None),
    season("bunfest", 0xc7a5f0, (0x2f3657, 0xe2dcf6), GRASS, None),
    season("splendid", 0xff9a5c, (0x1b3b5c, 0xcfe5f4), BEACH, None),
    season("sunfest", 0xffcf3f, (0x5a3510, 0xfbe6b8), BEACH, None),
    season("shadowseve", 0xff8a2b, (0x2e1f45, 0xddd3ec), [0x9d92ab, 0x877b98, 0x5f5470], LEAVES),
    season("turkeytopia", 0xe0a13a, (0x4c1f17, 0xf2d8c9), [0xc99e66, 0xb08350, 0x94683c], LEAVES),
    season("snowfest", 0xf4dfae, (0x17402f, 0xd2e8dc), SNOWY, SNOW),
];

pub fn by_key(key: &str) -> Option<&'static Season> {
    ALL.iter().find(|season| season.key == key)
}

/// The season of the calendar. The game's day turns at 11:00 UTC.
pub fn of_the_year(now: DateTime<Utc>) -> &'static Season {
    let season = match (now - TimeDelta::hours(11)).month() {
        3..=5 => 1,
        6..=8 => 2,
        9..=11 => 3,
        _ => 0,
    };
    &ALL[season]
}

/// What the player picked in Settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Pick {
    /// The server's, or the season of the year.
    #[default]
    Automatic,
    Never,
    One(&'static Season),
}

const NEVER: &str = "none";

impl From<String> for Pick {
    fn from(key: String) -> Self {
        if key == NEVER { Self::Never } else { by_key(&key).map_or(Self::Automatic, Self::One) }
    }
}

impl From<Pick> for String {
    fn from(pick: Pick) -> Self {
        match pick {
            Pick::Automatic => "automatic",
            Pick::Never => NEVER,
            Pick::One(season) => season.key,
        }
        .into()
    }
}

impl Pick {
    /// The season to show, when the server names `server`.
    pub fn season(self, server: Option<&str>, now: DateTime<Utc>) -> Option<&'static Season> {
        match self {
            Self::Never => None,
            Self::One(season) => Some(season),
            Self::Automatic => Some(server.and_then(by_key).unwrap_or_else(|| of_the_year(now))),
        }
    }
}

impl Season {
    pub fn label(&self) -> &'static str {
        match self.key {
            "winter" => t!("seasons.winter"),
            "spring" => t!("seasons.spring"),
            "summer" => t!("seasons.summer"),
            "autumn" => t!("seasons.autumn"),
            "renewus" => t!("seasons.renewus"),
            "lunar" => t!("seasons.lunar"),
            "hearts" => t!("seasons.hearts"),
            "qubeslick" => t!("seasons.qubeslick"),
            "bunfest" => t!("seasons.bunfest"),
            "splendid" => t!("seasons.splendid"),
            "sunfest" => t!("seasons.sunfest"),
            "shadowseve" => t!("seasons.shadowseve"),
            "turkeytopia" => t!("seasons.turkeytopia"),
            _ => t!("seasons.snowfest"),
        }
    }

    /// This season's colours, made from its lamp and board and kept readable.
    pub fn colours(&self, light: bool) -> Colours {
        let base = if light { LIGHT } else { DARK };
        let lamp = hex(self.lamp);
        let board = hex(if light { self.board.1 } else { self.board.0 });
        let tint = |colour| mix(colour, board, if light { 0.2 } else { 0.14 });
        let (ground, panel, field) = (tint(base.ground), tint(base.panel), base.field);
        // On the way to the ink a colour becomes readable at some point.
        let on = |colour, grounds: &[Color], least: f32| {
            let steps = (0..=20).map(|step| mix(colour, base.ink, step as f32 / 20.0));
            let reads = |ink: &Color| grounds.iter().all(|at| contrast(*ink, *at) >= least);
            steps.into_iter().find(reads).unwrap_or(base.ink)
        };
        let back = [ground, panel, field];
        Colours {
            ground,
            panel,
            field,
            ink: base.ink,
            ink_2: on(tint(base.ink_2), &back, 5.0),
            line: mix(base.line, board, 0.5),
            edge: on(base.edge, &back, 3.2),
            board,
            board_hover: mix(board, if light { Color::BLACK } else { Color::WHITE }, 0.09),
            lamp,
            lamp_hover: mix(lamp, Color::WHITE, 0.25),
            lamp_ink: base.lamp_ink,
            mark: on(lamp, &back, 4.8),
            link: on(mix(lamp, base.link, 0.35), &back, 5.0),
            bad: on(base.bad, &back, 4.8),
            lit: mix(ground, lamp, if light { 0.28 } else { 0.2 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::look::tests::assert_readable;

    #[test]
    fn every_season_is_readable() {
        for season in &ALL {
            assert_readable(&season.colours(false), &format!("{} dark", season.key));
            assert_readable(&season.colours(true), &format!("{} light", season.key));
        }
    }

    #[test]
    fn the_server_the_year_and_the_player_pick_it() {
        let at = |month, day, hour| Utc.with_ymd_and_hms(2026, month, day, hour, 59, 0).unwrap();
        let key = |now| of_the_year(now).key;
        assert_eq!((key(at(3, 1, 10)), key(at(3, 1, 11))), ("winter", "spring"));
        assert_eq!(
            (key(at(6, 1, 11)), key(at(9, 1, 11)), key(at(12, 1, 10))),
            ("summer", "autumn", "autumn")
        );
        let now = at(12, 25, 12);
        let shown = |pick: Pick, server| pick.season(server, now).map(|season| season.key);
        assert_eq!(shown(Pick::Automatic, None), Some("winter"));
        assert_eq!(shown(Pick::Automatic, Some("snowfest")), Some("snowfest"));
        assert_eq!(shown(Pick::Automatic, Some("something new")), Some("winter"));
        assert_eq!(shown(Pick::Never, Some("snowfest")), None);
        assert_eq!(shown(Pick::One(&ALL[4]), Some("snowfest")), Some("renewus"));
        for pick in [Pick::Automatic, Pick::Never, Pick::One(&ALL[7])] {
            assert_eq!(Pick::from(String::from(pick)), pick);
        }
        assert_eq!(Pick::from("something new".to_owned()), Pick::Automatic);
    }
}
