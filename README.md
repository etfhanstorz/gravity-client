# Gravity Client

**A free launcher for Minecraft: Java Edition.** Every version from the first test builds to 26.x, Fabric, NeoForge and Forge, Modrinth built in, one-click import from Lunar Client, and themes. Windows 10 and 11.

**[Download the latest release](https://github.com/etfhanstorz/gravity-client/releases)** · [How to install](#download--install) · [What's in it](#editions)

<table>
  <tr>
    <td><img src="docs/screenshots/mods.png" alt="Mods: switch mods on and off, check updates and problems"></td>
    <td><img src="docs/screenshots/discover.png" alt="Discover: search Modrinth for mods, modpacks, shaders and packs"></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/profiles.png" alt="Profiles: each with its own mods, worlds and settings"></td>
    <td><img src="docs/screenshots/customize.png" alt="Themes: pick a preset and it changes straight away"></td>
  </tr>
</table>

*Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.*

A Minecraft launcher for **every Minecraft: Java Edition version**: 26.x and whatever comes next, 1.21 back to 1.0, Beta, Alpha, and the first test builds (rd-132211), plus the April Fools versions. Each runs on the Java Mojang made for it (Java 8 up to 1.16, then 16, 17, 21 and 25), which Gravity downloads. Profiles can use **Fabric (1.14 and newer), NeoForge (1.20.2 and newer) or Forge (1.6.4 and newer)** (or no loader): Gravity runs their official installers itself, patching the game the way the Minecraft launcher does, and Discover and updates filter Modrinth by the profile's loader. It's written in Rust (Tauri 2) and has:

- **Mods you can switch while you play.** Turn mods on or off, remove them, or download new ones from Modrinth (required dependencies come along) while the game is open. Then press **Restart with changes**: Gravity saves and closes Minecraft (the same as clicking X), applies the changes, reopens it and puts you back in the same world or server.
- **Customize everything** (nine theme presets in the public edition, the full editor in the personal one). Accent colors, background gradients (linear, radial or conic, with as many color stops as you like, animated or still), panel color, opacity and glass blur, corner roundness, font, glow, button style, and the sidebar layout. It includes 9 presets, and you can save your own or copy and paste a theme as JSON.
- **Remote Play over Tailscale** (personal edition). Stream the game window to a browser on any of your tailnet devices and play with keyboard and mouse. The video is H.264, decoded by the browser.
- **Move from Lunar Client.** Imports a Lunar profile's mods (with their on/off state), worlds, resource and shader packs, `options.txt`, servers and configs.

## Download & install

Get the newest **Gravity-Client-Setup-&lt;version&gt;.exe** from [Releases](https://github.com/etfhanstorz/gravity-client/releases/latest) and open it.

Windows may say **"Windows protected your PC"**. Gravity isn't signed with a paid certificate, so Windows doesn't recognise it yet. Click **More info**, then **Run anyway**. The installer needs no admin rights, and Gravity opens when it's done. After that, Gravity updates itself from this page's releases.

You need Windows 10 or 11 and a Microsoft account that owns Minecraft: Java Edition. Mods, modpacks, shaders and packs come from Modrinth, with no account or key needed.

Every release is built from this repository by GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)), so you can check what's in it.

**View only.** The code is here so you can see what Gravity does. It has no license: © 2026 etfhanstorz, all rights reserved. You may read it, but not copy, change or redistribute it.

## Editions

This code builds two editions of Gravity:

| | Public (the release) | Personal |
|---|---|---|
| Mods, Discover, Profiles, Vanilla, Accounts | ✓ | ✓ |
| Discover sources | Modrinth | Modrinth and CurseForge |
| Themes | Presets | Full editor, saved and shared themes |
| Lunar | Import a profile (mods are copied) | Import, mod sync with Lunar, Play through Lunar |
| Gravity AI, Remote Play | | ✓ |
| Updates | From GitHub Releases | From the source folder it was built from |

The edition is a Cargo feature: `personal` is the default, and the release is built with `--no-default-features --features public`. The public edition also refuses the personal-only commands in the backend, not only in the UI, and records nothing about the folder it was built in.

## Discover

Search Modrinth for **mods, modpacks, shaders, resource packs and data packs** that work with the selected profile's Minecraft version (and loader, for mods):

- **Mods** go in `mods`, with their required dependencies.
- **Shaders** go in `shaderpacks`; Gravity adds Iris (and Sodium) to Fabric and NeoForge profiles that don't have it.
- **Resource packs** go in `resourcepacks` (turn them on in the game under Options > Resource Packs).
- **Data packs** go into a world you pick (`saves/<world>/datapacks`).
- **Modpacks** install as a new profile: Gravity downloads the `.mrpack`, sets the Minecraft version and loader it asks for, downloads its files and unpacks its settings.

