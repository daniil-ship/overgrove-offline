# Overgrove: how it is built

Written 27 December 2026. Replaces the Prism-based plan in `../launcher-design.md`, kept only for history.

## Decisions
- **All Rust, no Prism, no browser, no Qt.** Prism's core is no longer part of the product. `../prism-src` is reference only.
- **Budget:** under 25 MB of memory once a page has settled, as Task Manager shows it. Opening takes 70 to 100 MB for a few seconds. Reserved memory (commit) at 1280x800: about 65 MB with the island, about 15 MB in Performance mode. An empty window with the graphics driver is already about 46.
- **Font:** Apple's SF Pro when it is installed on the PC, otherwise the bundled Inter. SF Pro's licence does not allow shipping it.
- **Minecraft textures are never shipped.** They are read from the player's own copy, or fetched from Mojang on first run.
- **No account, no full game.** Without a Microsoft sign-in Minecraft starts in its official demo mode. Offline profiles come only after an account that owns the game.
- **One world, one camera.** Every change starts at the player's feet and travels outward. Missing files arrive by minecart and stack up with the real progress. The portal is only for opening the game: it is built while the game starts and lights when the game's window is open.
- **Skins has its own room.** The player stands in a small dressing room that is the same for every instance, never on the island: an island the player built can look like anything there. A red curtain covers each change of skin.
- **Logs beside Cancel and Back.** The live log shows every step of a launch or download, then the game's own output.
- **The six islands change, the player's own never do.** Hours played over all instances add eight things (`life::STEPS`), worked out each time and never stored. The date brings spring blossom, autumn leaves, winter snow, Halloween, Christmas and New Year, by the hemisphere Windows' country is in. Both have a switch. A dressed island's key is `biome~stage season event`; only the one shown stays in memory. Custom islands get weather and light only.
- Motion is on by default, with a switch in Settings. Nothing is drawn while the game is in front or the window is minimised.

## Map
| File | Job |
|---|---|
| `src/main.rs` | Window, input, frame pacing, test scripts |
| `src/chrome.rs` | The borderless window: which part moves, resizes or closes it, and where it was left |
| `src/app.rs` | Pages, dialogs, what buttons do |
| `src/ui.rs` | Text, shapes, buttons, fields, keyboard focus (Direct2D) |
| `src/scene.rs` | Camera, player poses, launch sequence |
| `src/world.rs` | The six islands and all meshes |
| `src/gfx.rs`, `src/shaders` | Drawing (Direct3D 11) |
| `src/tex.rs` | Textures and skins |
| `src/rest.rs` | How often a picture is drawn, and when memory goes back to Windows |
| `src/app/picker.rs` | The colour picker behind custom accents |
| `src/app/browse.rs`, `jobs.rs` | Modrinth: search, filters, details, downloads in a queue |
| `src/horizon_mods.rs` | Horizon's mod library: what this build loads, checks, switching mods on |
| `src/schematic.rs`, `src/app/island.rs` | Custom islands: the editor, and reading schematics |
| `src/app/manage.rs`, `optimize.rs` | One instance: content, worlds and backups, pictures, log, options, Optimize and its undo |
| `src/app/new.rs` | New instance, bringing in from other launchers and files |
| `src/app/looks.rs`, `paint.rs` | Skins, outfits, capes, NameMC pick-up, the skin editor |
| `src/app/settings.rs` | Settings, accounts, privacy page, bug report |
| `src/app/welcome.rs`, `src/setup.rs` | Installer window; copying, shortcuts, Windows' program list, uninstall |
| `src/access.rs` | Screen readers (UI Automation): every control drawn is published by name |
| `src/saves.rs`, `src/app/map.rs` | Reading Minecraft's worlds: the map, a piece of a world as the island, a server's world back in the saves |
| `src/trophies.rs`, `src/app/trophies.rs` | Trophies on the island, read from the worlds' own statistics and advancements |
| `src/app/timeline.rs` | A world's backups as a timeline, and putting one back |
| `src/app/progress.rs` | The one progress bar: percent, size, speed, time left, and the taskbar |
| `src/app/find.rs` | Ctrl+K: one line in its `TABLE` for every page, setting and action |
| `src/app/copy.rs`, `core/src/copy.rs` | Copying worlds, controls, settings and servers between instances |
| `src/app/friends.rs`, `core/src/host.rs` | The Friends tab: Mojang's server for an instance, e4mc, invite codes |
| `core/src/bedrock.rs`, `src/app/bedrock.rs` | Minecraft Bedrock: finding and opening Microsoft Store's game, its worlds, add-on files. One instance for each edition, as the game has one folder. `OVERGROVE_BEDROCK` names a test folder and keeps the real game out |
| `src/app/photo.rs` | Photo mode: poses, light, and pictures drawn in strips so memory stays low |
| `src/party.rs` | The New Year look: gold in 0.2.0 to 0.2.2, red from 30 January to 13 February 2027 in any version, gone by itself after that (0.3.0 has no gold). Kept apart from `theme_mode`, so the old theme comes back by itself |
| `src/life.rs` | Animals and weather: the game's own models and textures, drawn by `gfx.rs` |
| `src/modset.rs`, `src/app/mods.rs` | Earlier setups, what's new, lists, version change, the search for a broken mod, share codes |
| `src/desktop.rs` | Desktop shortcuts, the taskbar list, the tray icon, handing a second start to the first |
| `src/app/recap.rs`, `core/src/recap.rs` | Your time in Minecraft: the card, and the days it counts |
| `core/src/kinds.rs` | Releases, snapshots, experiments, betas and alphas: what each version is, and which have a demo |
| `core/src/launch/horizon.rs` | Which Horizon builds exist, for which Minecraft, and starting those from before its launch API |
| `core/src/realms.rs` | The player's list of Realms |
| `src/update.rs`, `src/config.rs` | Overgrove's own updates; the three values the publisher fills in |
| `src/lists.rs`, `src/app/lists.rs` | Public server list and island gallery, from `lists/` in the repository |
| `core/` | Versions, downloads, Java, every mod loader, accounts, starting the game, skin pack, import and export |

