# LibreTRV Launcher

A native Windows launcher for [LibreTRV](https://github.com/RickSteadX/LibreTRV) servers, written in Rust with [iced](https://iced.rs). It downloads the game files that the server uses, signs you in and starts the game.

It is an alpha version. Not affiliated with or endorsed by Gamigo or Trion Worlds.

## Playing

Get `LibreTRV-Launcher.exe` from the [releases](https://github.com/AallynReed/LibreTRV-Launcher/releases) and run it. Press Install, sign in with your server account and press Play.

- The game goes to a folder of its own, `%LOCALAPPDATA%\LibreTRV\Game`, or the one you choose in Settings. The launcher refuses the folders of Glyph and Steam, and any other that has a game it did not put there, so it never touches an official install.
- Choosing another folder offers to take the installed game along. The old one is removed only once the new one is whole.
- Each file is checked against the server's list before it is used. "Check every file" in Settings repairs a damaged install. Files that a newer build no longer has are removed, never your mods, `Trove.cfg` or anything the launcher did not fetch.
- The first start puts the launcher in `%LOCALAPPDATA%\LibreTRV`, with shortcuts on the desktop and in the Start menu. It needs no admin rights. To remove it, use Windows' installed apps: it asks whether the game goes too, and leaves every folder that it did not make.
- It keeps itself up to date from the server that it opens, at each start, and takes only updates signed with the key it was built with.
- While it is open it asks the server every 10 minutes for a new build, notice or launcher, and says so without touching a running game.
- An installed game can be played while the host of its files is down.
- It downloads what is new in the next build while no game runs, when the server names one with `next_build`. The game stays as it is until the server moves to that build. Settings can turn this off.
- It downloads the compressed copy of a file when the host has one, and checks what it unpacks against the file's SHA-256.
- The Home tab shows the players online, the bonus, what is on and comes next, the last contest winners and the notice, for a server with an `api`. A part that is off there is left out, and nothing about you is sent.
- The Mods tab lists the mods in the game folder, turns them on and off, updates and removes them, and installs more, modpacks included, from the Mods hub and Trovesaurus. It uses the library of [Better Trove Tools](https://github.com/AallynReed/BetterTroveTools).
- The Screenshots tab shows the pictures that the game saves in `Documents\Trove`, and opens, copies or deletes them. A deleted one goes to the recycle bin.
- "Create an account" opens the server's sign-up page in the browser, and the new login name and password are then typed in the launcher.
- It keeps several accounts, each with its own Play button, and several can be in the game at once. Tick some of them to start them together; their windows are then put beside each other.
- It asks for the code of an account with two-factor sign-in.
- The Account tab does what the server's account page does: the In-Game Name, password, email address, 2FA, apps, what is signed in, the security history, your data and deleting the account. It opens with the account's password and code.
- Mods can be sorted and shown by category, and all of those shown can be turned on or off at once. A locked mod stays at its version: neither an update nor a modpack changes it.
- A profile keeps which mods are on under a name, and one press switches to it. An account with mods of its own has profiles of its own. They are in `libretrv-profiles.json` in the mods folder.
- "Share" on the Mods tab makes a code of the mods that are on. It names each by its id and version on the Mods hub, so it needs no server; mods that the hub does not have are named to you and left out. Whoever pastes it sees the list first, and each file is checked against the hub's SHA-256.
- A web page can offer mods with a link (see below). The launcher asks first, then shows what the link names, and adds it only when you press for it.
- A server can name mods that it does not allow. The launcher looks inside the mods that are on before each start, `.tpack` and `.zip` files included, turns those off and says which and why. A mod that cannot be read is turned off too.
- An account can have mods of its own, or play with the shared ones.
- Mod files of your own (`.tmod`, `.zip`, and `.tpack` modpacks) can be added, and each goes to the accounts you pick.
- It dresses for the season or the event that the server names, with what falls over the banner standing still while a game runs, while another window is in front, and when Windows shows no animations. Settings has every theme, and none.
- Settings has dark and light colours, or those of Windows, and three text sizes. The window opens where it was and as large as it was.
- It speaks German, English, Spanish, French, European Portuguese, Russian, Thai, Simplified Chinese, Japanese and Korean: the language of Windows, or the one picked in Settings. What the server and the mod sites write stays as they wrote it.
- Tab and Shift+Tab go through everything that can be pressed, and Enter or the space bar presses it. The arrow and page keys scroll the Home tab.
- Only one launcher runs at a time: starting it again shows the one that is open.
- Settings can show "Playing on" and the server's name on Discord while a game runs. It is off until you turn it on, goes over Discord's own pipe on this PC, and is there only for a server with a `discord_app`.
- Settings can add more servers. Each has its own accounts and its own game folder, tabs at the top go from one to the other, and their games run side by side.
- "Copy details" in Settings copies the versions, the game folder, the number of mods and the last errors for a help request, without login names. The errors come from its log, `%LOCALAPPDATA%\LibreTRV\launcher.log`, which stays on your PC unless you send it.
- "Report a problem" in Settings sends the server's admins what you write, the launcher's version and the end of its log. You see all of it before you press Send, and login names, folders with your Windows user name and what looks like a key are taken out. No account is named. The page later shows whether the report is open or fixed. It is there when the server's `launcher.json` has `bug_reports`.
- Your password is never saved. "Keep me signed in" keeps a token per account from the server in Windows' Credential Manager, and "Sign out" removes it.

## Which server it opens

The first of these that is there:

1. `server.txt` beside the program, holding the server's address
2. The address that the program was built with (`LIBRETRV_SERVER`)
3. The address typed at the first start

Every address has to be `https://`, except on your own PC.

## What the server gives

| Request | Answer |
|---|---|
| `GET <server>/launcher.json` | The server's name, its login and game addresses, its game build, and where the files, banner and notice are. The banner is a picture, or a JSON list of up to 10 picture addresses that take turns. An optional `theme` is one of `winter`, `spring`, `summer`, `autumn`, `renewus`, `lunar`, `hearts`, `qubeslick`, `bunfest`, `splendid`, `sunfest`, `shadowseve`, `turkeytopia` and `snowfest`; without it the launcher takes the season of the year |
| `POST <login>/launcher/signin` | The game's ticket for a login name and password, and a token when the sign-in is kept |
| `POST <login>/launcher/resume` | A new ticket for that token |
| `POST <login>/launcher/signout` | Forgets the token |
| `POST <login>/launcher/account/open` | Opens the account page for a login name, password and code. The other addresses under `/launcher/account` take what it gives, and are used only when `launcher.json` has `"account": true` |
| `GET <files>/builds/<build>.json` | The build's files: path, size and SHA-256 |
| `GET <files>/builds/launcher.json` | Optional: the newest launcher as a list of one file, its version as the build, with a `signature` |
| `GET <files>/objects/<first 2 digits>/<SHA-256>` | One file; it takes ranges, so a stopped download goes on where it was |
| `GET <files>/objects/<first 2 digits>/<SHA-256>.packed` | The same file compressed with gzip, asked for when the build's list gives its size as `packed`. Without it the launcher takes the file itself |

LibreTRV's `trvd` answers the first five, and its `trv-cdn` makes the lists of the builds and the files.

An optional `api` in `launcher.json` is the `https://` address that `/api/v1/` of the server's public API follows: `"api": "https://trv.example.org"`. Without it there is no Home tab.

An optional `discord_app` in `launcher.json` is the id of a Discord application, as text: `"discord_app": "123456789012345678"`. Discord shows that application's name and picture beside the status.

An optional `next_build` in `launcher.json` is the build that the server moves to, as text: `"next_build": "LIVE-2"`. Its list has to be on the host of the files already.

`launcher.json` can name mods that nobody may play with, at most 2000, in a file of up to 1 MiB:

```json
"banned_mods": [
  { "name": "Bright Hat", "why": "It hides other players.", "sha256": "<64 hex digits>" },
  { "name": "Any health bar", "path": "ui/hud.swf" },
  { "name": "Some mod", "mod": "owner/name" }
]
```

`name` is what the player reads, and `why` may be left out. At least one of the others is needed, and all that are there have to fit: `sha256` is of a file inside a mod or of the whole mod file, `path` is the file that it replaces, whole and in any case, and `mod` is an id on the Mods hub, known by the SHA-256 of its versions there. With both `sha256` and `path`, one file has to fit both. A `mod` rule needs the Mods hub's answer; the other two work without it. An entry that cannot be read is left out and logged.

## Links for web pages

The installed launcher opens `libretrv:` links, for this user alone, and stops when it is removed. There are two, of at most 2000 characters:

```
libretrv:pack/<owner>/<name>
libretrv:mods/<code>
```

The first is a modpack on the Mods hub. `<code>` is what a share code has after `TRV-MODS-1:`, with `-` for `+`, `_` for `/` and no `=` at the end; longer codes have to be pasted. Names are 1 to 64 letters, digits, `-`, `_` and `.`, and do not start with a dot. A link cannot name a file or a web address, start the game or sign in. The mods go to the shared ones.

## Building

```powershell
cargo build --release
```

Set `LIBRETRV_SERVER` first to build one that opens with your server. Pushing a tag named after the version in `src/main.rs` builds and publishes a release with the repository variable of the same name.

`LIBRETRV_UPDATE_KEY` is the public key of its updates, a raw Ed25519 key as hex. Without it the launcher does not update itself. The `signature` in `builds/launcher.json` is the hex of the signature over this line, without a line end:

```
LibreTRV-Launcher <version> <size> <SHA-256>
```

## Languages

`src/texts` has one file for each language, `key = text` under the `[part]` of the window that shows it. Forms for one and for many are parted by `|`, and `^` in Thai is where a line may break. `cargo test` fails when a language lacks a text, has one too many, or fills in something else than the English one.

`cargo test` with a folder in `TRV_PICTURES` draws the window there in every language.

## Licence

[AGPL-3.0-or-later](LICENSE)
