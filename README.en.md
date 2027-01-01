<div align="center">

[Українська](README.md) · **English**

# RustGameLauncher

[![CI](https://github.com/TIGERuaLviv/RustGameLauncher/actions/workflows/ci.yml/badge.svg)](https://github.com/TIGERuaLviv/RustGameLauncher/actions/workflows/ci.yml) [![Rust](https://img.shields.io/badge/Rust-2024-b7410e?logo=rust&logoColor=white)](https://www.rust-lang.org/) [![egui](https://img.shields.io/badge/UI-egui-2376ab)](https://github.com/emilk/egui) [![Windows 11](https://img.shields.io/badge/Windows-11-1575d3)](https://github.com/TIGERuaLviv/RustGameLauncher/releases/latest)

**See who’s playing, check your progress and launch a game from your desktop.**

Steam and Epic Games widget for Windows 11 · English and Ukrainian · Vertical cards or a horizontal dock

[**Download for Windows 11**](https://github.com/TIGERuaLviv/RustGameLauncher/releases/latest/download/steam-pulse.exe)　·　[All releases](https://github.com/TIGERuaLviv/RustGameLauncher/releases)　·　[Getting started](#start)

<img src="media/dock.gif" alt="RustGameLauncher dock with a profile, game shortcuts and friends in four accent colors" width="960">

</div>

**RustGameLauncher** · [Rust](src) · [MIT](LICENSE) · [v0.2.10](https://github.com/TIGERuaLviv/RustGameLauncher/releases/tag/v0.2.10)

### New in 0.2.10

Steam and Epic friends share one list. Enable **Games → Epic Games** to show installed games and opt into automatic connection. Epic must stay signed in and running. The widget reads the Friends panel via Windows accessibility every three seconds (with cached window handles). Epic may briefly appear during connection. Click the yellow indicator to retry.

**Metrics** combines Steam wishlist discounts with regional Epic giveaways. Claim games on the official store page. Earlier screenshots show the Steam Pulse interface.

## One library, three layouts

| Quick Launch | Progress across five games | Activity over 14 days |
|:---:|:---:|:---:|
| [![Nine game shortcuts, a chart and two achievements](media/home.png)](media/home.png) | [![Five games with cover art and progress rings](media/games.png)](media/games.png) | [![Three recent games, a playtime chart and achievements](media/stats.png)](media/stats.png) |
| Launch a favorite from your desktop. | See how close you are to 100%. | Compare two weeks and review recent unlocks. |

Select a screenshot to see it at full size. These examples show the Ukrainian interface with a real library and identifying details hidden. The animated dock uses demo data.

<a id="start"></a>
## Getting started

1. Download **steam-pulse.exe** from [GitHub Releases](https://github.com/TIGERuaLviv/RustGameLauncher/releases/latest). Save it in a folder you can write to so the app can install updates.
2. Launch RustGameLauncher. Select **English** in settings. You can explore **Demo Mode** without a key or any requests to Steam.
3. To connect your account, enter your **SteamID64** and [Steam Web API key](https://steamcommunity.com/dev/apikey) under **Account**. Test the connection and save your settings.
4. Choose games and shortcuts under **Games**. Enable cards under **Metrics** and drag the ≡ handles to arrange them. Use **Window** to adjust size, style and placement.

Install the Steam client to launch games, open chats and follow Steam links. Your [Steam privacy settings](https://steamcommunity.com/my/edit/settings) determine which friends, games and achievements the widget can display.

## Features

### Friends and notifications

- Show 3, 5 or 7 friends with avatars, status and game titles. Filter the list to people currently in a game.
- Choose whether a click opens a chat or a profile. Right-click for more actions.
- Get Windows notifications when a friend comes online or starts playing. Limit alerts to favorites if you prefer.
- Friend activity stays responsive at **3 seconds** whenever the widget is visible (including while gaming), and slows down in the tray (**20 s** idle / **30 s** gaming with alerts enabled, or paused without them). Steam delays, private friend lists and API rate limits can extend the wait.

### Library and Quick Launch

- See the current game, session length, total hours and concurrent player counts when available.
- Choose recent, most played or pinned games. Search by name.
- **Quick Launch** supports 3, 5, 7, 9, 10 or 12 slots. Search Steam and installed Epic games by name.
- Check Steam downloads and browse recent local screenshots. Open a screenshot or copy it to the clipboard.

### Playtime and achievements

The profile shows your Steam level, library size, lifetime hours and playtime over the last two weeks. Game cards include progress rings, unlock counts and links to each game's achievements.

Open **Settings → Metrics → Achievements Showcase → Order** to display up to two different achievements from the games shown in your widget.

| Mode | Selection |
|---|---|
| Rarest and latest | A rare achievement alongside a recent unlock |
| Latest | Your most recent unlocks |
| Rarest | Achievements earned by the smallest share of players |
| Most popular | Achievements earned by the largest share of players |

The showcase also counts tracked games with 100% completion. If Steam provides no global percentages, choose **Latest**.

Compare weeks with the 14-day chart, activity heatmap and streaks. Daily figures are estimates until enough local history is available. Rolling 30-day and 12-month totals build up from the day tracking starts and do not reset on the 1st of the month or January 1.

### Store and news

Track wishlist discounts, choose a store region and receive sale alerts. The news card brings together announcements and patch notes for the games on your dashboard.

### Desktop controls

| Setting | Options |
|---|---|
| Layout | Vertical cards, compact game and friends view, or horizontal dock |
| Appearance | Floating translucent cards or a frosted panel, adjustable transparency, accent themes or the Windows accent color |
| Size | Presets, custom dimensions, scaling and fit to monitor |
| Placement | Normal, always on top, pinned to desktop or anchored to a screen edge |
| Quick access | System tray, launch at sign-in and Quick Peek with Alt+Shift+S, Ctrl+Shift+S or Alt + backtick |
| Language | English and Ukrainian with live preview |

## Updates and local data

- With automatic updates enabled under **Account**, RustGameLauncher checks GitHub Releases on startup. It verifies the downloaded EXE against the separate `steam-pulse.exe.sig` signature. Starting with 0.2.4, the app restarts automatically after it installs a verified update. If Settings is open, the restart waits until you close it. A widget hidden in the tray stays hidden.
- Only the newest `<name>.<version>.bak` backup is kept alongside the executable; older `<name>.<version>.bak` and inactive `<name>.<pid>.pending` files are cleaned up on startup without touching unrelated files. Settings and playtime history live separately in your Windows user profile.
- Windows DPAPI protects the saved API key for your current Windows account. Enter the key again when moving to another computer.
- History and cached assets stay on your device. Keep your key, profile files and screenshots of the Account tab private.

## Build from source

Windows 11, Rust 1.95+ (MSVC), Visual Studio C++ Build Tools and Windows SDK.

```powershell
git clone https://github.com/TIGERuaLviv/RustGameLauncher.git
cd RustGameLauncher
cargo test --locked
cargo build --release --locked
.\target\release\steam-pulse.exe --demo
```

The repository includes only the public update verification key. Local builds are unsigned.

---

RustGameLauncher is an independent project. Steam is a trademark of Valve Corporation.
