# Overgrove offline — changelog

## 0.2.2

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
