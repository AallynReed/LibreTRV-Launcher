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
        .map_err(|error| t!("pc.windows_powershell_did_not_start", error))?;
    if answer.status.success() {
        return Ok(String::from_utf8_lossy(&answer.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&answer.stderr);
    Err(why.lines().next().unwrap_or(t!("pc.powershell_failed")).trim().to_owned())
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

/// Gives the first window of each of the programs `ids` its part of the first screen, and waits a
/// minute for the ones that have none yet. Windows are only moved, never brought to the front.
pub fn arrange(ids: &[u32]) -> Result<(), String> {
    let screen = *screens()?.first().ok_or(t!("pc.windows_names_no_screen"))?;
    let windows = ids.iter().zip(grid(ids.len(), screen));
    let places =
        windows.map(|(id, at)| format!("{id} {} {} {} {}", at.x, at.y, at.width, at.height));
    let places = places.collect::<Vec<_>>().join("|");
    powershell(ARRANGE, &[("TRV_WINDOWS", places.as_ref())]).map(drop)
}

const ARRANGE: &str = r#"$ErrorActionPreference = 'Stop'
Add-Type -Namespace Trv -Name Win -MemberDefinition '
[DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window, int how);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint how);'
$left = @($env:TRV_WINDOWS -split '\|')
$until = (Get-Date).AddSeconds(60)
while ($left.Count -and (Get-Date) -lt $until) {
  $left = @(foreach ($one in $left) {
    $id, $x, $y, $width, $height = $one -split ' '
    $program = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $program) { continue }
    $window = $program.MainWindowHandle
    if ($window -eq [IntPtr]::Zero) { $one; continue }
    [void][Trv.Win]::ShowWindowAsync($window, 9)
    Start-Sleep -Milliseconds 200
    [void][Trv.Win]::SetWindowPos($window, [IntPtr]::Zero, $x, $y, $width, $height, 0x14)
  })
  if ($left.Count) { Start-Sleep -Milliseconds 500 }
}"#;

/// `screen` in as many parts as there are windows, in rows that are as square as they can be.
fn grid(windows: usize, screen: Rectangle) -> Vec<Rectangle> {
    let columns = (1..).find(|columns| columns * columns >= windows).unwrap_or(1).max(1);
    let rows = windows.div_ceil(columns).max(1);
    let (width, height) = (screen.width / columns as f32, screen.height / rows as f32);
    let place = |n: usize| Rectangle {
        x: (screen.x + (n % columns) as f32 * width).round(),
        y: (screen.y + (n / columns) as f32 * height).round(),
        width: width.floor(),
        height: height.floor(),
    };
    (0..windows).map(place).collect()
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
    fn windows_share_the_screen() {
        let screen = screen("0 40 1920 1000").unwrap();
        let grid = |windows| {
            let grid = grid(windows, screen);
            grid.iter().map(|at| (at.x, at.y, at.width, at.height)).collect::<Vec<_>>()
        };
        assert_eq!(grid(1), [(0.0, 40.0, 1920.0, 1000.0)]);
        assert_eq!(grid(2), [(0.0, 40.0, 960.0, 1000.0), (960.0, 40.0, 960.0, 1000.0)]);
        assert_eq!(grid(3)[2], (0.0, 540.0, 960.0, 500.0));
        assert_eq!(grid(5)[4], (640.0, 540.0, 640.0, 500.0));
        assert!(grid(0).is_empty());
    }

    #[test]
    #[ignore = "opens two small windows for a moment"]
    fn windows_are_arranged() {
        let window = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition '
public class Quiet : System.Windows.Forms.Form { protected override bool ShowWithoutActivation { get { return true; } } }'
$form = New-Object Quiet
$form.StartPosition = 'Manual'
$form.Size = New-Object Drawing.Size 300, 200
$form.Show()
foreach ($n in 1..150) {
  [Windows.Forms.Application]::DoEvents()
  Start-Sleep -Milliseconds 100
  if ($form.Width -gt 400) { break }
}
\"$($form.Left) $($form.Top) $($form.Width) $($form.Height)\"";
        let open = || {
            Command::new("powershell.exe")
                .args(["-NoProfile", "-STA", "-Command", window])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        };
        let programs = [open(), open()];
        let ids = [programs[0].id(), programs[1].id()];
        arrange(&ids).unwrap();
        let places = grid(2, screens().unwrap()[0]);
        for (program, place) in programs.into_iter().zip(places) {
            let said = program.wait_with_output().unwrap().stdout;
            let said = String::from_utf8_lossy(&said);
            assert_eq!(said.lines().last().and_then(screen), Some(place), "{said}");
        }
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