For profiles synced with Lunar, shaders and resource packs are also copied into the Lunar profile's game folder, so Lunar's game sees them.

**Modpacks > For you** recommends packs from what you already play: the modpacks you installed in Lunar (Lunar records which Modrinth project each came from), the mods Lunar downloaded from Modrinth, and your Gravity profiles' mods. Their Modrinth categories make a taste profile; packs are scored on how well they match (rarer categories count more than ones nearly every pack has), packs you already have are left out, server-only packs are skipped, and each pick says why, e.g. "Combat and quests, like Medieval MC and Better MC". Picks are cached for six hours; **Refresh picks** looks again. Lunar's database is only read.

### CurseForge

Personal edition only: CurseForge's API terms don't allow sharing a key, so the public release leaves CurseForge out. Discover has a **Modrinth / CurseForge** switch. CurseForge needs your own free API key from <https://console.curseforge.com> (Settings → CurseForge; stored in `settings.json`, never shown again in the UI). The search box also takes a project ID (under About Project on a CurseForge page). CurseForge gives some new keys everything except search; Gravity says so when that happens, and searching by ID still works. Mods come with their required dependencies (Fabric API is taken from Modrinth so Lunar-shared profiles keep it to themselves, and a dependency you already have under another file name isn't added twice). Shaders, resource packs and data packs go where Modrinth ones do; modpacks become new profiles. Gravity remembers what it installed from CurseForge in the profile's `curseforge.json`. Some authors only allow downloads from CurseForge itself: those files have no download link, so Gravity says which ones and you get them from their CurseForge page.

### Updates and compatibility

On the Mods page, **Updates** finds newer builds of your mods on Modrinth, plus CurseForge for mods Gravity installed from there (when you've saved a key). **Problems** reads what each mod says it needs (`fabric.mod.json`, `META-INF/(neoforge.)mods.toml`, and the jars bundled inside, like Fabric API's modules) and checks it against the profile and your other mods:

- a mod that needs another mod that isn't there (**Add** finds it on Modrinth and checks it's the right mod before keeping it)
- a mod that needs a newer version of another mod (**Update** gets the newest build of that one), or an older one (it updates the mod that asks instead)
- a mod made for a different Minecraft version, or for another loader (a NeoForge jar in a Fabric profile is skipped by the game)
- the same mod in twice (**Turn off** the older copy), mods that say they don't work together, and a loader older than a mod wants

**Auto-update** (on by default; the switch on the Mods page or Settings) runs before each Play and when Gravity starts, at most once an hour per profile: it updates every mod (Modrinth, and CurseForge with a key), gets the newer build a mod needs of another mod, adds mods that are missing, and moves to the newest loader. It never turns mods off or swaps one for another loader's build: those fixes stay yours to press. It gives up after 45 seconds rather than hold up Play. Replaced files go to the profile's `removed-mods` folder, so you can put one back.

## Vanilla

The **Vanilla** page lists plain Minecraft: every supported release (snapshots behind a switch) plus Mojang's April Fools versions (24w14potato, 25w14craftmine, 26w14a and older). It also has an **Alpha & Beta** filter for the 2009–2011 versions. Play makes a `Vanilla <version>` profile, so each version keeps its own worlds, and always starts it with Gravity's own launcher (never Lunar: Lunar can't run the April Fools versions). That needs a Microsoft sign-in, so the page stays locked until Mojang approves your app ID.

### Old versions

Versions before 1.19 use an older game format. Gravity handles it the way Mojang's launcher does: it unpacks native libraries from their jars, passes old-style arguments (before 1.13), lays assets out as plain files where the game expects them (before 1.7.3; before 1.6 in the profile's `resources` folder), and runs them on Java 8. For 1.7 to 1.18.0, whose log4j has the Log4Shell hole, it starts the game with Mojang's log config, which closes it (the game then prints its log as XML, which Gravity turns back into normal lines). Gravity's memory settings use ZGC; on Java 8 it uses G1 instead. Forge for 1.12.2 and older comes from Forge's older installers, which only hold the Forge jar and its version file. `cargo run -p gravity-core --example old_versions -- 1.12.2 forge:1.7.10 b1.7.3` installs versions and checks everything a launch needs without starting the game.

## Gravity AI

**Ask AI** answers questions with your own AI server (Settings → AI: address, model list, default model, token). Each question is sent as plain text with `Authorization: Bearer <token>` (and `X-Model`), together with the latest Minecraft: Java Edition news and patch notes from Mojang's launcher feeds, your current profile's version and enabled mods, and the last few messages. The page also shows the news; release and snapshot notes open inside Gravity. The token stays in Gravity's settings file and is never sent to the UI.


