# Overgrove offline — changelog

## 0.3.0

- **Play with friends, without port forwarding.** Open a world for your friends and send them a code. They connect through e4mc, a free mod. It doesn't have a version for every Minecraft version yet, and Overgrove tells you when it doesn't.
- **A world you host in turns.** Put a world in a folder you share with friends, such as OneDrive. Whoever takes their turn gets the newest version and hosts it. Each turn is backed up, and if two people play at once, both worlds are kept and you choose.
- **12 more languages:** German, Spanish, French, Indonesian, Japanese, Korean, Polish, Brazilian Portuguese, Russian, Turkish, Vietnamese and Simplified Chinese. They are translated by a machine and need your eyes: see TRANSLATING.md to improve one. Translators are named in Settings.
- **Mods are checked for malware** on your PC, when you add them and before the game starts. A dangerous one is turned off.
- **World doctor.** It finds damaged places in a world and repairs them from backups, after saving the whole world first.
- **The Overgrove client,** a small mod for Fabric 26.4.1: FPS, pressed keys, coordinates, zoom and waypoints. Turn it on in an instance's Options; Right Shift opens its settings in the game.
- **Your island grows** the more you play, and follows the seasons and special days. The red and gold Lunar New Year look is there until 13 February.
- **Backups in your cloud folder.** Copies of your world backups go to OneDrive, Dropbox or any folder you choose.
- **Public servers and an island gallery** to look through. Both lists are new and open for your entries.
- **Your year in Minecraft,** as a card you can save.
- **HTTP proxy** for Overgrove's own downloads.
- **Beta versions.** Turn on "Get beta versions" to try new things early. They carry a Beta mark.

## 0.2.3

### New from Zour's 0.2.2 (merged in)

- **Performance mode.** In Settings, Overgrove, you can turn the island off. Overgrove then uses no processor time to speak of while you leave it alone, and reserves about 15 MB of memory. Skins, photos and the island builder still show their 3D view. It replaces "Performance optimization", whose savings are now always on.
- **Ready sooner.** The first page is there about 0.2 seconds after Overgrove opens, or 0.1 in Performance mode, and the island appears right after. Before, the first start after an install could take over a second to answer.
- **Lighter with the island too.** It reserves about 65 MB where it was about 90, and takes less of the processor.
- **Fixed:** on screens above 120 Hz the resting island was drawn more often than it should.

### New from Zour's 0.2.0 (merged in)

- **Happy New Year 2027.** A theme in midnight blue and gold: fireworks, lanterns, party hats, a countdown on Home and a big show at midnight. Overgrove offers it once, and it is in Settings, Look. It leaves again after 0.2.3, and your own theme comes back. From 30 January to 13 February it turns red and gold for the Lunar New Year.
- **Your world as your island.** Open the map of any world, drag to a spot you like, and that piece of it floats on Home.
- **Trophies.** Fifteen things you have done in your worlds appear on the island.
- **World time machine.** Each world's backups are a timeline with pictures. Going back puts the same world back, and backs up the present one first.
- **Host for friends.** Start Minecraft's own server for an instance from its new Friends tab, and send an invite code that sets a friend up with the same version and mods. Needs Minecraft 1.18.1 or newer.
- **Photo mode.** Eight poses, any time of day and weather, up to 3840 x 2160.
- **Find anything with Ctrl+K**, and **copy** worlds, controls and settings between instances.
- **Real progress bars** with size, speed and time left, and faster installs. Big downloads go on where they stopped.
- **Tidier.** Settings are now Game, Look, Island, Overgrove and About. An instance's log and repair are under Options, Fix problems.
- **Fixed:** two backups in the same minute no longer replace each other, a backup only counts once it is fully written, and opening an old Overgrove.exe no longer replaces a newer one.

### Bedrock Edition: download every version, no Store, no account

The headline of this release. Minecraft: Bedrock is now a first-class launcher
target.