## Installer
The downloaded `Overgrove.exe` is the installer and the app. It copies itself to `%LOCALAPPDATA%\Programs\Overgrove` without asking for administrator rights and fetches the textures. While they download the island is plain clay; they then spread out from the player's feet.
Arguments: `--install` (no window), `--uninstall [--quiet]`, `--portable`. A file named `portable` beside the program does the same as `--portable`. Uninstalling never touches worlds.

## Cloud copies and the year recap
- Backups are copied as files to `<chosen folder>/Overgrove backups/<instance>/<world>/` (`core/src/cloud.rs`), in the background, as `.part` and then renamed. Off until a folder is chosen. The chosen folder is never created by Overgrove.
- Tidying removes only files listed in `cloud-made.json` (what this PC copied) whose size is unchanged. A lost list means nothing is removed, and one PC never removes another's copies.
- Cloud copies show in the Worlds tab of every instance of the same kind (Java or Bedrock), so another PC can restore them.
- Dropbox and OneDrive are suggested from what they record themselves. Google Drive has no reliable record, so it is chosen by hand.
- The year recap shows only what is recorded. Playing time counts the instances still there. "Favourite time" is left out unless times are known for all of that year's playing. New worlds are not shown: no record says when a world was made.
- The recap is offered by itself once, from 1 December to 31 January (`recap_seen`).