**Game logs.** When you ask about a crash, an error, a world that won't load and the like (or press **Log** next to the question box), Gravity reads the newest `logs/latest.log` from your Gravity profiles and Lunar profiles. If that log is clean because the game was started again since, it reads the one before it (`logs/<date>-N.log.gz`). It also reads a crash report written at the same time. It sends a short summary rather than the whole log: errors and warnings that matter, each exception's root cause, the code from mods in the stack trace, and how many times each happened. Your player name, Windows user name and anything that looks like a token are hidden. The profile the log came from is described with its mods, so the AI can name the mod at fault.
## Run it

```powershell
cargo run -p gravity-client            # dev build
```

To install Gravity as a normal Windows app (Start menu, desktop shortcut, pin to taskbar, uninstall from Settings > Apps):

```powershell
pwsh scripts/install.ps1               # install, or update the installed app, then open it
pwsh scripts/install.ps1 -Full         # always go through the installer
pwsh scripts/install.ps1 -NoInstall    # only build target/release/bundle/nsis/Gravity Client_<version>_x64-setup.exe
```

It installs for your Windows user only (no admin prompt) into `%LOCALAPPDATA%\Gravity Client`, without the setup wizard. Run it again after changing Gravity: once Gravity is installed, the script builds only the app and swaps the new `gravity-client.exe` into that folder (it waits for you to close Gravity first), which takes seconds. Your profiles and settings are kept. Release builds are incremental, so only Gravity's own code is recompiled. The first run also installs Tauri's packaging tool (`cargo install tauri-cli --version "^2" --locked`).

### Gravity updates itself

The personal edition updates from the source folder it was built from. Each build records a fingerprint of its source files (`app/build.rs`, `app/src/fingerprint.rs`). Every couple of minutes Gravity compares that with the folder. When files have changed and edits have settled for a minute and a half, a banner says **Gravity update ready**. **Update now** opens a window that runs `install.ps1 -FromGravity`: it builds, asks Gravity to close, swaps the app and opens it again. If the build fails, that window shows why and Gravity is left as it was. Settings → Gravity updates shows the version, when it was built and which files changed. It won't update while Minecraft is running from Gravity, and a dev build (`cargo run`) has nothing to update.

The public edition checks this repository's latest release every few hours (`latest.json`). **Update now** downloads the installer, checks its signature against the key built into Gravity, installs it and reopens Gravity.

### Releasing the public edition

1. Bump the version in `Cargo.toml` and commit.
2. `pwsh scripts/release.ps1 -Notes "What's new"` tags the commit `v<version>` and pushes it. GitHub Actions builds the installer and publishes the release, with the install steps (`.github/release-header.md`) above your notes.

`pwsh scripts/release.ps1 -Test` builds a test copy of the public edition into `dist-test\` that installs next to the personal edition as **Gravity Client Test**, with its own data folder (`%APPDATA%\GravityClientTest`), and never updates itself.

`pwsh scripts/release.ps1 -DryRun` builds the same signed installer and `latest.json` into `dist-public\` without pushing anything. To check the updater against a `latest.json` (it must be offered, and its signature must check out): `cargo run -p gravity-client --no-default-features --features public --example update_check -- <url>`.

The workflow needs the repository secret `TAURI_SIGNING_PRIVATE_KEY` (the update signing key, kept at `%USERPROFILE%\.tauri\gravity-updater.key`) and the variable `GRAVITY_MS_CLIENT_ID` (the Azure app ID, built into the public edition). **Back up the signing key:** without it, public copies of Gravity can't accept updates. Its public half is in `app/tauri.conf.json`.

Game files live in `%APPDATA%\GravityClient` (set `GRAVITY_HOME` to use another folder):

| Folder | What's in it |
|---|---|
| `instances/<profile>/.minecraft` | Each profile's game folder (mods, saves, packs, options) |
| `versions`, `libraries`, `assets`, `runtimes` | Shared Minecraft files and Mojang's Java runtimes |
| `settings.json`, `accounts.json` | Settings and theme, and accounts |

## Microsoft sign-in (one-time setup)

Every launcher needs its own Microsoft app ID to sign in. Gravity can't ship one, so you make your own:

1. Go to [Azure portal → App registrations](https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade) → **New registration**.
   - Supported account types: **Personal Microsoft accounts only**.
   - Leave the redirect URI empty.
2. In the app, go to **Authentication** → turn on **Allow public client flows** → Save.
3. Copy the **Application (client) ID** into Gravity → Settings → Microsoft sign-in.
4. Ask Mojang to allow the app to use the Minecraft API: <https://aka.ms/mce-reviewappid>. Until they approve it, sign-in gets as far as Xbox and then Minecraft refuses it. Sign in once anyway: Gravity keeps that Microsoft sign-in (in `accounts.json`, never sent anywhere but Microsoft and Mojang), retries it every hour while it's open (Accounts → **Check now** to retry right away), and shows a green **You're allowlisted!** banner on every page once Mojang accepts. Click **Sign in as <name>** on it to finish; the banner goes away once you're signed in.

**Playing through Lunar (for now).** With *Settings → Play starts Minecraft through Lunar Client* on (the default), Play sends Lunar a `lunarclient://launch?profile=…` link, so Lunar starts that profile's game with your Lunar sign-in, with its launcher left in the background. Each Gravity profile plays in the Lunar profile it was imported from, else Lunar's profile for the same version; pick another on the Profiles page. Gravity only reads Lunar's profile list (`~/.lunarclient/db/profiles.db`), never its accounts. Gravity's own mod changes don't reach Lunar's copy of a profile.