- **Download Bedrock straight from Microsoft, no Store and no Microsoft
  account.** Every UWP release and preview package — from `0.14.0.1` up to the
  latest `1.21.11x` — is fetched directly from Microsoft's Windows Update
  delivery service (`fe3.delivery.mp.microsoft.com`), the same server the Store
  itself uses. No Store install, no sign-in, no ownership gate.
- **A version list for Bedrock, like Java.** When you create a Bedrock
  instance you pick a version from a scrollable list of all 145 UWP builds
  (release and preview), each with a Release/Preview tag and a check mark for
  the one installed. The chosen version is saved with the instance.
- **Verified downloads.** Each `.appx` is checked against the SHA-1 Microsoft
  publishes, so a bad or truncated download is caught before it is installed.
- **Version switching works.** An instance records which version is installed
  (marker file). Switching versions reinstalls only what changed; staying on
  one skips the reinstall.
- **Installs through Windows itself.** The package is installed with
  `Add-AppxPackage`; real install errors are surfaced instead of being
  swallowed, and both the release (`Microsoft.MinecraftUWP`) and preview
  (`Microsoft.MinecraftWindowsBeta`) packages are supported.
- **Launched via proper package activation.** Bedrock is activated through
  `explorer.exe shell:AppsFolder\<package>!<app>`, the same path the App
  Execution Alias uses internally. The launcher no longer spawns the game
  `.exe` directly, which UWP apps reject, and no longer trusts the
  `WindowsApps\Minecraft.exe` stub that just opens the Store when the package
  isn't installed through the Store.

**Note on the newest builds:** Bedrock's newest releases (`1.21.120+`) are GDK
(`.msixvc`) packages — encrypted and tied to an Xbox Live account that owns
the game. They can't be freely downloaded, so the picker offers the UWP set,
which is every version a Store-free download can provide.

**Developer Mode:** on a fresh PC, installing an `.appx` needs Developer Mode
(Windows Settings → Privacy & security → For developers). Windows supplies the
game's dependencies (VCLibs, UI.Xaml) automatically.

### Offline play and accounts

- **Offline profiles and the demo fully work** in vanilla and Horizon: no
  license or Microsoft-account gate blocks playing, adding offline profiles, or
  using features. The cape and offline profile are restored without a license.

### Skins: Ely.by

- **Ely.by account sign-in** and cracked account support.
- **Skins by player name:** fetch a skin by Ely.by username, wear it, and open
  Ely.by in the browser to change it. No public upload API — changing a skin
  happens on Ely.by's site.
- **Wear an Ely.by skin automatically** unless you choose a custom skin file.
- **Refresh the account list after sign-in** so the new account appears
  immediately.
- New **raw binary download** helper (`net::bytes`) for fetching skin images.

### Memory, versions and look

- **Far less memory.** Overgrove rests at under 25 MB. The island stands still
  behind other windows, slows down when you leave it alone, and saves battery.
  Settings has a switch for it, which also gives the smoothest edges when off.
- **Every kind of Minecraft version.** Snapshots, pre-releases, experiments,
  April Fools versions, betas and alphas, each in its own list, with one search
  across all of them.
- **Choose your Horizon version:** Minecraft 26.3 or 26.4.1, and the exact
  build.
- **Your own accent colour**, from a picker or a hex code.
- **Added languages:** Russian and English selector.
- **Disable the game-files check** with a settings toggle.

### Bug fixes

- **Fixed:** islands you built yourself no longer disappear after a game closes.
- **Fixed:** the Accounts window scrolls properly with many accounts, and one
  click no longer opens and closes it.
- **Fixed:** `bedrock::Version` now implements `Display`, so download progress
  shows the version instead of failing to compile.
- **Fixed:** the Bedrock SOAP downloader returns a real error message instead of
  an undefined value when Microsoft offers no link.
- **Fixed:** Bedrock install errors are read from both output streams and shown
  verbatim, rather than being reported as a generic "install from the Store"
  message.
- **Fixed:** the Bedrock launcher finds and activates the real game package,
  including the `Minecraft.Windows.exe` binary and preview packages, instead of
  the Store stub alias.
