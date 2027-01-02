# Privacy

The same words are in Overgrove, under Settings, About.

## Overgrove keeps to this PC

Your instances, worlds, skins, settings, logs and the time you played are files in Overgrove's folder. There is no account with us, no statistics and no advertising. Overgrove has one service of its own, for friends, and it hears nothing from you until you turn friends on.

Mods are checked for malware on this PC, by your antivirus and by Overgrove's own list of known marks. Overgrove uploads no files for this; what your antivirus sends is up to its own settings. The results are kept in Overgrove's cache folder. The check can miss things, so it never means a mod is safe.

## What it talks to

Mojang and Microsoft, for the game, for signing in and for the list of your Realms. Fabric, Quilt, Forge and NeoForge, when you use them. Modrinth, when you browse, add or update something, and to recognise mods you added yourself, by their fingerprints. Horizon's library and its files on GitHub, when an instance uses Horizon. Adoptium, when you install its Java. mclo.gs, when you share a log. GitHub, to look for a new Overgrove, and for the public server list and island gallery when you open them. Servers in the public list are asked who is online while you look at them. The servers you save, to ask who is online. Each of them sees your internet address, as any website does.

## Signing in

You sign in on Microsoft's own page in your browser, so Overgrove never sees your password. The key it gets back is encrypted by Windows for your user, and removing the account deletes it. Horizon builds for Minecraft 26.3 can only read the sign-in from a file, so it lies in Overgrove's folder for the seconds until the game has started.

## Playing with friends

A server you start runs on this PC. Friends on the same Wi-Fi connect straight to it. With e4mc they connect through e4mc's service, which then sees your and their network addresses. An invite code holds your server's address, so give it only to people you trust.

## Discord

Discord on this PC can show when you are in Overgrove, customizing, or in-game, along with your optional @username. Turn it off under Overgrove.

## Backups and your year

If you choose a cloud folder, Overgrove copies world backups into it as ordinary files. Overgrove uploads nothing itself: your cloud program may, under its own terms. The year recap is made on this PC, and its pictures go to your Pictures folder.

## Bug reports

Nothing is sent by itself. A report opens in your browser with your Windows name, keys and network addresses taken out, and you decide whether to post it. Sharing a log uploads it to mclo.gs, cleaned in the same way, where anyone with the link can read it.

## Leaving

Uninstalling keeps your worlds. To remove everything, uninstall and then delete Overgrove's folder.

## Friends

Friends is off until you turn it on. The service (its code is in [`service/`](service/)) then keeps your player name, your list of friends, when you were last online, which Minecraft version and loader you play, and invites for 30 minutes. You are known by a random key that Windows encrypts on your PC; the service keeps only its hash. Only friends you accepted see your name's status, and anyone with your friend code can ask to be one. Turning friends off deletes everything there, and so do 180 days without use. It runs at Cloudflare, which sees your network address.

## Worlds you host in turns

They lie in a folder you choose, such as OneDrive. Everyone with that folder has the whole world and sees the player names of those who hosted it. Overgrove itself sends nothing.