Gravity has no offline accounts: every launch needs a signed-in Microsoft account that owns Minecraft: Java Edition (Mojang's rules for approved app IDs). So the game can't be launched from Gravity until Mojang approves your app ID.

## Remote Play

1. Turn on HTTPS certificates for your tailnet if you haven't (admin console → DNS → HTTPS Certificates). Browsers only decode video on HTTPS pages.
2. In Gravity, open **Remote Play** → **Start streaming**. Gravity runs
   `tailscale serve --bg --https=7443 http://127.0.0.1:7420`, which publishes the stream at `https://<your-pc>.<tailnet>.ts.net:7443`, reachable only from your tailnet. Your other `tailscale serve` entries aren't touched. **Stop** removes the entry again.
   - If Windows says access is denied, run that command once in an administrator terminal.
3. On the other device, open the link in Chrome, Edge or Safari, enter the PIN shown in Gravity, and click the game to take control. Use **Fullscreen** so Esc goes to the game (hold Esc to leave fullscreen).

How it works: Windows Graphics Capture grabs the game window, even when other windows cover it. OpenH264 encodes it and a WebSocket carries it to the browser, which decodes it with WebCodecs. Your keys and mouse come back over the same socket and are typed into the game with `SendInput`, **only when the Minecraft window is in front**, and anything still held is released when you disconnect. Resolution, frame rate and bitrate are on the Remote Play page.

Not done yet: game audio isn't streamed.

## Moving from Lunar

**From Lunar** lists your Lunar profiles for 1.20.x, 1.21.x and 26.x and imports each with the loader its mods are for (Fabric, Forge or NeoForge). **Import** copies the profile (worlds, packs, settings) into a new Gravity profile, skipping Lunar's internals (logs, `game-versions`, `overrides`).

**Mods stay in sync with Lunar.** An imported profile's `mods` folder is a link (a Windows junction) to the Lunar profile's `mods` folder, so there is one copy of every mod: adding, updating, removing or switching off a mod in Gravity does the same in Lunar, and the other way round. Profiles imported before this existed are linked when Gravity starts: mods Gravity had that Lunar didn't are added to Lunar (matched by mod id, so an older copy never lands next to a newer one), Gravity's old copy is kept in `mods.before-lunar-sync`, and nothing already in Lunar's folder is changed or removed. Turn **Share mods with Lunar** off on the Profiles page to give the profile its own copy again. Deleting the profile removes only the link, never Lunar's mods.

Lunar supplies Fabric API itself, so for synced profiles Gravity keeps its own Fabric API in `gravity-mods` (outside Lunar's folder) and adds it with `-Dfabric.addMods` only when Gravity starts the game. Gravity never reads Lunar's account tokens; sign in again in Gravity.

Lunar's own built-in features (its HUD mods, cosmetics, and so on) are part of Lunar and can't be brought over. Fabric mods such as Sodium, Iris and Mod Menu come along fine.

## About "without restarting"

Minecraft (Fabric) reads its mod list once, when it starts; no loader can add or remove mods from a running game. So Gravity lets you make every change while the game runs and then makes the restart cost a single click, saving and putting you back where you were.

## Layout

```
crates/gravity-core     versions, install, Java, launch, profiles, mods, compatibility, Modrinth, CurseForge, accounts, Lunar import
crates/gravity-stream   window capture, H.264, WebSocket server, input injection, tailscale serve
app/                    Tauri app (commands/events)
ui/                     launcher UI (plain HTML/CSS/JS, no build step); mock.js lets you preview it in a browser
web/                    the Remote Play web page (built into the stream server)
scripts/                install.ps1 (your own build), release.ps1 and package-release.ps1 (public releases)
.github/                the release workflow and the install steps shown on each release
```

Checks: `cargo test -p gravity-core -p gravity-stream`, and `cargo build -p gravity-client --no-default-features --features public` for the public edition. With a signed-in account, for an end-to-end run (Lunar import, mods, launch and stream on 127.0.0.1:7420):
`cargo run -p gravity-client --example e2e -- <lunar-profile> <seconds>`.