## Rules that must stay
- Offline accounts unlock only after a Microsoft account that owns Minecraft has signed in.
- Imported instances never bring their own Java path or Java arguments: those could start any program.
- Updates run only when the download matches the SHA-256 that GitHub reports.
- Horizon starts only while a Microsoft account that owns Minecraft is chosen, checked in `core/src/launch.rs` too: it has no demo and would play the whole game. The sign-in goes to its standard input, never to the command line. Builds for 26.3 can only read a file: Overgrove writes it right before the start and removes it when the window opens or the game ends, whichever is first.
- Worlds are only read, except by restoring a backup, which first backs up the present world and swaps by renaming.
- A server's world is its own copy. It never writes to the player's saves, and copying it back always makes a new world.
- Minecraft's EULA for a server is accepted by the player's own click, for each instance. Overgrove never accepts it.
- Invite codes carry Modrinth IDs and hashes, names and an address. Everything is checked and shown before anything is installed.
- An older `Overgrove.exe` never replaces a newer installed one: it opens it instead.
- The Discord app ID comes from the build (`OVERGROVE_DISCORD_APP`), not from the source. Without it Discord is left alone.
- Bedrock is the player's own copy from Microsoft. Overgrove opens it, and never reads or copies its licence files.
- The public server list and island gallery are files in `lists/`, changed only by the owner. They are read only while their page is open, checked as untrusted (bad entries are left out), and an island needs the listed size and SHA-256. Using one never replaces the player's own island: a new instance gets it. Share my island only writes files and opens the issue form.
- Locks only lock. They never delete a skin, outfit, profile or instance.
- Horizon, its mods and Adoptium's Java are used only when their SHA-256 matches.
- While an instance is being played it can't be deleted, repaired or optimized, and Overgrove doesn't update itself.
- Share codes carry only Modrinth and Horizon IDs and a fixed list of harmless game settings, and everything read from one is checked. There is no server behind them.
- Mods Horizon's library withdraws are switched off, never deleted.
- NameMC is opened in the player's browser, never read by the launcher.

## What needs a Microsoft account
`Accounts::full()` is the one question: is a Microsoft account that owns Minecraft chosen now? Offline profiles and nobody at all get the same answer, so the demo never allows more than an offline profile.

`App::may("What")` asks it before anything locked happens and opens the shared message "Sign in to use this" if the answer is no. `App::full_button` draws a button with its lock and tells screen readers why. New locked features use these two and nothing else.

Locked: custom skins, saving in the editor, skins by player name, outfits, capes, uploads, Realms and Horizon. `looks::allowed` picks the skin that is worn: the chosen one with the account, otherwise one of Minecraft's own. The choice made with the account stays in `Settings::skin`; the one made without it is `Settings::offline_skin`.

An offline profile can be added up to ten times. Whoever has more keeps them.

## Resting
With the island on, it is drawn at the screen's full speed while something answers the player, then 30 times a second, and 20 after ten seconds. It stands still behind another window and after five minutes without a touch, on battery after one. When a page has settled above 20 MB, Overgrove hands memory back to Windows, and leaves a page alone that takes it back at once.

**Performance mode** (`Settings::performance`, off by default, replaces "Performance optimization") has no island: `App::flat()` says when. Nothing is drawn until something changes, or once a second. Skins, the island builder and photos still show their world. Without the world Windows' software renderer (WARP) draws the pages, up to 4.2 million pixels: a graphics driver alone reserves about 18 MB, more than all of Overgrove then needs. Going to Skins and back builds the graphics again, which takes about 0.15 s.

What keeps reserved memory down, measured with Intel's driver: constant buffers are DYNAMIC and meshes DEFAULT, because it reserves 2 MB for each of the first few others. The tile texture grows in steps of 32. The picture is drawn in four strips, so the smooth-edged copy is a quarter of the window.

Starting: the pages are drawn first, over the plain sky. The shaders are made a few at a time while the pages already answer (`Gfx::warm`), because a driver that has never seen them takes up to a second.

## The borderless window
Settings, Look, "Borderless window", on by default. The window keeps every style of a normal one; `WM_NCCALCSIZE` only takes the title bar away, and `WM_NCHITTEST` tells Windows which part of the top row is a title bar, a button or an edge. So dragging, snapping, shadows, round corners and the layouts on maximize are Windows' own. Whatever is drawn under the pointer (`Ui::over`) can be clicked, and the rest of the top 64 units moves the window. The buttons have a panel of their own, because islands and rooms of any colour pass behind them.

Windows runs its own loop while a window is moved or resized, so drawing one picture is a function (`frame()`) that a timer also calls from there.

## Why there are no gaps
Each block texture has its own layer, so neighbours cannot bleed in. Corners are whole 1/256ths of a block, so touching blocks share them exactly, and a block that has settled is never moved by the animation.

