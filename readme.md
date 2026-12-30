# Exiled Overlay

A price-check overlay for **Path of Exile 2** on Linux, for **Niri** and **KDE Plasma 6** (Wayland). Hover an item in the game, press a key, and a small native panel shows what it's worth.

Built in Rust with GTK4 on a layer-shell surface: native widgets only, with no browser engine, no WebKit and no Electron.

**Not Exiled Exchange 2.** Exiled Overlay is a separate project. It isn't Exiled Exchange 2, and it isn't connected to or endorsed by it or its author. It only learned from its open-source code (see [Credits](#credits)).

**Not made by Grinding Gear Games.** Exiled Overlay is a fan-made tool. It isn't made, endorsed or supported by Grinding Gear Games. Path of Exile and Path of Exile 2 belong to Grinding Gear Games.

![Pricing a rare ring: its mods as filters you can tick and adjust, and the live listings below](docs/images/price-checker.png)

## What it does

- **Prices anything you hover.** Press **Ctrl+Alt+D** over an item in the game.
  - **Currency, fragments, gems and other exchange items** are priced from poe.ninja, in divines, exalts and chaos, with the 7-day change.
  - **Gear** is searched on the official trade site, with the item's mods filled in as filters you can tick, adjust and search again.
  - **Open on Trade** opens the same search on the trade website, with your filters already set.
- **Respects the trade site's limits.** Every request is checked against GGG's published rate limits before it's sent. If a search wouldn't fit, nothing is sent and the panel counts down until you can price again. Searches only run when you press Search; ticking a box never sends one.
- **Follows the game.** The panel opens on the monitor the game is on.
- **History:** every search is kept as a snapshot you can reopen, sorted into folders by item.
- **Sales** (needs your POESESSID): a tab in History showing what you've sold on the trade site, what it brought in this league (in divines, with a ledger of each currency) and past leagues' totals. Optional **Sales notices** (experimental) tell you when something sells while the game is closed. They're off by default. The overlay checks once when it starts, then about every 18 minutes, and only while the game is closed, so a sale notice may arrive late: up to about 18 minutes after the sale, or not until the overlay next starts if it wasn't running. Sales made while you play get no notice; the game shows those.
- **Market:** a poe.ninja view of currency movers and trade volumes, with a watchlist. Optional **Market alerts** notify you when a starred item moves, even while you're not playing. Click the alert to open the overlay on that item. They're off by default, and they only ever check poe.ninja, never the trade site.
- **Themes:**
  - System (follows your desktop), Light, Dark, Wraeclast and nine endgame themes.
  - **From a loot filter** (experimental): colours taken from your own `.filter` file.
  - **From a theme file:** your own colours in a small text file.
- **Declutter:** hide the Market or History buttons if you only want press-key, see-price.
- **A first install guide** walks you through the league, your keys, the panel, an optional trade account, notifications and the theme. It also sets up your keys in Niri or KDE Plasma for you and tests them.

## Screenshots

**History:** every search is saved by item, with the filters you used and the prices found.

![A saved search opened in History, with the filters used and the prices found](docs/images/history-details.png)

**Sales** (needs your POESESSID): what you've sold on the trade site, and what it brought in this league.

![The Sales tab: earned this league, today and in the last 7 days, and each sale](docs/images/sales.png)

**Market:** poe.ninja's movers, volumes and your watchlist, beside the price checker and History.

![The Market's movers, beside the price checker and History](docs/images/market.png)

![The Market's watchlist: Chaos and Exalted folded into families, Divine Orb opened](docs/images/market-watchlist.png)

**Themes:** the default, System, follows your desktop's colours. Shown here with Wraeclast, Abyss, Breach and Vaal Temple. There are more, plus your own.

| | |
|---|---|
| ![Wraeclast](docs/images/theme-wraeclast.png) | ![Abyss](docs/images/theme-abyss.png) |
| ![Breach](docs/images/theme-breach.png) | ![Vaal Temple](docs/images/theme-vaal-temple.png) |

## Requirements

- **Niri** or **KDE Plasma 6** (Wayland session), on Linux. The overlay detects which one you're on; you can also pick it in Settings → General → Desktop.
- **GTK 4** (4.12 or newer) and **gtk4-layer-shell**.
- **wl-clipboard** (`wl-copy` / `wl-paste`).
- **git**, **Rust** (stable) and the basic build tools (`base-devel` on Arch), to download and build it.
- **Access to `/dev/uinput`**, so the overlay can press the game's copy key for you (see below).
- **An internet connection the first time it starts:** it downloads GGG's item and stat lists and poe.ninja's prices before it can price anything.

**Tested desktops:**

- **Niri** (tested on 26.04): works.
- **KDE Plasma** (tested on 6.8.4, Wayland): works, with a few known issues (see [Known issues on KDE Plasma](#known-issues-on-kde-plasma)).
- **Hyprland, Sway and other desktops: not supported.** On them the price-check key refuses to press anything; the Market and History still open.

On Arch-based systems:

```sh
sudo pacman -S --needed base-devel git gtk4 gtk4-layer-shell wl-clipboard rust
```

## Install

One command, in a terminal:

```sh
git clone https://github.com/usr-field/exiled-overlay.git && cd exiled-overlay && bash install.sh
```

It builds the overlay and adds **Exiled Overlay** to your app launcher. Everything goes in your home folder (`~/.local`); it needs no sudo. If something it needs is missing, it says what to install.

- **Update:** in that folder, `git pull --ff-only && bash install.sh`. Quit the overlay (tray → Quit) and open it again. If git says it can't fast-forward, your copy has changes of its own or the project's history changed: nothing was changed, so don't force it; a fresh clone is the safe way back.
- **Uninstall:** `bash uninstall.sh`. Your settings and history are kept; it lists where they are.
- **Opening it again while it runs** just brings up the panel.
- **Hearing about updates:** when a new version is out you get one notification, and a "!" beside the Settings cog until you update. Settings → Updates copies the command for you. It never installs anything by itself.

### Let it press the copy key (uinput)

When you press the price-check key, the overlay presses **Ctrl+Alt+C** in the game for you: the game's "advanced copy", which puts the item's text on the clipboard (if the game ignores it, plain **Ctrl+C**). It does this through the kernel's virtual keyboard (`/dev/uinput`), which your user needs permission to use. The overlay only ever presses those keys, and only when Path of Exile 2 is the window in front: with anything else in front, it presses nothing and says so.

**With Steam installed this usually works already.** Steam's device rules give whoever is logged in at the desktop this permission. They come in the `steam-devices` package (on Arch it's in the multilib repository); most Steam installs bring it along, but if the install script says `/dev/uinput` isn't writable, check that it's installed: `sudo pacman -S steam-devices`. It can also be installed on its own, without Steam.

**Without Steam** (GGG's standalone launcher through Wine, Lutris or Heroic), no Steam rule gives you this permission. Install `steam-devices` on its own, or add the rule below. The install script checks and tells you.

If it doesn't work yet, add this one rule, then log out and back in (or reboot):

```sh
echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/60-uinput-uaccess.rules
```

It's the same rule Steam uses. It gives the person logged in at the desktop, and no one else, access to the virtual keyboard. Know what that means: any program you run could use it to type into other windows.

**Don't add yourself to the `input` group for this.** Some older guides say to. That group can read every keyboard and mouse, so every program you run could see every key you type, passwords included. If you joined it only for this overlay, add the rule above, then leave the group with `sudo gpasswd -d "$USER" input` and log out and back in. Some other tools rely on that group, so check before you leave it.

## First run

1. **Open it** from your app launcher, or run:

   ```sh
   exiled-overlay
   ```

   It can stay open while you play, quit the game and come back later. The Market and History work without the game. Price checks need the game focused, with your mouse over an item. The overlay never starts itself with your desktop.
2. **The first install guide opens.** Pick your league, then let it set up your keys. It asks before changing anything, and asks you to press both keys within 20 seconds; if you don't, the change is undone.
   - **On Niri** it adds one line to your Niri config, which includes a separate file holding the overlay's keys. It checks the result with Niri itself and keeps a backup.
   - **On KDE Plasma** it registers the keys with KDE's own shortcut service, like any KDE app. They show up in System Settings → Keyboard → Shortcuts under **Exiled Overlay**, where you can also change them. No file is changed.
3. **Finish** opens the panel. You're ready.

The first start needs an internet connection (see [Requirements](#requirements)).

To set the keys up yourself on Niri instead, add this to your Niri config:

```kdl
binds {
    Ctrl+Alt+D repeat=false { spawn "exiled-overlay" "--price-check"; }
    Ctrl+Alt+X repeat=false { spawn "exiled-overlay" "--dismiss"; }
}
```

`repeat=false` makes a held key run once. The overlay also ignores a press while a price check is still running.

On KDE Plasma, use **Settings → Key binds** in the overlay, or System Settings → Keyboard → Shortcuts → Exiled Overlay.

## Using it

| Key | What it does |
|---|---|
| **Ctrl+Alt+D** | Price the item under your mouse |
| **Ctrl+Alt+X** | Close the panel |
| **Middle-click** on the panel | Close the panel (Settings → Window; inside a text box it still pastes) |

You can change both keys under **Settings → Key binds**.

**Don't bind a game action to the C key** (for example the inventory). The price check presses Ctrl+C in the game, and the game sometimes catches the C on its own: with the inventory on C, a price check can close your inventory instead of pricing the item, and the panel shows the last item you priced.

- **On gear:** the panel lists the item's mods with checkboxes. Tick the ones that matter, adjust the numbers, and press **Search**. A few mods that usually carry value start ticked, but you decide what to price.
- **The tray icon** (optional, Settings → Startup): click it to open the panel; right-click for Open, Settings and Quit.
- **The guide again:** Settings → Startup → First install guide → Show again.

## Trade account (optional)

Without an account, the trade site allows only a few searches before it asks you to wait. If you add your **POESESSID** (a cookie from pathofexile.com, while you're logged in), you get your account's larger allowance.

- It's stored in one file readable only by you: `~/.config/exiled-overlay/poesessid`.
- It's sent only to pathofexile.com, never shown and never logged.
- It also lets the Sales tab read your own sales history. That shows only your sales, never the buyer.
- Remove it any time in Settings.

### How to get your POESESSID

1. Log in at [pathofexile.com](https://www.pathofexile.com) in your browser.
2. Press **F12** to open the browser's developer tools, then find the site's cookies:
   - **Firefox:** the **Storage** tab → **Cookies** → `https://www.pathofexile.com`.
   - **Chrome, Brave and other Chromium browsers:** the **Application** tab → **Storage** → **Cookies** → `https://www.pathofexile.com`.
3. Find the row named **POESESSID** and copy its **Value** (a long string of letters and numbers).
4. Paste it into the overlay: **Settings → Trade account → Session cookie (POESESSID)**, or the trade account step of the first install guide.

Treat it like a password: anyone who has it is logged in as you on the website. Logging out on the website can end the session; if the overlay says your POESESSID stopped working, copy a fresh one the same way.

**Brave and ad blockers.** Brave Shields, and extensions that block or randomize cookies, can strip or change the trade site's cookies. The POESESSID you copy may then not work, or stop working soon after. Turn Brave Shields off for the Path of Exile site only (the lion icon in the address bar, while you're on pathofexile.com), allow the site in any cookie extension, log in again and copy a fresh POESESSID. With that, you'll almost never have issues.

## Privacy

- The overlay talks to these sites only:
  - **pathofexile.com**: the trade search, GGG's item lists and, with a POESESSID, your own sales history.
  - **web.poecdn.com**: GGG's image server, for item pictures.
  - **poe.ninja**: prices, and pictures of items GGG has none for (assets.poe.ninja).
  - **GitHub**: checks for a newer version when the overlay starts and once a day. It sends only the program's name and version.
- It never shows, logs or stores another player's account or character name.
- Nothing is sent anywhere else. There are no analytics.

## Files

| Where | What |
|---|---|
| `~/.config/exiled-overlay/config.toml` | Your settings (the Settings window writes it) |
| `~/.config/exiled-overlay/niri-binds.kdl` | Your key binds on Niri, included by your Niri config (on KDE Plasma, KDE keeps them) |
| `~/.config/exiled-overlay/themes/` | Your own theme files (see the README inside) |
| `~/.config/exiled-overlay/history.json` | Search history |
| `~/.config/exiled-overlay/sales.json` | Your sales and each league's totals |
| `~/.cache/exiled-overlay/` | Price data, GGG's item and stat lists, item pictures |

The settings folder (`~/.config/exiled-overlay/`) and every file in it are readable only by you; the overlay closes anything left open each time it starts.

## After a game patch

GGG's item and stat lists update themselves. To refresh them by hand:

```sh
exiled-overlay --refresh-static
```

## Known issues on KDE Plasma

- **A rare stray click on the "All groups" dropdown** in the Market.
- **A one-frame window flash** when the Market opens.
- **The window sometimes shifts left** while the Market is open, and moves back when it closes.

More testers are welcome: if you play on Plasma, reports help.

## Limits

- **Niri and KDE Plasma 6 only.** Price checks, the panel's monitor placement and the key setup rely on one of the two. Hyprland, Sway and other desktops are not supported.
- **The game as its own window.** Price checks know the game by its window: Steam (Proton), Wine, Lutris or Heroic. Inside gamescope the overlay can't tell the game is in front, so it presses no keys.
- **The trade site may throttle sustained use** beyond its published limits. When that happens, the panel says how long until you can price again.
- **Some classes don't exist in the game yet** (swords, flails, axes). They're handled ready for when GGG adds them, but they're untested.
- **Loot-filter themes** have only been tested with NeverSink / FilterBlade filters. Reports from other filters are welcome.

## Credits

The price-check behaviour was informed by studying **Exiled Exchange 2** (Kvan7) and **Awakened PoE Trade** (SnosMe), both MIT-licensed. This project is written from scratch in Rust; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Prices come from [poe.ninja](https://poe.ninja). Trade searches use the official Path of Exile trade site.

This project is not affiliated with or endorsed by Grinding Gear Games. Path of Exile is a trademark of Grinding Gear Games.

## License

MIT. See [LICENSE](LICENSE).
