<img src="docs/overgrove.png" width="96" alt="">

# Overgrove offline

Overgrove offline is an open-source Minecraft launcher under 8 MB, where every instance is a floating island. It is written in Rust for Windows, plays Java Edition, and rests at under 25 MB of memory. Has offline support and experimental bedrock support.

The islands have animals and weather, and you can rebuild them block by block. Downloads arrive by minecart, and pressing Play builds a portal that opens when the game does.

[**Download for Windows**](https://github.com/zourfr/overgrove/releases/latest)

[![Watch the Overgrove trailer on YouTube](https://i.ytimg.com/vi/2oY5inqQON8/maxresdefault.jpg)](https://youtu.be/2oY5inqQON8)

[Watch the trailer](https://youtu.be/2oY5inqQON8)

![The home page](docs/home.png)

## What it does

- **Instances** for releases, snapshots, pre-releases, experiments, betas and alphas, with Fabric, Quilt, Forge and NeoForge. Java is fetched for you.
- **Horizon**, the open-source Rust remake of the game, with its own mod library and a choice of versions. It needs an account that owns Minecraft: it has no demo.
- **Minecraft: Bedrock** has an experemental support of mc bedrock.
- **Modrinth inside:** mods, resource packs, shaders, data packs and modpacks, with every filter, held to the version and loader of the instance.
- **Optimize** adds well-known performance mods and a sensible amount of memory, and can undo it.
- **Skins:** a wardrobe, one-click outfits, a skin editor that paints on the player, and skins by player name.
- **Moving in and out:** copies instances from other launchers, opens `.mrpack` and `.zip`, and exports both.
- **Safe updates:** read what's new first, go back to an earlier setup with one click, and move an instance to another Minecraft version with a backup.
- **Find the broken mod:** a few starts of the game tell you which mod breaks it.
- **Sharing:** a code gives a friend the same mods and settings.
- **Care:** world backups, screenshots, a log that explains common crashes, repair, mod lists.
- **Close at hand:** taskbar list, desktop shortcuts, servers, Realms and recent worlds on Home, and a card with your time in Minecraft.
- Several accounts, Discord status, screen reader support, five text sizes, your own accent colour, automatic updates.
- Ely by account support/cracked.

![Browsing Modrinth](docs/browse.png)

## Install

Download `Overgrove.exe` from the [releases page](https://github.com/zourfr/overgrove/releases/latest) and open it. It installs itself for your Windows user, without administrator rights, and fetches Minecraft's textures from Mojang while it does.

The file isn't signed yet, so Windows may say it doesn't know the publisher. To run it without installing, choose "Just run it", or put an empty file named `portable` beside it.

To remove Overgrove, uninstall it in Windows' list of apps. Your worlds and instances stay in `%APPDATA%\Overgrove`.

## Accounts

Playing the full game needs a Microsoft account that owns Minecraft. Without one, Minecraft starts in its official demo mode, and Horizon doesn't start. Up to ten offline profiles are available once such an account has been added.

Some things work only while the Microsoft account itself is chosen: custom skins, saving in the skin editor, skins by player name, outfits, capes, Realms and Horizon. With an offline profile or in the demo they stay visible with a small lock, and you wear one of Minecraft's own skins. Nothing is deleted: your skin comes back with the account.

## Build it

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo build --release
```

The result is `target\x86_64-pc-windows-msvc\release\overgrove.exe`. If you publish your own version, put your own Microsoft app ID, Discord app ID and repository in [`src/config.rs`](src/config.rs). [`DESIGN.md`](DESIGN.md) explains how the program is put together.

## Privacy

There is no Overgrove server and nothing is counted. See [`PRIVACY.md`](PRIVACY.md).

## Thanks

- [Modrinth](https://modrinth.com) for its open API.
- [Fabric](https://fabricmc.net), [Quilt](https://quiltmc.org), [NeoForge](https://neoforged.net) and [Forge](https://minecraftforge.net). Forge's installer asks launchers to point to its author's page: [LexManos on Patreon](https://www.patreon.com/LexManos/).
- [Horizon](https://github.com/horizon-rust/horizon) and [Adoptium](https://adoptium.net), whose downloads are checked before they are used.
- The [Inter](https://rsms.me/inter/) typeface, under the SIL Open Font License.

## Licence

GNU General Public License, version 3. See [`LICENSE`](LICENSE).

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft. No Minecraft files are included: they come from Mojang when you use the program.