## Bedrock versions
The list is `LiteLDev/minecraft-windows-gdk-version-db` on GitHub. Only addresses on `*.xboxlive.com` whose file name is the package of that very version are used. The download is checked against the list's MD5 for damage; whether it is genuine, and whether the player owns the game, is Windows' own check in `Add-AppxPackage`. Overgrove never unpacks a package or copies the game out of it, so there is one release and one Preview at a time and no modded client. Worlds live outside the package and are backed up before every change.

## Testing
`../.tools/shoot.sh "wait 3; shot a.png; skins; wait 2; shot b.png; quit"` runs the launcher on a hidden Windows desktop, so nothing appears on screen. Use low priority and one heavy job at a time.

`../.tools/wintest.sh <home folder>` asks a real window about its edges and buttons, maximizes, minimizes, moves and reopens it.

`../.tools/uia.ps1` presses buttons by name, the way a screen reader does.

## Before a public release
1. `MICROSOFT_APP` in `src/config.rs`: app ID from Microsoft, then Mojang's approval. The official release has both since 30 December 2026. A fork needs its own; without them nothing above can be unlocked and Minecraft opens as its demo.
2. `REPOSITORY` in `src/config.rs`: "owner/name", which turns on updates and opens bug reports on GitHub.
3. Code signing, whenever wanted. Without it Windows shows a warning on the first start.

## Languages
- The English text is the key (`src/lang.rs`); `ui.rs` translates as it lays text out, `tf!` translates a sentence before filling it.
- Files are `lang/<code>.json`, never in the exe: downloaded from the repository at the version tag into `<root>/lang`. Only `index.json` and `people.json` are embedded.
- `python lang/extract.py` rewrites `lang/en.json`. Messages from `core` stay English.

## Mod malware check

`src/scan.rs`. A jar is dangerous only when the antivirus (AMSI) says so or it carries a specific Fractureiser mark; what good mods also do is just a note. A dangerous mod is renamed to `.disabled` before a game or server starts.
AMSI costs about a second for each MB, so it is asked only about jars up to 8 MB that Modrinth doesn't know, and for at most 10 s before a game; the background check asks about the rest. Results are kept by SHA-1 in `cache/scan.json`; raise `RULES` when the marks change.

## Play with friends, proxy, betas

- "Play with friends" (`src/app/friends.rs`): starts the game into a world and follows its log for e4mc's address; no keys are pressed in the game. Codes carry no host id, so an earlier instance is reused only when name, version, loader and mods fit.
- Proxy (`core/src/proxy.rs`): both ureq agents are rebuilt when it changes; a proxy that can't be used blocks requests, never a direct try. Java installers get host and port, no password.
- The game gets no `--proxyHost`: Minecraft treats it as another kind of proxy (SOCKS). Server play, pings and `horizon-prepare` don't use the proxy.
- Betas: a tag like `v0.3.0-beta.2` (same version in `Cargo.toml`) becomes a GitHub pre-release, offered only with "Get beta versions" on.

## World doctor, shared worlds, friends

- World doctor (`src/doctor.rs`): reads every chunk; a repair first backs up the whole world, then takes only damaged places from `_old` files and backups, newest first.
- Worlds hosted in turns (`src/shared.rs`): only files in a folder the friends already share, no server. Each turn is a new file that nobody changes, and each PC writes only its own host file, because cloud programs bring files in any order. Two turns from the same one are both kept and the players choose. Taking a turn waits 15 s so that two presses meet; a silent host can be passed over after 30 min.
- In-game client (`client/`, `src/client.rs`): a Fabric mod for one Minecraft version, built by `client/build.py` and kept in the launcher as a jar. Before a game it is brought up to date, or taken out where it no longer fits. It makes no connections.
- Friends (`service/`, `src/app/pals.rs`): plain requests every 90 s instead of a held connection, which fits Cloudflare's free plan and needs no library. Without `OVERGROVE_FRIENDS` at build time, friends lists are left out. Instance and server names are never sent.
