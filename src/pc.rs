//! What the launcher asks of Windows: its colours and motion, its screens, and small jobs that
//! PowerShell does.

use std::os::windows::process::CommandExt;
use std::process::Command;

use iced::{Point, Rectangle, Size};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs `script` with `given` in its environment, and returns what it wrote.
pub fn powershell(script: &str, given: &[(&str, &std::ffi::OsStr)]) -> Result<String, String> {
    let answer = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
        .envs(given.iter().copied())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("Windows PowerShell did not start: {error}."))?;
    if answer.status.success() {
        return Ok(String::from_utf8_lossy(&answer.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&answer.stderr);
    Err(why.lines().next().unwrap_or("PowerShell failed.").trim().to_owned())
}

/// Whether Windows shows apps in light colours.
pub fn is_light() -> bool {
    let place = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let light = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(place)
        .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"));
    light.is_ok_and(|light| light == 1)
}

/// Whether "Animation effects" is off in Windows' settings.
pub fn reduces_motion() -> bool {
    let mask = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Control Panel\Desktop")
        .and_then(|key| key.get_raw_value("UserPreferencesMask"));
    mask.is_ok_and(|mask| !animates(&mask.bytes))
}

/// Bit 33 of the mask is `SPI_GETCLIENTAREAANIMATION`.
fn animates(mask: &[u8]) -> bool {
    mask.get(4).is_none_or(|byte| byte & 0b10 != 0)
}

/// The parts of the screens that windows may use, the first screen's first.
pub fn screens() -> Result<Vec<Rectangle>, String> {
    let said = powershell(
        "Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Screen]::AllScreens | Sort-Object { -not $_.Primary } | ForEach-Object {
  $area = $_.WorkingArea
  \"$($area.X) $($area.Y) $($area.Width) $($area.Height)\"
}",
        &[],
    )?;
    Ok(said.lines().filter_map(screen).collect())
}

fn screen(line: &str) -> Option<Rectangle> {
    let numbers: Vec<f32> = line.split_whitespace().map_while(|part| part.parse().ok()).collect();
    let [x, y, width, height] = numbers.try_into().ok()?;
    Some(Rectangle { x, y, width, height })
}

/// Where a window that would be at `at` goes instead, when no screen shows enough of its title to
/// drag it.
pub fn back_on_screen(at: Point, size: Size, screens: &[Rectangle]) -> Option<Point> {
    let title = Rectangle::new(at, Size::new(size.width, 32.0));
    let seen = |screen: &Rectangle| {
        screen.intersection(&title).is_some_and(|part| part.width >= 120.0 && part.height >= 16.0)
    };
    if screens.iter().any(seen) {
        return None;
    }
    let first = screens.first().copied().unwrap_or(Rectangle::new(at, size));
    let middle = |from: f32, room: f32, own: f32| from + ((room - own) / 2.0).max(0.0);
    Some(Point::new(
        middle(first.x, first.width, size.width),
        middle(first.y, first.height, size.height),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_comes_back_when_its_screen_is_gone() {
        let first = screen("0 0 1920 1040").unwrap();
        let left = screen("-1280 100 1280 984").unwrap();
        assert_eq!((left.x, screen("a b"), screen("1 2 3")), (-1280.0, None, None));
        let size = Size::new(1000.0, 640.0);
        let back = |x, y, screens: &[Rectangle]| back_on_screen(Point::new(x, y), size, screens);
        assert_eq!(back(-1200.0, 200.0, &[first, left]), None);
        assert_eq!(back(-1200.0, 200.0, &[first]), Some(Point::new(460.0, 200.0)));
        assert_eq!(back(1700.0, 900.0, &[first]), None, "enough is seen to drag it");
        assert!(back(1850.0, 900.0, &[first]).is_some() && back(0.0, -40.0, &[first]).is_some());
    }

    #[test]
    fn windows_answers() {
        assert!(screens().unwrap().iter().all(|screen| screen.width > 100.0));
        assert!(animates(&[158, 30, 7, 128, 18, 0, 0, 0]));
        assert!(!animates(&[158, 30, 7, 128, 16, 0, 0, 0]));
        assert!(powershell("exit 3", &[]).is_err());
        assert_eq!(powershell("$env:TRV_A", &[("TRV_A", "x y".as_ref())]).unwrap().trim(), "x y");
    }
}
