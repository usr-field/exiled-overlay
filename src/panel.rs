// RULE ZERO incarnate: a GTK4 layer-shell surface with pure native widgets.
// The interactive price panel. Mouse-only by design —
// KeyboardMode::None, so the game keeps keyboard focus at all times
// (one exception: while Settings is open the panel may take the keyboard
// when clicked, so numbers can be typed — 2026-11-18; it goes
// back to None the moment Settings closes);
// dismissal stays Ctrl+Alt+x via the socket, or a middle click on the
// panel (a mouse click: the keyboard stays with the game). Pointer drives
// everything here.

use gtk4::prelude::*;
use gtk4::{Button, CheckButton, CssProvider, Label, ScrolledWindow, Window};
use gtk4::{gdk, glib};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::Sender;

use crate::history::{self, History};
use crate::panel_item::{self as pitem, ItemUi, ModRow, RelaxRung};

/// What the panel asks the search thread to do.
#[derive(Debug)]
pub enum PanelRequest {
    /// Run a trade search with the panel's CURRENT UI state (checkboxes +
    /// bounds). The worker owns the relax ladder and result processing.
    Search { ui: ItemUi, league: String },
    /// User picked a new league in the dropdown.
    SetLeague { league: String },
}

/// Shared mutable state behind an Rc — closures and methods all see one truth.
struct Shared {
    item: Option<ItemUi>,
    league: String,
    leagues: Vec<String>,
    request_tx: Option<Sender<PanelRequest>>,
    trade_url: Option<String>,
    /// What the user asked for at the last Search press (filters exactly
    /// as ticked, plus the league) — History records this, never the
    /// loosened search the ladder may have fallen back to.
    asked: Option<(ItemUi, String)>,
    /// Search History, loaded from history.json at startup.
    history: History,
    /// How many searches to keep (Settings → History).
    history_cap: usize,
}

pub struct Panel {
    /// The name label's loot-filter look for the item showing (empty when
    /// no filter theme applies).
    title_label_css: CssProvider,
    /// The item name showing (rarity, name, base, facts), to repaint it
    /// after a theme change.
    last_title: Rc<RefCell<Option<(String, String, String, crate::theme::ItemFacts)>>>,
    window: Window,
    title: Label,
    /// The item's gear picture beside its name (when one is cached).
    title_icon: gtk4::Image,
    info: Label,
    /// The priced item's icon, left of `info` (currency path).
    info_icon: gtk4::Image,
    info_row: gtk4::Box,
    /// Structured lines under/instead of `info` (prices with icons).
    info_extra: gtk4::Box,
    mods_scroll: ScrolledWindow,
    mods_box: gtk4::Box,
    status: Label,
    results: gtk4::Box,
    /// The "Price Results" card holding `results` (see `ResultsCard`).
    card: Rc<ResultsCard>,
    stale_lbl: Label,
    search_btn: Button,
    /// Countdown deadline while rate-limited (None = not limited).
    rate_until: std::cell::Cell<Option<std::time::Instant>>,
    /// True when the countdown is the overlay's own pacing (nothing was
    /// refused), false when GGG refused (a real lockout).
    pacing: std::cell::Cell<bool>,
    /// A search is in flight: the button stays grey until it reports back.
    searching: Rc<std::cell::Cell<bool>>,
    /// Calm one-line note shown while the Search button counts down.
    /// Resize grip state (see `grip`): the size the user asked for and
    /// the tallest mod list the current monitor allows.
    grip: Rc<GripState>,
    /// Left/right position the user dragged the panel to (see `place`).
    place: Rc<PlaceState>,
    trade_btn: Button,
    /// Opens the Market drawer (bottom-left).
    market_btn: gtk4::ToggleButton,
    /// Show one item in the Market: the All tab, searched to its name
    /// (a Market alert's click).
    market_focus: Rc<dyn Fn(&str)>,
    /// Opens History (top-right).
    history_btn: gtk4::ToggleButton,
    /// Was Settings open when the current price check began? Some(false):
    /// the user opened Settings while it ran, so the answer arriving must
    /// not pull them out of it (2026-11-21). None: no check.
    settings_at_check: Cell<Option<bool>>,
    league_lbl: Label,
    /// The overlay changed league by itself (`trade::league_change_note`), under the league name until the
    /// panel closes.
    league_note: Label,
    league_dd: gtk4::DropDown,
    /// The price view (sized by the grip).
    main_view: gtk4::Box,
    /// Forget resizing on close unless "Remember window size" is on.
    reset_size: Rc<dyn Fn()>,
    /// "Remember window size" (Settings → General), mirrored from config.
    remember: Rc<Cell<bool>>,
    /// The settings view and its slide over the price view (the cog).
    slide: Rc<SettingsSlide>,
    /// The cog (the tray's "Settings" presses it).
    settings_btn: Button,
    /// The "!" beside the cog while a newer version is out.
    update_btn: Button,
    /// Settings' list of sections (to open one directly).
    settings_list: gtk4::ListBox,
    /// The min and max columns of the current item's rows, sized as one so
    /// they line up under their headers (rebuilt with each item).
    columns: RefCell<Option<(gtk4::SizeGroup, gtk4::SizeGroup)>>,
    /// Folders the user has open (stay open when the list redraws).
    open_folders: Rc<RefCell<HistoryOpen>>,
    /// The latest search's folder (Settings → History → Open the latest
    /// item's folder): closed when a search of another item opens its own.
    auto_folder: RefCell<Option<String>>,
    history_scroll: ScrolledWindow,
    /// Search History sidebar: the list of entries and its scope note.
    history_list: gtk4::Box,
    history_note: Label,
    /// History → Sales: draw again (the league changed).
    sales_redraw: Rc<dyn Fn()>,
    /// History's Sales tab button (a sales notice's click picks it).
    sales_tab: gtk4::ToggleButton,
    state: Rc<RefCell<Shared>>,
}

// NOTE: r##"…"## is deliberate (battle-scar #3): plain r#"…"# detonates the
// moment markup strings containing "# land in this file.
const CSS: &str = r##"
/* The window itself is see-through: only the frame below is drawn, so
   the opacity slider (and the rounded corners) show the game behind. */
window {
    background-color: transparent;
    /* Text the overlay doesn't colour itself still wears the theme's ink,
       not the desktop's (a light theme needs dark text). */
    color: {{text}};
}
/* Controls restyle, option A (2026-12-21: "A for both"): the
   desktop's stock buttons, tabs, − / +, ticks and boxes are replaced by
   our own look, so they sit with the cards. Every colour is a theme role.
   These rules come first on purpose: the named buttons further down (the
   close cross, the trash, the star…) keep their own looks.
   - A button is a small card with a quiet outline in the frame colour.
   - The main action (Search, Start, Keep, Allow…) has a brighter outline. */
button {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 6%);
    background-image: none;
    border: 1px solid color-mix(in srgb, {{surface-raised}}, {{accent}} 35%);
    border-radius: 8px;
    box-shadow: none;
    text-shadow: none;
    color: {{text}};
    outline-color: {{accent/0.6}};
}
button:hover {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 14%);
    border-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 55%);
}
button:active {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 22%);
}
button:disabled {
    opacity: 0.5;
}
button.main-action,
button.suggested-action {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 10%);
    border-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 75%);
    color: {{text}};
}
button.main-action:hover,
button.suggested-action:hover {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 18%);
    border-color: {{accent}};
}
button.main-action:active,
button.suggested-action:active {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 26%);
}
button.flat {
    background: none;
    border-color: transparent;
}
button.flat:hover {
    background-color: {{tint/0.06}};
}
/* Tabs: the chosen one is a raised card in a dark groove. */
box.tabs {
    background-color: {{surface-sunken}};
    border-radius: 8px;
    padding: 3px;
}
/* The labels are see-through; the card under them (`glide_tabs`) glides. */
box.tabs button,
box.tabs button:hover,
box.tabs button:active,
box.tabs button:checked {
    background: none;
    border-color: transparent;
    border-radius: 6px;
    color: {{text-dim}};
    font-weight: 700;
    padding: 2px 6px;
    min-height: 22px;
}
box.tabs button:hover,
box.tabs button:checked {
    color: {{text}};
}
box.tabs box.tab-card {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 10%);
    border: 1px solid color-mix(in srgb, {{surface-raised}}, {{accent}} 35%);
    border-radius: 6px;
}
/* − value +: one dark inset holding two small raised keys. */
box.stepper-group {
    background-color: {{surface-sunken}};
    border: 1px solid color-mix(in srgb, {{surface}}, {{accent}} 16%);
    border-radius: 7px;
    padding: 1px;
}
box.stepper-group > button.stepper {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 10%);
    border-color: transparent;
    border-radius: 5px;
}
box.stepper-group > button.stepper:hover {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 22%);
}
/* Ticks: a dark square, filled with the theme's tick colour when on.
   Its size is ours, not the desktop style's, so it's the same on every
   desktop: 16 px, about a line of the 14 px filter text (2026-12-21: 20 px was "too big"). */
checkbutton > check {
    min-width: 16px;
    min-height: 16px;
    padding: 0;
    -gtk-icon-size: 12px;
    background-color: {{surface-sunken}};
    background-image: none;
    border: 1px solid color-mix(in srgb, {{surface}}, {{accent}} 35%);
    border-radius: 5px;
    box-shadow: none;
    color: transparent;
}
checkbutton:hover > check {
    border-color: color-mix(in srgb, {{surface}}, {{accent}} 60%);
}
checkbutton > check:checked {
    background-color: {{accent-bright}};
    border-color: {{accent-bright}};
    color: {{surface-sunken}};
}
/* Typing boxes and number boxes: dark insets; the frame colour on focus. */
entry,
spinbutton {
    background-color: {{surface-sunken}};
    background-image: none;
    border: 1px solid color-mix(in srgb, {{surface}}, {{accent}} 16%);
    border-radius: 7px;
    box-shadow: none;
    color: {{text}};
    outline: none;
}
entry:focus-within,
spinbutton:focus-within {
    border-color: color-mix(in srgb, {{surface}}, {{accent}} 70%);
}
spinbutton > text {
    background: none;
    border: none;
    box-shadow: none;
}
spinbutton > button {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 10%);
    border: none;
    border-radius: 5px;
    margin: 2px;
    min-width: 22px;
    min-height: 0;
    padding: 0;
}
spinbutton > button:hover {
    background-color: color-mix(in srgb, {{surface-raised}}, {{accent}} 22%);
}
/* One frame around the panel AND the History sidebar. */
#price-panel {
    background-color: {{surface/0.98}};
    border: 2px solid {{accent}};
    border-radius: 12px;
}
#panel-main {
    padding: 12px 6px 12px 16px;
}
/* History slides out of the panel's right edge. A shadow along its left
   side (drawn inside it — a layer-shell surface clips anything outside)
   makes it look tucked behind the panel and pulled out from the side. */
/* Market (2026-11-20: "make it look like our history tab"):
   the mirror of History — same background, shadow on the side facing
   the panel, History's cards, inset details, headings and arrows. */
#market-wrap {
    background-color: {{surface-deep/0.98}};
    box-shadow: inset -10px 0 10px -6px {{shadow/0.75}};
    border-radius: 10px 0 0 10px;
    padding: 12px 4px 12px 20px;
}
.mk-up {
    color: {{up}};
    font-weight: 700;
}
.mk-down {
    color: {{down}};
    font-weight: 700;
}
.mk-price {
    color: {{gold}};
    font-weight: 700;
}
.mk-star,
button.mk-star:hover,
button.mk-star:active {
    min-width: 22px;
    min-height: 22px;
    padding: 0;
    color: {{text-dim}};
    background: none;
    border-color: transparent;
    box-shadow: none;
}
button.mk-star:checked {
    color: {{gold}};
    background: none;
}
#market-wrap label.group-head {
    font-size: 10px;
    font-weight: 700;
    color: {{text-dim}};
}
/* History → Sales: the league line and GGG's rate limit under it
   (2026-12-21: grey with plenty, orange when low, the trash
   icon's red when used up). */
label.sales-head {
    color: {{text}};
    font-size: 14px;
}
label.sales-limit {
    font-size: 12px;
}
label.sales-limit.limit-plenty {
    color: {{text-dim}};
}
label.sales-limit.limit-low {
    color: {{warning}};
}
label.sales-limit.limit-out {
    color: {{danger}};
}
/* The scoreboard (sales step 2). */
label.sales-board-title {
    color: {{text-dim}};
    font-size: 12px;
    font-weight: 700;
}
label.sales-big {
    color: {{gold}};
    font-size: 30px;
    font-weight: 800;
}
label.sales-big-unit {
    color: {{text-dim}};
    font-size: 16px;
}
box.sales-tile {
    background-color: {{surface-sunken}};
    border-radius: 6px;
    padding: 5px 9px;
}
label.sales-tile-name {
    color: {{text-dim}};
    font-size: 11px;
}
label.sales-tile-value {
    color: {{text}};
    font-size: 15px;
    font-weight: 700;
}
box.sales-ledger-row {
    padding: 5px 0;
    border-bottom: 1px solid {{tint/0.06}};
}
label.sales-count {
    color: {{text}};
    font-size: 15px;
    font-weight: 700;
}
label.sales-ledger-name {
    color: {{text}};
    font-size: 14px;
}
label.sales-mirror {
    color: {{gold}};
    font-weight: 700;
}
label.sales-past-total {
    color: {{gold}};
    font-weight: 700;
}
label.sales-stat {
    color: {{text}};
    font-weight: 700;
}
#history-side {
    background-color: {{surface-deep/0.98}};
    box-shadow: inset 10px 0 10px -6px {{shadow/0.75}};
    border-radius: 0 10px 10px 0;
    padding: 12px 4px 12px 20px;
}
#price-title {
    color: {{text}};
    font-size: 15px;
    font-weight: 700;
}
/* The item's name on the price view: a step larger (2026-11-20);
   its colour is the item's rarity, set in the markup. */
#item-title {
    font-size: 17px;
    font-weight: 700;
}
#price-info {
    color: {{text}};
    font-size: 15px;
    font-weight: 600;
}
#league-label {
    color: {{text}};
    font-size: 18px;
    font-weight: 800;
}
#league-bar {
    margin-bottom: 2px;
}
#app-name {
    color: {{text-dim}};
    font-size: 11px;
}
/* History button: just the icon until the mouse is over it (or History is
   open) — then the theme's normal button colour shows, unchanged. */
/* History's trash icon: red, a plain icon until hovered, then a soft red
   background; after the first click ("armed") the background stays and
   deepens until the second click or 3 s pass. */
#history-trash {
    color: {{danger}};
    background: none;
    border-color: transparent;
    box-shadow: none;
}
#history-trash:hover {
    background-color: {{danger/0.18}};
}
#history-trash-confirm {
    color: {{danger-soft}};
    font-size: 12px;
    font-weight: 600;
}
#history-trash.armed {
    background-color: {{danger/0.40}};
    color: {{text-strong}};
}
#market-btn:not(:hover):not(:checked) {
    background: none;
    border-color: transparent;
    box-shadow: none;
}
#history-btn:not(:hover):not(:checked) {
    background: none;
    border-color: transparent;
    box-shadow: none;
}
#league-switch > button {
    background: none;
    border: none;
    box-shadow: none;
    padding: 0 4px;
    min-height: 0;
}
/* Price Results text one step larger for readability (2026-11-20: "just a bit too small"): 12 -> 14 px. */
#price-status, #results-summary {
    color: {{text-soft}};
    font-size: 14px;
}
#mods-section button {
    padding: 0 7px;
    font-size: 13px;
}
/* Facelift step 1 (2026-11-18): every − / + the same small
   square, every value in a same-width box, so the columns line up. */
#mods-section button.stepper {
    min-width: 22px;
    min-height: 18px;
    padding: 0;
    font-size: 13px;
}
/* The value sits in the − / + inset (controls restyle), so it needs no
   box of its own; the group is as tall and wide as the old three pieces. */
#mods-section label.bound {
    min-width: 44px;
    font-size: 13px;
    color: {{text}};
    padding: 0;
}
/* Facelift step 4: a faint line between rows, small group headings. */
#mods-section box.mod-row {
    padding: 3px 0;
    border-bottom: 1px solid {{tint/0.05}};
}
#mods-section label.group-head {
    font-size: 10px;
    font-weight: 700;
    color: {{text-dim}};
    margin-top: 8px;
    margin-bottom: 1px;
}
#mods-section label.col-head {
    font-size: 10px;
    color: {{text-dim}};
}
#mods-section label.dim {
    font-size: 11px;
    color: {{text-dim}};
}
/* The filter lines at Price Results' size (2026-12-21, option C:
   "it might be that the text is too small"); was 12 px. */
#mods-section label.mod-label {
    font-size: 14px;
    color: {{text}};
}
/* Price Results card: sits "on top of" the filters — a shadow along its
   top edge and a title bar that is also the divider's grab bar. */
#results-card {
    background-color: {{surface-raised}};
    border-radius: 10px 10px 6px 6px;
    box-shadow: 0 -12px 22px -2px {{shadow/0.75}};
    /* No padding: the price list runs to the card's edges, so its bottom
       shadow spans the whole card (2026-12-19). The 10 px side
       room is on each part inside the card instead. */
    padding: 0;
}
/* A shadow along the list's bottom edge while prices sit below the cut,
   so rows fade into it instead of being sliced off (look locked by the
   2026-12-19). Its strength follows how much of the LAST price is
   still hidden (`ResultsCard::shade_follows_last_row`). GTK's own edge
   ("undershoot") could only snap on and off, so it's switched off. */
#results-shade {
    background-image: linear-gradient(to top, {{shadow/0.45}}, {{shadow/0.0}});
    min-height: 32px;
}
/* Settings pages get the same shadows, top and bottom, while cards sit
   past the edge (2026-12-19); each fades as the card at that end
   comes fully into view (`settings_shades_follow`). */
#settings-shaded {
    border-radius: 10px;
}
#settings-shade-bottom {
    background-image: linear-gradient(to top, {{shadow/0.45}}, {{shadow/0.0}});
    min-height: 32px;
}
#settings-shade-top {
    background-image: linear-gradient(to bottom, {{shadow/0.45}}, {{shadow/0.0}});
    min-height: 32px;
}
#settings-options undershoot.bottom,
#settings-options undershoot.top,
#results-scroll undershoot.bottom,
#results-scroll undershoot.top {
    background: none;
    border: none;
    box-shadow: none;
}
/* Dropdown lists and other pop-up menus follow the overlay's theme, not
   the desktop's GTK style (2026-12-19: the theme list opened
   white on a dark theme). */
popover > contents {
    background-color: {{surface-raised}};
    color: {{text}};
    border: 1px solid {{accent/0.5}};
    box-shadow: 0 6px 16px {{shadow/0.55}};
}
popover > arrow {
    background-color: {{surface-raised}};
    border-color: {{accent/0.5}};
}
popover listview,
popover list {
    background-color: transparent;
    color: {{text}};
}
popover listview > row,
popover list > row {
    color: {{text}};
}
popover listview > row:hover,
popover list > row:hover {
    background-color: {{tint/0.08}};
}
popover listview > row:selected,
popover list > row:selected {
    background-color: {{accent/0.25}};
    color: {{text-strong}};
}
popover label {
    color: inherit;
}
/* Scroll bars hug the right edge (2026-12-19). The desktop
   theme (adw-gtk3 / libadwaita) keeps 8 px of space right of the bar, and
   the bar widens on hover (4 + 8 + 8 = 20 px) until it covered the + buttons.
   Now 1 px on the right, so even the hovered bar (4 + 8 + 1 = 13 px) stays
   inside the 14 px strip each list keeps free for it. */
scrollbar.overlay-indicator.vertical > range > trough,
scrollbar.overlay-indicator.vertical:not(.hovering) > range > trough {
    margin-left: 4px;
    margin-right: 1px;
}
/* The glow when a list is scrolled against its end (GTK's "overshoot").
   The desktop theme's own look (adw-gtk3 / libadwaita: a bright band 3%
   of the glow, a soft haze 50%), made 5% bigger for the overlay's lists
   (2026-12-19): 3.15% and 52.5%. Every overlay list, the same on
   every theme. */
scrolledwindow > overshoot.top {
    background-image: radial-gradient(farthest-side at top, color-mix(in srgb, currentColor 12%, transparent) 85%, RGB(from currentColor r g b/0)), radial-gradient(farthest-side at top, color-mix(in srgb, currentColor 5%, transparent), RGB(from currentColor r g b/0));
    background-size: 100% 3.15%, 100% 52.5%;
    background-repeat: no-repeat;
    background-position: top;
    background-color: transparent;
    border: none;
    box-shadow: none;
}
scrolledwindow > overshoot.bottom {
    background-image: radial-gradient(farthest-side at bottom, color-mix(in srgb, currentColor 12%, transparent) 85%, RGB(from currentColor r g b/0)), radial-gradient(farthest-side at bottom, color-mix(in srgb, currentColor 5%, transparent), RGB(from currentColor r g b/0));
    background-size: 100% 3.15%, 100% 52.5%;
    background-repeat: no-repeat;
    background-position: bottom;
    background-color: transparent;
    border: none;
    box-shadow: none;
}
#results-bar-title {
    color: {{text}};
    font-size: 14px;
    font-weight: 700;
    padding: 5px 0;
}
#results-arrow {
    background: none;
    border: none;
    box-shadow: none;
    color: {{text-dim}};
    padding: 0 4px;
    min-height: 0;
    min-width: 0;
}
#results-arrow:hover {
    color: {{text}};
}
#results-section label {
    font-size: 14px;
}
button.action {
    font-weight: 600;
}
#close-btn, #settings-btn {
    background: none;
    border: none;
    box-shadow: none;
    color: {{text-dim}};
    padding: 0 6px;
    min-height: 0;
    min-width: 0;
    font-size: 15px;
}
#close-btn:hover, #settings-btn:hover {
    color: {{text}};
}
/* "A newer version is out", right against the cog: gold, so it's noticed
   once. The cog keeps only a sliver of its right padding beside it. */
#cog-pair #settings-btn {
    padding-right: 1px;
}
#update-btn {
    background: none;
    border: none;
    box-shadow: none;
    color: {{gold}};
    padding: 0 4px 0 0;
    min-height: 0;
    min-width: 0;
    font-size: 15px;
    font-weight: 700;
}
#update-btn:hover {
    color: {{text}};
}
/* Settings: the option pane looks like the History sidebar (darker, with
   the tucked-in shadow on its left edge), but it doesn't slide. */
#settings-options {
    background-color: {{surface-deep/0.98}};
    box-shadow: inset 10px 0 10px -6px {{shadow/0.75}};
    border-radius: 10px;
    padding: 12px 16px 12px 20px;
}
/* History cards: the card a shade lighter than the pane, its opened part a
   shade darker with a shadow at the top, so it reads as a lower layer. */
.history-card {
    background-color: {{surface-raised}};
    border-radius: 8px;
    padding: 6px 8px;
}
.history-details box.mod-row {
    padding: 2px 0;
    border-bottom: 1px solid {{tint/0.05}};
}
.history-details label.group-head {
    font-size: 10px;
    font-weight: 700;
    color: {{text-dim}};
    margin-top: 6px;
}
.history-details {
    background-color: {{surface-sunken}};
    box-shadow: inset 0 8px 8px -6px {{shadow/0.85}};
    border-radius: 6px;
    padding: 8px;
    margin-top: 6px;
}
image.history-arrow {
    color: {{text-dim}};
    padding: 0 4px;
}
.history-card:hover image.history-arrow {
    color: {{text}};
}
#settings-view {
    background-color: {{surface}};
}
/* Settings facelift (2026-11-18): the section list reads like a
   menu — roomy rows, a soft hover, and the chosen section unmistakable
   (filled with the accent, a bright bar on its left, bold white text). */
#settings-list {
    background: none;
}
#settings-list row {
    background: none;
    padding: 7px 10px;
    margin: 1px 0;
    border-radius: 6px;
    border-left: 3px solid transparent;
}
#settings-list row label {
    color: {{text-soft}};
    font-size: 15px;
}
#settings-list row:hover {
    background-color: {{tint/0.05}};
}
#settings-list row:hover label {
    color: {{text}};
}
/* The chosen section: its fill and bar are a marker under the list that
   glides to the section picked (`#settings-pick`, controls restyle). */
#settings-list row:selected {
    background: none;
}
#settings-pick {
    background-color: {{accent/0.30}};
    border-left: 3px solid {{accent-hover}};
    border-radius: 6px;
}
#settings-list row:selected label {
    color: {{text-strong}};
    font-weight: 700;
}
/* Each setting is a card: name and control on top, a quiet note.
   2026-11-20: the panel's readability pass applied to Settings —
   History's card colour, text a step larger (names 15, values 14, notes
   13 px), notes a touch brighter, one card per row. */
box.setting-card {
    background-color: {{surface-raised}};
    border-radius: 8px;
    padding: 10px 12px;
}
label.setting-name {
    font-weight: 700;
    color: {{text}};
    font-size: 15px;
}
label.setting-value {
    color: {{text-value}};
    font-size: 14px;
}
box.setting-card label.dim {
    font-size: 13px;
    color: {{text-note}};
}
/* Trade account status (2026-11-19): gold when GGG accepts the
   cookie, orange when it stopped. Classes, so themes can recolour them. */
label.cookie-accepted {
    color: {{gold}};
    font-weight: bold;
}
label.cookie-refused {
    color: {{warning}};
    font-weight: bold;
}
label.bind-lines {
    font-family: monospace;
    font-size: 13px;
    color: {{gold}};
    background-color: {{shadow/0.30}};
    border-radius: 6px;
    padding: 8px 10px;
}
/* Key binds: a change waiting for its confirm test stands out
   (2026-11-19: "louder"; the countdown in the rolls' gold). */
box.kb-waiting {
    border: 1px solid {{gold/0.55}};
    background-color: {{gold/0.08}};
}
label.kb-headline {
    color: {{text}};
    font-size: 17px;
    font-weight: 700;
}
label.kb-body {
    color: {{text-body}};
    font-size: 14px;
}
label.kb-timer {
    color: {{gold}};
    font-size: 30px;
    font-weight: 800;
    font-feature-settings: "tnum";
}
/* Recording a new key and the permission ask: the same facelift, a
   step quieter (2026-11-19): purple outline, larger text, the
   new key in gold. */
box.kb-recording {
    border: 1px solid {{accent-hover/0.55}};
    background-color: {{accent/0.10}};
}
label.kb-step {
    color: {{text}};
    font-size: 15px;
    font-weight: 700;
}
label.kb-newkey {
    color: {{gold}};
    font-size: 20px;
    font-weight: 800;
}
label.kb-timer-caption {
    color: {{gold}};
    font-size: 13px;
}
/* Switches: option C (2026-11-20) — a soft dark pill like our
   cards; the knob is lilac when off and turns the rolls' gold when on. */
switch {
    min-width: 52px;
    min-height: 28px;
    border-radius: 14px;
    background-color: {{track}};
    background-image: none;
    border: 1px solid {{tint/0.08}};
    box-shadow: none;
    outline: none;
    padding: 0;
}
switch:checked {
    background-color: {{track-on}};
}
switch image {
    opacity: 0;
}
switch > slider {
    min-width: 18px;
    min-height: 18px;
    margin: 4px 5px;
    border-radius: 9999px;
    background-color: {{text-faint}};
    background-image: none;
    border: none;
    box-shadow: none;
}
switch:checked > slider {
    background-color: {{gold}};
}
switch:hover > slider {
    background-image: none;
    filter: brightness(1.12);
}
/* Sliders: option B (2026-11-20) — a thick rounded track filled
   in the frame's purple, a purple handle ringed in white. */
scale trough {
    min-height: 10px;
    border-radius: 5px;
    background-color: {{track}};
    background-image: none;
    border: none;
    box-shadow: none;
}
scale highlight {
    min-height: 10px;
    border-radius: 5px;
    background-color: {{accent}};
    background-image: none;
    border: none;
}
scale slider {
    min-width: 20px;
    min-height: 20px;
    margin: -5px;
    border-radius: 9999px;
    background-color: {{accent-bright}};
    background-image: none;
    border: 3px solid {{text}};
    box-shadow: none;
    outline: none;
}
scale slider:hover {
    background-color: {{accent-hover}};
}
label.settings-page-head {
    color: {{text}};
    font-size: 19px;
    font-weight: 700;
    margin-bottom: 4px;
}
/* Resize grip ("corn grip" — codename only; ships as a plain grip). */
"##;

impl Panel {
    pub fn new() -> Self {
        let css = CssProvider::new();
        crate::theme::install(&css, CSS);
        let title_label_css = CssProvider::new();
        gtk4::style_context_add_provider_for_display(
            &gdk::Display::default().expect("no default display"),
            &title_label_css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
        gtk4::style_context_add_provider_for_display(
            &gdk::Display::default().expect("no default display"),
            &css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let window = Window::new();
        window.set_title(Some("exiled-overlay"));
        window.set_decorated(false);
        // Size always follows the contents, frame by frame — so animated
        // changes (the settings fade, History sliding) shrink as smoothly as
        // they grow. Proved in a throwaway test 2026-11-18 (760→603→491→
        // 430→400 during the fade back). The panel is never resized by the
        // compositor anyway; the corner grip resizes the contents.
        window.set_resizable(false);

        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_namespace(Some(layer_namespace()));
        window.set_anchor(Edge::Top, true);
        window.set_margin(Edge::Top, DEFAULT_TOP);
        window.set_exclusive_zone(-1);
        // RATIFIED: passive overlay. No keyboard grab, ever — pointer only.
        window.set_keyboard_mode(KeyboardMode::None);
        // Settings → Key binds recording: keys pressed while it listens go
        // into the recorder, not to the page (the panel only has the
        // keyboard while Settings is open and clicked: OnDemand).
        {
            let keys = gtk4::EventControllerKey::new();
            keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
            keys.connect_key_pressed(|_, key, _code, mods| {
                if crate::keybinds_ui::on_key(key, mods) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            });
            window.add_controller(keys);
        }

        let title = Label::new(None);
        title.set_use_markup(true);
        title.set_xalign(0.0);
        title.set_widget_name("item-title");
        // After a theme change (registered first, so it runs before History
        // and Settings rebuild): re-colour everything on screen in place,
        // then repaint the item name (its filter label may change too).
        let last_title: Rc<RefCell<Option<(String, String, String, crate::theme::ItemFacts)>>> = Rc::new(RefCell::new(None));
        {
            let (win, t, css, last) = (window.downgrade(), title.downgrade(), title_label_css.clone(), last_title.clone());
            crate::theme::on_change(Rc::new(move || {
                if let Some(w) = win.upgrade() {
                    crate::theme::recolour_tree(w.upcast_ref());
                }
                if let (Some(t), Some((r, n, b, f))) = (t.upgrade(), last.borrow().as_ref()) {
                    paint_title(&t, &css, r, n, b, f);
                }
            }));
        }
        // One line while it fits the panel's width; a second line only
        // when it doesn't (2026-11-20). Without the last two, GTK
        // guesses a short line for wrapping text and breaks names early.
        title.set_wrap(true);
        title.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        title.set_max_width_chars(1);
        title.set_hexpand(true);
        // As tall as the item picture beside it (48 px), so a new item whose
        // picture is only fetched by its first search doesn't open one row
        // shorter and then jump when the picture lands (2026-11-19).
        title.set_size_request(-1, 48);

        let info = Label::new(None);
        info.set_use_markup(true);
        info.set_widget_name("price-info");

        let mods_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        let mods_scroll = ScrolledWindow::new();
        mods_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        mods_scroll.set_max_content_height(340);
        mods_scroll.set_propagate_natural_height(true);
        // Room on the right for the scroll bar (GTK draws it over the
        // content), so it never covers the + buttons (2026-11-18).
        mods_box.set_margin_end(14);
        mods_scroll.set_child(Some(&mods_box));
        mods_scroll.set_widget_name("mods-section");

        // The status line ("searching…", "N mods · league …", warnings)
        // lives inside the Price Results card (2026-11-19): pressing
        // Search clears the old prices and the card shows these helper
        // texts; when results come back the card fills in as normal.
        let status = Label::new(None);
        status.set_use_markup(true);
        status.set_xalign(0.0);
        status.set_widget_name("price-status");
        status.set_wrap(true);

        let results = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        results.set_widget_name("results-section");

        // Rider 1: staleness caption — hidden until a filter changes.
        let stale_lbl = Label::new(None);
        stale_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        stale_lbl.set_xalign(0.0);
        stale_lbl.add_css_class("dim");
        stale_lbl.set_markup("<span size=\"smaller\">You changed a filter. Press Search for new prices.</span>");
        stale_lbl.set_tooltip_text(Some("Past searches are kept in History"));
        stale_lbl.set_visible(false);

        let search_btn = Button::with_label("Search");
        search_btn.add_css_class("action");
        // The main action: the brighter outline (controls restyle).
        search_btn.add_css_class("main-action");
        search_btn.set_sensitive(false);
        search_btn.set_tooltip_text(Some("Search isn't ready yet"));

        let trade_btn = Button::with_label("Open on Trade ↗");
        trade_btn.add_css_class("action");
        trade_btn.set_sensitive(false);
        trade_btn.set_tooltip_text(Some("Available once a search has results"));

        // Opacity (2026-11-18): lives only in Settings →
        // Appearance (the corner slider was removed the same day). 20–100%: the panel can never be made invisible.
        let start_opacity = opacity_percent(crate::config::load().opacity);
        let opacity = gtk4::Adjustment::new(start_opacity as f64, MIN_OPACITY as f64, 100.0, 1.0, 5.0, 0.0);
        let actions_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        actions_spacer.set_hexpand(true);

        // Market button, bottom-left (2026-11-20): slides the
        // Market drawer out of the panel's LEFT edge (History slides out of
        // the right). See `market.rs`.
        // Its icon is drawn here: a small trend line in the same colour as
        // the History icon (2026-11-20: the old system-monitor
        // icon stood out too much; the icon theme has no chart symbol).
        let market_btn = gtk4::ToggleButton::new();
        market_btn.set_child(Some(&trend_icon()));
        market_btn.set_widget_name("market-btn");
        market_btn.set_valign(gtk4::Align::Center);
        market_btn.set_tooltip_text(Some("Market — poe.ninja movers, volumes and your watchlist"));

        // The stretchy spacer soaks up the Search button's width changes as
        // the countdown ticks, so the panel keeps its size; 6 px gaps keep
        // the whole row inside the default 400 px.
        let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        actions.append(&actions_spacer);
        actions.append(&search_btn);
        actions.append(&trade_btn);

        // Resize grip — "corn grip" in code only; on screen a plain corner
        // grip. Layer-shell panels can't use the compositor's window resize,
        // so the grip resizes the panel itself. It sits at the bottom-right
        // corner, after the buttons.
        // 2026-11-20: a subtle curved line tucked into the panel's
        // bottom-right corner, following the frame's curve, in place of the
        // old ◢ (`corner_grip_drawing`). This is its 16 px grab square, laid
        // over the panel's corner (see the Overlay around `outer` below).
        let grip_lbl = corner_grip();
        grip_lbl.set_tooltip_text(Some("Drag to resize — the size is remembered"));
        grip_lbl.set_cursor_from_name(Some("se-resize"));

        // --- League switcher bar: big label + native
        // dropdown.
        let league_lbl = Label::new(None);
        league_lbl.set_use_markup(true);
        league_lbl.set_widget_name("league-label");
        league_lbl.set_markup("league —");

        // The switcher shows as just a down arrow: its button draws no
        // text (empty factory); the list it opens names every league.
        let league_dd = gtk4::DropDown::from_strings(&["loading…"]);
        league_dd.set_widget_name("league-switch");
        league_dd.set_valign(gtk4::Align::Center);
        league_dd.set_tooltip_text(Some("Switch league — remembered in config.toml"));
        league_dd.set_factory(Some(&gtk4::SignalListItemFactory::new()));
        {
            let names = gtk4::SignalListItemFactory::new();
            names.connect_setup(|_, item| {
                if let Some(li) = item.downcast_ref::<gtk4::ListItem>() {
                    let l = Label::new(None);
                    l.set_xalign(0.0);
                    li.set_child(Some(&l));
                }
            });
            names.connect_bind(|_, item| {
                let Some(li) = item.downcast_ref::<gtk4::ListItem>() else { return };
                let text = li.item().and_downcast::<gtk4::StringObject>().map(|s| s.string());
                if let (Some(l), Some(t)) = (li.child().and_downcast::<Label>(), text) {
                    l.set_text(&t);
                }
            });
            league_dd.set_list_factory(Some(&names));
        }


        // Top of the panel (2026-11-18), two rows:
        //   row 1: "Exiled Overlay" centred in small letters · close ✕.
        //          The whole row is the grab strip for moving the panel
        //          anywhere on its monitor (so the game's own item tooltip
        //          stays readable) — except the ✕, which sits ON TOP of the
        //          strip, so a click on it always closes, never drags.
        //   row 2: the league being searched · ▾ switcher · History
        let app_name = Label::new(Some("Exiled Overlay"));
        app_name.set_widget_name("app-name");
        app_name.set_halign(gtk4::Align::Center);
        app_name.set_hexpand(true);
        let move_lbl = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        move_lbl.set_hexpand(true);
        move_lbl.set_cursor_from_name(Some("move"));
        move_lbl.set_tooltip_text(Some("Drag to move. Closing the panel puts it back in its usual spot. Double-click: back now."));
        move_lbl.append(&app_name);
        let top_row = gtk4::Overlay::new();
        top_row.set_child(Some(&move_lbl));
        // Breathing room between the title row and the league/History row,
        // so History doesn't crowd the ✕ (2026-11-18).
        top_row.set_margin_bottom(10);
        // League row (2026-11-20): the league and its switcher
        // front and centre; Market on the left, History on the right —
        // each button on the side its drawer slides out of.
        let league_mid = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        league_mid.append(&league_lbl);
        league_mid.append(&league_dd);
        let league_row = gtk4::CenterBox::new();
        league_row.set_center_widget(Some(&league_mid));
        let league_bar = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        league_bar.set_widget_name("league-bar");
        league_bar.set_valign(gtk4::Align::Start);
        league_bar.append(&league_row);

        let place = Rc::new(PlaceState::new());
        // Close button, top-right: hides the panel exactly like Ctrl+Alt+x.
        // The overlay keeps running; the next price check reopens it — in
        // the usual spot, even if the user had moved it.
        let close_btn = Button::with_label("✕");
        close_btn.set_widget_name("close-btn");
        close_btn.set_tooltip_text(Some("Close (Ctrl+Alt+x) — on Settings, closes Settings"));
        // (Its click is wired further down, once Settings exists.)
        // History toggle: slides the sidebar out on the right.
        // The standard "side panel" icon (Adwaita's sidebar-show-right).
        let history_btn = gtk4::ToggleButton::new();
        history_btn.set_icon_name("sidebar-show-right-symbolic");
        history_btn.set_widget_name("history-btn");
        history_btn.set_valign(gtk4::Align::Start);
        history_btn.set_tooltip_text(Some("Your past searches in this league — saved snapshots, never re-run"));
        history_btn.set_valign(gtk4::Align::Center);
        close_btn.set_halign(gtk4::Align::End);
        close_btn.set_valign(gtk4::Align::Center);
        top_row.add_overlay(&close_btn);
        // Settings cog, bottom-left of the button row (2026-11-20:
        // at the top-left, beside the grab strip, it was easy to click by
        // accident).
        let settings_btn = Button::new();
        settings_btn.set_icon_name("emblem-system-symbolic");
        settings_btn.set_widget_name("settings-btn");
        settings_btn.set_halign(gtk4::Align::Start);
        settings_btn.set_valign(gtk4::Align::Center);
        settings_btn.set_tooltip_text(Some("Settings"));
        // A newer Exiled Overlay is out (`app_update`): stays until the user
        // updates; a click opens Settings → Updates. It sits right against
        // the cog, in a pair of its own (no row gap between them), so it
        // clearly belongs to the cog (2026-12-26: it sat too far).
        let update_btn = Button::with_label("!");
        update_btn.set_widget_name("update-btn");
        update_btn.set_halign(gtk4::Align::Start);
        update_btn.set_valign(gtk4::Align::Center);
        update_btn.connect_clicked(|_| crate::notify::click(crate::app_update::LINK));
        let cog_pair = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        cog_pair.set_widget_name("cog-pair");
        cog_pair.append(&settings_btn);
        cog_pair.append(&update_btn);
        actions.prepend(&cog_pair);
        show_update_mark(&update_btn);
        league_row.set_start_widget(Some(&market_btn));
        league_row.set_end_widget(Some(&history_btn));
        let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        outer.set_widget_name("panel-main");
        *place.panel.borrow_mut() = Some(outer.clone());
        outer.append(&top_row);
        // Everything under the title row: the price view. It keeps its own
        // size (grip-set width, natural height) and never stretches into
        // extra room: while settings slides over it and the window widens,
        // a stretched price view pushed its right-hand parts (mod values,
        // +/− buttons, Search) into the strip settings hadn't covered yet —
        // a flash of mod text just before the switch (2026-11-18).
        let main_view = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        main_view.set_size_request(460, -1);
        main_view.set_halign(gtk4::Align::Start);
        // Fill the window's height, with a stretchy gap above the bottom
        // row, so the opacity slider and the resize grip always sit in the
        // window's bottom corners — never mid-window when the window is
        // taller than the content (2026-11-18).
        main_view.set_valign(gtk4::Align::Fill);
        main_view.append(&league_bar);
        // The overlay changed league by itself: said
        // once, the next time the panel opens, then gone when it closes.
        let league_note = Label::new(None);
        league_note.set_wrap(true);
        league_note.set_justify(gtk4::Justification::Center);
        league_note.set_visible(false);
        if let Some(t) = crate::ui_state::load().league_note {
            league_note.set_text(&t);
            league_note.set_visible(true);
        }
        {
            let n = league_note.clone();
            window.connect_visible_notify(move |w| {
                if !w.is_visible() && n.get_visible() {
                    n.set_visible(false);
                    crate::ui_state::update(|st| st.league_note = None);
                }
            });
        }
        main_view.append(&league_note);
        let title_icon = gtk4::Image::new();
        // Slightly larger (2026-11-20: 40 -> 48).
        title_icon.set_pixel_size(48);
        title_icon.set_visible(false);
        let title_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        title_row.append(&title_icon);
        title_row.append(&title);
        title.set_valign(gtk4::Align::Center);
        main_view.append(&title_row);
        // Icon on the left, the price text beside it.
        let info_icon = gtk4::Image::new();
        info_icon.set_pixel_size(56);
        info_icon.set_valign(gtk4::Align::Center);
        info_icon.set_visible(false);
        let info_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        info.set_hexpand(true);
        let info_extra = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        info_extra.set_visible(false);
        let info_col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        info_col.set_hexpand(true);
        info_col.set_valign(gtk4::Align::Center);
        info_col.append(&info);
        info_col.append(&info_extra);
        info_row.append(&info_icon);
        info_row.append(&info_col);
        main_view.append(&info_row);
        main_view.append(&mods_scroll);
        // The grip's size state (wired below); its filler sits where the
        // mod list does.
        let grip = Rc::new(GripState::default());
        main_view.append(&grip.filler);
        // Calm reminder while the Search button counts down: the overlay is
        // pacing itself so the user never hits GGG's real lockout. Grey,
        // not a warning colour — nothing is wrong (2026-11-16).
        let card = Rc::new(ResultsCard::new(&results, &stale_lbl, &status));
        main_view.append(&card.card);
        let bottom_gap = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        bottom_gap.set_vexpand(true);
        main_view.append(&bottom_gap);
        main_view.append(&actions);
        // The panel's right padding is small (6 px) so the mod list's scroll
        // bar sits near the edge (2026-11-18); everything else gets
        // back its old 16 px inset with a 10 px margin.
        {
            let mut child = main_view.first_child();
            while let Some(c) = child {
                if c != *mods_scroll.upcast_ref::<gtk4::Widget>() {
                    c.set_margin_end(10);
                }
                child = c.next_sibling();
            }
        }
        top_row.set_margin_end(10);

        // --- Settings view (placeholders for now — 2026-11-18:
        // a list of sections on the left in the panel's normal colour, the
        // options on the right styled like the History sidebar).
        let settings_list = gtk4::ListBox::new();
        settings_list.set_widget_name("settings-list");
        settings_list.set_selection_mode(gtk4::SelectionMode::Single);
        settings_list.set_size_request(170, -1);
        // Each page scrolls on its own (`fill_settings`), so it's only as
        // tall as its own cards (2026-12-19: a short page like
        // About doesn't scroll into empty space) and the pages slide past
        // each other at one fixed size (2026-12-21: a shared scroller that
        // changed height at the end of a slide flashed the old page).
        let settings_pages = view_slider(&[]);
        let options = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        options.set_widget_name("settings-options");
        options.set_hexpand(true);
        options.append(&settings_pages);
        let settings_view = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        settings_view.set_margin_end(2); // with the 22 above: cards end where they did
        // Solid panel colour: it slides OVER the price view.
        settings_view.set_widget_name("settings-view");
        // Sized to read comfortably, whatever size the price view has.
        settings_view.set_size_request(SETTINGS_W, SETTINGS_H);
        // The chosen section's highlight is a marker under the list that
        // glides up or down to the section picked (controls restyle).
        let settings_pick = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        settings_pick.set_widget_name("settings-pick");
        settings_pick.set_can_target(false);
        let settings_list_ov = gtk4::Overlay::new();
        settings_list_ov.set_child(Some(&gtk4::Box::new(gtk4::Orientation::Vertical, 0)));
        settings_list_ov.add_overlay(&settings_pick);
        settings_list_ov.add_overlay(&settings_list);
        settings_list_ov.set_measure_overlay(&settings_list, true);
        let settings_glide = Glide::new(&settings_list_ov);
        {
            // Rows are all one height; the marker covers row `pos`, minus
            // the rows' 1 px margins.
            let (list, pick, pos) = (settings_list.clone(), settings_pick.clone(), settings_glide.pos.borrow().clone());
            settings_list_ov.connect_get_child_position(move |ov, w| {
                if w != pick.upcast_ref::<gtk4::Widget>() {
                    return None;
                }
                let row = list.row_at_index(0)?;
                let rh = row.measure(gtk4::Orientation::Vertical, ov.width()).1 as f64;
                let y = (pos.get() * rh).round() as i32 + 1;
                Some(gdk::Rectangle::new(0, y, ov.width(), (rh as i32 - 2).max(1)))
            });
        }
        settings_view.append(&settings_list_ov);
        // Shadows at the top and bottom of the page while cards sit past
        // the edge (2026-12-19), clipped to the pane's round corners.
        let settings_shaded = gtk4::Overlay::new();
        settings_shaded.set_widget_name("settings-shaded");
        settings_shaded.set_overflow(gtk4::Overflow::Hidden);
        settings_shaded.set_hexpand(true);
        settings_shaded.set_child(Some(&options));
        let mut shades = Vec::new();
        for (name, end) in [("settings-shade-top", gtk4::Align::Start), ("settings-shade-bottom", gtk4::Align::End)] {
            let shade = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            shade.set_widget_name(name);
            shade.set_valign(end);
            shade.set_can_target(false); // clicks and scrolling go to the page
            shade.set_opacity(0.0);
            settings_shaded.add_overlay(&shade);
            shades.push(shade);
        }
        settings_shades_follow(&settings_pages, &shades[0], &shades[1]);
        settings_view.append(&settings_shaded);
        // Its own resize grip in the same corner (2026-11-18: the
        // grip stays available while Settings is open).
        // Drawn like the price view's (2026-11-20) and laid over
        // the same frame corner; the two swap as Settings opens and closes
        // (`SettingsSlide::animate`).
        let settings_grip = corner_grip();
        settings_grip.set_tooltip_text(Some("Drag to resize"));
        settings_grip.set_cursor_from_name(Some("se-resize"));
        settings_grip.set_visible(false);
        {
            let (pages, glide) = (settings_pages.clone(), settings_glide.clone());
            pages.set_transition_duration(MOTION_MS);
            settings_list.connect_row_selected(move |_, row| {
                if let Some(r) = row {
                    let names = settings_sections_names();
                    if let Some(name) = names.get(r.index() as usize) {
                        // The page slides the way the marker moves: a
                        // section further down comes up from below. Only
                        // for the user's own picks (`SETTINGS_STILL`).
                        let smooth = !SETTINGS_STILL.with(|s| s.get()) && pages.is_mapped();
                        let was = pages.visible_child_name().and_then(|n| names.iter().position(|x| *x == n.as_str()));
                        let down = was.is_none_or(|w| w < r.index() as usize);
                        pages.set_transition_type(if !smooth {
                            gtk4::StackTransitionType::None
                        } else if down {
                            gtk4::StackTransitionType::SlideUp
                        } else {
                            gtk4::StackTransitionType::SlideDown
                        });
                        pages.set_visible_child_name(name);
                        glide.to(r.index() as f64, smooth);
                    }
                }
            });
        }

        // The price view, with the settings view sliding over it from the
        // left (the cog's side) — hand-driven, see `SettingsSlide`.
        let slide = Rc::new(SettingsSlide::new(&main_view, &settings_view));
        let views = slide.overlay.clone();
        outer.append(&views);

        // --- Search History sidebar. It slides out on the right
        // of the panel; Clear sits at the bottom.
        let history_title = Label::new(Some("History"));
        history_title.set_xalign(0.0);
        history_title.set_widget_name("price-title");
        let history_note = history_note_label();
        let history_list = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        let history_scroll = ScrolledWindow::new();
        // "External" sideways: what's inside never counts towards the width
        // (each search's new card used to make History, and so the whole
        // window, up to 77 px wider or narrower, 2026-12-21).
        history_scroll.set_policy(gtk4::PolicyType::External, gtk4::PolicyType::Automatic);
        history_scroll.set_vexpand(true);
        history_scroll.set_min_content_height(200);
        history_scroll.set_child(Some(&history_list));
        // The clearing itself (wired below). Not shown: the big Clear button
        // at the bottom was too tempting to press after a search (2026-11-18). The red trash icon top-right and Settings → History
        // both trigger it, each after a second click.
        let clear_btn = Button::with_label("Clear");
        let trash_btn = Button::new();
        trash_btn.set_icon_name("user-trash-symbolic");
        trash_btn.set_widget_name("history-trash");
        trash_btn.set_tooltip_text(Some("Delete every saved search (all leagues)"));
        trash_btn.set_valign(gtk4::Align::Center);
        // "Click again to delete", left of the icon, only while armed.
        let trash_confirm = Label::new(Some("Click again to delete"));
        trash_confirm.set_widget_name("history-trash-confirm");
        trash_confirm.set_valign(gtk4::Align::Center);
        trash_confirm.set_visible(false);
        // Filled in once the Sales page exists: (on the Sales tab, clear it).
        let trash_sales: Rc<RefCell<Option<(Rc<Cell<bool>>, Rc<dyn Fn()>)>>> = Rc::default();
        {
            let (armed, cb, tip, trash_sales) = (Rc::new(Cell::new(false)), clear_btn.clone(), trash_confirm.clone(), trash_sales.clone());
            trash_btn.connect_clicked(move |b| {
                if !armed.replace(true) {
                    b.add_css_class("armed");
                    tip.set_visible(true);
                    let (b2, a2, t2) = (b.clone(), armed.clone(), tip.clone());
                    glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                        if a2.replace(false) {
                            b2.remove_css_class("armed");
                            t2.set_visible(false);
                        }
                    });
                    return;
                }
                armed.set(false);
                b.remove_css_class("armed");
                tip.set_visible(false);
                // Only the tab on screen is emptied (Sales: the saved
                // sales; Search: the saved searches).
                match trash_sales.borrow().as_ref() {
                    Some((on, clear)) if on.get() => clear(),
                    _ => cb.emit_clicked(),
                }
            });
        }
        history_title.set_hexpand(true);
        let history_head = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        history_head.append(&history_title);
        history_head.append(&trash_confirm);
        history_head.append(&trash_btn);
        // The sidebar's right padding is small so History's scroll bar sits
        // near the panel's edge (2026-11-18); everything else keeps
        // its old inset with a margin, and the cards leave the bar room.
        for w in [history_head.upcast_ref::<gtk4::Widget>(), history_note.upcast_ref()] {
            w.set_margin_end(10);
        }
        history_list.set_margin_end(14);
        // Two tabs under the title (2026-12-21): Search (the saved
        // searches) and Sales (your own sales). Each is a page that slides.
        let history_tabs = glide_tabs(&["Search", "Sales"]);
        history_tabs.bar.set_margin_end(10);
        let search_page = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        search_page.append(&history_note);
        search_page.append(&history_scroll);
        // The overlay's league, read from the panel's state once it exists
        // (made further down; until then, the saved setting).
        let sales_state: Rc<RefCell<Option<Rc<RefCell<Shared>>>>> = Rc::default();
        let sales = {
            let src = sales_state.clone();
            sales_view(Rc::new(move || {
                src.borrow()
                    .as_ref()
                    .and_then(|s| s.try_borrow().ok().map(|s| s.league.clone()))
                    .unwrap_or_else(|| crate::config::load().league)
            }))
        };
        let history_pages = view_slider(&[search_page.upcast_ref(), sales.page.upcast_ref()]);
        let on_sales = Rc::new(Cell::new(false));
        for (i, b) in history_tabs.buttons.iter().enumerate() {
            let (pages, still, on_sales, shown, trash, sp, salp) = (
                history_pages.clone(),
                history_tabs.still.clone(),
                on_sales.clone(),
                sales.shown.clone(),
                trash_btn.clone(),
                search_page.clone(),
                sales.page.clone(),
            );
            b.connect_toggled(move |b| {
                if !b.is_active() {
                    return;
                }
                on_sales.set(i == 1);
                trash.set_tooltip_text(Some(if i == 1 { "Delete every saved sale (all leagues)" } else { "Delete every saved search (all leagues)" }));
                let page: gtk4::Widget = if i == 1 { salp.clone().upcast() } else { sp.clone().upcast() };
                if still.get() || !pages.is_mapped() {
                    pages.set_transition_type(gtk4::StackTransitionType::None);
                    pages.set_visible_child(&page);
                } else {
                    slide_view_to(&pages, &page, i == 1);
                }
                if i == 1 {
                    shown();
                }
            });
        }
        *trash_sales.borrow_mut() = Some((on_sales.clone(), sales.clear.clone()));
        let sidebar = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        sidebar.set_widget_name("history-side");
        sidebar.set_size_request(SIDEBAR_W, -1);
        sidebar.append(&history_head);
        sidebar.append(&history_tabs.bar);
        sidebar.append(&history_pages);
        let history_rev = gtk4::Revealer::new();
        history_rev.set_transition_type(gtk4::RevealerTransitionType::SlideLeft);
        history_rev.set_transition_duration(200);
        history_rev.set_reveal_child(false);
        history_rev.set_child(Some(&sidebar));
        {
            let (rev, p, w) = (history_rev.clone(), place.clone(), window.clone());
            history_btn.connect_toggled(move |b| {
                p.history_open.set(b.is_active());
                // Panel not on screen (reopening it as the panel appears, or
                // shutting it as it hides): no slide to run and no pinning;
                // the usual spot already makes room for History.
                if !w.is_visible() {
                    rev.set_reveal_child(b.is_active());
                    return;
                }
                // Opening: History grows out of the panel's right edge; the
                // panel steps left first only if the screen edge needs it
                // (`layout`). Closing: the panel stays where it is now.
                if b.is_active() {
                    p.apply(&w);
                } else {
                    p.keep_here(&w);
                }
                rev.set_reveal_child(b.is_active());
            });
        }
        // A layer-shell window grows to fit but never shrinks by itself.
        // Once the sidebar has slid fully away, forget the wide size so the
        // panel returns to its own width (proved in a throwaway test
        // program 2026-11-18: without this it stayed 700 px instead of 400).
        {
            let w = window.clone();
            let p = place.clone();
            history_rev.connect_child_revealed_notify(move |r| {
                if !r.is_child_revealed() {
                    w.set_default_size(-1, -1);
                    w.queue_resize();
                    p.apply(&w);
                }
            });
        }

        // Market drawer (2026-11-20): slides out of the panel's
        // LEFT edge. The panel itself must not move while it does, so the
        // window is held by its RIGHT edge during the slide (it then grows
        // and shrinks leftwards) and handed back to the usual left-edge
        // placing once the slide ends (`PlaceState::hold_right/settle`).
        let market_rev = gtk4::Revealer::new();
        market_rev.set_transition_type(gtk4::RevealerTransitionType::SlideRight);
        market_rev.set_transition_duration(200);
        market_rev.set_reveal_child(false);
        // A shut Revealer still asks for its child's full HEIGHT (GTK keeps
        // the other dimension), which stretched the panel tall (2026-11-20). So it's switched off entirely while shut.
        market_rev.set_visible(false);
        let (market_view, market_open, market_opened, market_focus) = market_drawer();
        // The drawer sits in a height-limited box while it opens: on the
        // slide's first frame it has no width yet, and measured at no width
        // its text wraps into a taller column — the window grew 34 px for
        // one frame, a flash under Search (2026-11-21). The limit is lifted once it's open.
        let market_clip = ScrolledWindow::new();
        market_clip.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        market_clip.set_propagate_natural_height(true);
        market_clip.set_propagate_natural_width(true);
        market_clip.set_child(Some(&market_view));
        market_rev.set_child(Some(&market_clip));

        // The window holds the Market drawer, the panel and, to its right,
        // the History sidebar.
        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        root.set_widget_name("price-panel");
        // Keep the sidebars inside the frame's rounded corners.
        root.set_overflow(gtk4::Overflow::Hidden);
        root.append(&market_rev);
        root.append(&outer);
        root.append(&history_rev);
        // The corner grip is laid over the WINDOW's bottom-right corner, so
        // it rides out with the History sidebar as it slides open and back
        // as it shuts (2026-11-20), and sits at Settings' corner
        // when Settings widens the panel.
        let framed = gtk4::Overlay::new();
        framed.set_child(Some(&root));
        framed.add_overlay(&grip_lbl);
        framed.add_overlay(&settings_grip);
        // The grip's look, shared by both grab squares (clicks pass through).
        let grip_drawing = corner_grip_drawing();
        framed.add_overlay(&grip_drawing);
        *slide.grips.borrow_mut() = Some((grip_lbl.clone(), settings_grip.clone(), grip_drawing.upcast()));
        *slide.market.borrow_mut() = Some(market_btn.clone());
        window.set_child(Some(&framed));
        {
            let (rev, p, w, r, sl) = (market_rev.clone(), place.clone(), window.clone(), root.clone(), slide.clone());
            let (clip, mv, market_open, market_opened) = (market_clip.clone(), market_view.clone(), market_open.clone(), market_opened.clone());
            market_btn.connect_toggled(move |b| {
                // `market_open` says whether the drawer is drawn; the layout
                // (`layout`) keeps the price checker still around it.
                if b.is_active() && !w.is_visible() {
                    p.market_open.set(true);
                    // Reopened before the panel appears: shown at once, no
                    // slide and no holding by the right edge; the usual spot
                    // makes room for the drawer on the left.
                    market_open();
                    market_opened(); // no slide: drawn now, off screen
                    clip.set_can_target(true); // no slide to wait for
                    r.set_halign(gtk4::Align::Fill);
                    rev.set_visible(true);
                    rev.set_reveal_child(true);
                    allow_typing(&w);
                    return;
                }
                if b.is_active() {
                    // One view at a time: Market and Settings never both.
                    if sl.is_open() {
                        sl.animate(false);
                    }
                    // While it slides the drawer ignores clicks (2026-12-27: quick open/close clicks on the Market
                    // button landed on the group dropdown and the search
                    // box as they slid under the mouse). Clickable again
                    // once fully open.
                    clip.set_can_target(false);
                    // Only the starting tab now; the list is refreshed once
                    // the slide ends (`market_opened`), so nothing heavy
                    // runs as it starts.
                    market_open();
                    // Height limit for the slide (see `market_clip`): the
                    // panel's height, or the drawer's real full-width height
                    // if that's taller.
                    let full = mv.measure(gtk4::Orientation::Vertical, MARKET_W).1;
                    clip.set_max_content_height(r.height().max(full).max(1));
                    r.set_halign(gtk4::Align::Fill);
                    p.market_open.set(true);
                    p.hold_right(&w);
                    rev.set_visible(true);
                    rev.set_reveal_child(true);
                    // The search box takes typing when clicked, only while
                    // the drawer is open (like Settings); never otherwise.
                    allow_typing(&w);
                } else {
                    clip.set_can_target(false); // closing: clicks ignored
                    p.market_open.set(false);
                    p.keep_here(&w);
                    p.hold_right(&w);
                    // While the drawer slides shut the window keeps its
                    // width; the panel stays pinned to the right edge.
                    r.set_halign(gtk4::Align::End);
                    rev.set_reveal_child(false);
                    if !sl.is_open() {
                        keyboard_to_game(&w);
                    }
                }
            });
        }
        {
            let (p, w, r, clip, opened) = (place.clone(), window.clone(), root.clone(), market_clip.clone(), market_opened.clone());
            market_rev.connect_child_revealed_notify(move |rev| {
                if rev.is_child_revealed() {
                    p.settle(&w);
                    clip.set_max_content_height(-1); // open: no limit
                    clip.set_can_target(true); // open: clickable again
                    opened(); // the list refreshed, now that nothing moves
                    return;
                }
                // Shut: switch it off (see above), let the window shrink
                // (still held by its right edge, so it shrinks from the
                // left), then hand placing back.
                rev.set_visible(false);
                w.set_default_size(-1, -1);
                w.queue_resize();
                let (p, w, r) = (p.clone(), w.clone(), r.clone());
                glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || {
                    r.set_halign(gtk4::Align::Fill);
                    if w.is_visible() {
                        p.settle(&w);
                    } else {
                        p.hold.set(None);
                    }
                });
            });
        }
        // Each time the panel appears, check its first frame (see
        // `PlaceState::check_first_frame`).
        {
            let p = place.clone();
            window.connect_map(move |w| p.check_first_frame(w));
        }
        // Settings → Window → Reopen side panels (2026-11-20): when
        // the panel hides, note whether History and the Market were open
        // (`Panel::reopen_side_panels` opens them again). The Market is shut
        // on every hide, so it's noted before that happens (hiding notifies
        // first).
        {
            let (hb, mb) = (history_btn.clone(), market_btn.clone());
            window.connect_visible_notify(move |w| {
                let cfg = crate::config::load();
                if !cfg.remember_side_panel {
                    // Off: History is shut on every hide too (like the
                    // Market), so the panel always opens without it. It
                    // used to be left open and came back every time
                    // (2026-11-20).
                    if !w.is_visible() {
                        hb.set_active(false);
                    }
                    return;
                }
                if !w.is_visible() {
                    let (h, m) = (hb.is_active(), mb.is_active());
                    crate::ui_state::update(|st| {
                        st.history_open = h;
                        st.market_open = m;
                    });
                }
                // Reopening happens just BEFORE the panel appears, so it
                // shows up whole in one go. It used to open them 150 ms
                // after, sliding out while the item was still filling in —
                // a run of jerks (2026-11-20).
            });
        }
        root.set_opacity(start_opacity as f64 / 100.0);
        {
            // Apply at once; save once the slider rests (not every step).
            let r = root.clone();
            let pending: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
            opacity.connect_value_changed(move |a| {
                let pct = opacity_percent(Some(a.value().round() as u8));
                r.set_opacity(pct as f64 / 100.0);
                if let Some(id) = pending.borrow_mut().take() {
                    id.remove();
                }
                let p2 = pending.clone();
                *pending.borrow_mut() = Some(glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
                    p2.borrow_mut().take();
                    crate::config::save_numbers(&[("opacity", pct as i64)]);
                }));
            });
        }

        // Grip drag. The move-drag lesson (2026-11-18) applies here too:
        // GestureDrag's offset is the pointer's TOTAL travel since the grab,
        // not its distance from the panel as drawn now. The old rule
        // ("current size + offset", doubled for a centred panel) re-added
        // the whole travel every frame, so the size overshot and snapped
        // back — the "double window ghosting" seen in testing. Now: the
        // panel's left edge is pinned where it is when the grip is grabbed
        // (it can't re-centre mid-drag), and size = size at grab + travel.
        {
            let drag = gtk4::GestureDrag::new();
            let start = Rc::new(Cell::new((0, 0)));
            let (g, o, m, p, w, st) = (grip.clone(), main_view.clone(), mods_scroll.clone(), place.clone(), window.clone(), start.clone());
            // Where the pointer was, in WINDOW coordinates, at the grab. The
            // grip itself moves as the panel resizes, so measuring from it
            // made the size flip between two values every frame (the
            // ghosting — measured, 2026-11-18: dx
            // alternated 371/253, the gap equal to the size change). The
            // window doesn't move during a resize (left edge pinned).
            let at0 = Rc::new(Cell::new((0.0f64, 0.0f64)));
            let a0 = at0.clone();
            let gl = grip_lbl.clone();
            drag.connect_drag_begin(move |_, x, y| {
                p.pin(&w);
                // No item: start from the filler's height (nothing yet = 0).
                let h0 = if m.is_visible() {
                    m.height()
                } else if g.filler.is_visible() {
                    g.filler.height()
                } else {
                    0
                };
                st.set((o.width(), h0));
                let at = gl.compute_point(&w, &gtk4::graphene::Point::new(x as f32, y as f32));
                a0.set(at.map_or((x, y), |p| (p.x() as f64, p.y() as f64)));
            });
            let (g, o, m, st, w, gl, a0) = (grip.clone(), main_view.clone(), mods_scroll.clone(), start.clone(), window.clone(), grip_lbl.clone(), at0.clone());
            drag.connect_drag_update(move |d, ox, oy| {
                let Some((sx, sy)) = d.start_point() else { return };
                let Some(at) = gl.compute_point(&w, &gtk4::graphene::Point::new((sx + ox) as f32, (sy + oy) as f32)) else { return };
                let (x0, y0) = a0.get();
                let (w0, h0) = st.get();
                let (nw, nh) = grip_target(w0, h0, at.x() as f64 - x0, at.y() as f64 - y0, g.max_mods_h.get());
                let nh = if m.is_visible() {
                    nh
                } else {
                    // No item: the filler may shrink to nothing.
                    ((h0 as f64 + at.y() as f64 - y0).round() as i32).clamp(0, g.max_mods_h.get().max(MIN_MODS_H))
                };
                g.want.set((Some(nw), Some(nh)));
                g.apply(&o, &m);
            });
            let g = grip.clone();
            drag.connect_drag_end(move |_, _, _| {
                if let (Some(w), h) = g.want.get() {
                    crate::config::save_panel_size(w, h);
                }
            });
            grip_lbl.add_controller(drag);
        }

        // Results divider: drag the Price Results title bar up or down.
        // Results grow as the filter list shrinks (the total stays the
        // same), so the bar follows the pointer like a divider. The pointer
        // is read in window coordinates: the bar itself moves while being
        // dragged, so its own coordinates would run away (the move-drag
        // lesson, 2026-11-18).
        {
            let drag = gtk4::GestureDrag::new();
            let start = Rc::new(Cell::new((0.0f64, 0, 0, i32::MAX)));
            let (c, w, m, st0) = (card.clone(), window.clone(), mods_scroll.clone(), start.clone());
            drag.connect_drag_begin(move |_, x, y| {
                let at = c.bar.compute_point(&w, &gtk4::graphene::Point::new(x as f32, y as f32));
                // The list's height with every price showing (the stop).
                let all_rows = c.scroll.child().map_or(i32::MAX, |b| b.measure(gtk4::Orientation::Vertical, c.scroll.width().max(1)).1);
                st0.set((at.map_or(y, |p| p.y() as f64), m.height(), c.scroll.height(), all_rows));
                c.forget_size();
            });
            let (c, w, m, g, v, st0) = (card.clone(), window.clone(), mods_scroll.clone(), grip.clone(), main_view.clone(), start.clone());
            drag.connect_drag_update(move |d, ox, oy| {
                let Some((sx, sy)) = d.start_point() else { return };
                let Some(at) = c.bar.compute_point(&w, &gtk4::graphene::Point::new((sx + ox) as f32, (sy + oy) as f32)) else { return };
                let (y0, mods0, res0, all_rows) = st0.get();
                let (mods, res) = divider_split(mods0, res0, at.y() as f64 - y0, g.max_mods_h.get(), all_rows);
                g.want.set((g.want.get().0, Some(mods)));
                g.apply(&v, &m);
                c.set_height(Some(res));
            });
            let (c, g) = (card.clone(), grip.clone());
            drag.connect_drag_end(move |_, _, _| {
                let mut pairs = vec![];
                if let Some(h) = g.want.get().1 {
                    pairs.push(("panel_height", h as i64));
                }
                if let Some(h) = c.height.get() {
                    pairs.push(("results_height", h as i64));
                }
                crate::config::save_numbers(&pairs);
            });
            card.bar.add_controller(drag);
        }

        // Settings grip: the same rules as the price-view grip — left edge
        // pinned, pointer measured in window coordinates (the grip moves as
        // the view grows; measuring from it made the size flip each frame).
        {
            let drag = gtk4::GestureDrag::new();
            let start = Rc::new(Cell::new((0, 0, 0.0f64, 0.0f64)));
            let (sl, p, w, gl, st) = (slide.clone(), place.clone(), window.clone(), settings_grip.clone(), start.clone());
            drag.connect_drag_begin(move |_, x, y| {
                p.pin(&w);
                let (w1, h1) = sl.size();
                let at = gl.compute_point(&w, &gtk4::graphene::Point::new(x as f32, y as f32));
                let (ax, ay) = at.map_or((x, y), |q| (q.x() as f64, q.y() as f64));
                st.set((w1, h1, ax, ay));
            });
            let (sl, p, w, gl, st) = (slide.clone(), place.clone(), window.clone(), settings_grip.clone(), start.clone());
            drag.connect_drag_update(move |d, ox, oy| {
                let Some((sx, sy)) = d.start_point() else { return };
                let Some(at) = gl.compute_point(&w, &gtk4::graphene::Point::new((sx + ox) as f32, (sy + oy) as f32)) else { return };
                let (w1, h1, ax, ay) = st.get();
                let max_h = p.monitor.borrow().2 - DEFAULT_TOP - 80;
                sl.resize(w1 + (at.x() as f64 - ax).round() as i32, h1 + (at.y() as f64 - ay).round() as i32, max_h);
            });
            settings_grip.add_controller(drag);
        }

        // Close = back to the built-in size next time (2026-11-18),
        // like the position — unless "Remember window size" is on.
        let remember = Rc::new(Cell::new(crate::config::load().remember_size));
        let reset_size: Rc<dyn Fn()> = {
            let (rm, g, c, v, m, sl) = (remember.clone(), grip.clone(), card.clone(), main_view.clone(), mods_scroll.clone(), slide.clone());
            Rc::new(move || {
                if !rm.get() {
                    sl.want.set(None);
                    g.want.set((None, None));
                    g.apply(&v, &m);
                    c.set_height(None);
                }
            })
        };

        // Move drag: one-to-one with the pointer (see `drag_target`),
        // applied once per redraw.
        {
            let drag = gtk4::GestureDrag::new();
            let (p, w) = (place.clone(), window.clone());
            drag.connect_drag_begin(move |_, _, _| {
                p.begin_drag(&w);
                // Move once per redraw (see `drag_target`).
                let p2 = p.clone();
                let id = w.add_tick_callback(move |w, _| {
                    p2.step(w);
                    glib::ControlFlow::Continue
                });
                if let Some(old) = p.tick.borrow_mut().replace(id) {
                    old.remove();
                }
            });
            let p = place.clone();
            drag.connect_drag_update(move |_, dx, dy| p.report(dx, dy));
            let p = place.clone();
            drag.connect_drag_end(move |_, _, _| p.end_drag());
            move_lbl.add_controller(drag);
            // Double-click: back to the usual spot right away.
            let click = gtk4::GestureClick::new();
            let (p, w) = (place.clone(), window.clone());
            click.connect_pressed(move |_, n, _, _| {
                if n == 2 {
                    p.reset(&w);
                }
            });
            move_lbl.add_controller(click);
        }

        let state = Rc::new(RefCell::new(Shared {
            item: None,
            league: String::new(),
            leagues: Vec::new(),
            request_tx: None,
            trade_url: None,
            asked: None,
            history: History::load(),
            history_cap: crate::config::load().history_size.unwrap_or(history::DEFAULT_CAPACITY),
        }));
        *sales_state.borrow_mut() = Some(state.clone());

        // Open History folders; Settings → Window → Remember open History
        // folders brings back the ones left open (2026-11-20).
        // Settings → History → Remember open searches brings back the
        // search cards left open inside them (2026-11-20).
        let open_folders: Rc<RefCell<HistoryOpen>> = {
            let (cfg, st) = (crate::config::load(), crate::ui_state::load());
            Rc::new(RefCell::new(HistoryOpen {
                folders: if cfg.remember_history_folders { st.history_folders.into_iter().collect() } else { Default::default() },
                searches: if cfg.remember_history_searches { st.history_searches.into_iter().collect() } else { Default::default() },
            }))
        };
        // After a theme change, redraw History in the new colours.
        {
            let (st, list, note, of) = (state.clone(), history_list.clone(), history_note.clone(), open_folders.clone());
            crate::theme::on_change(Rc::new(move || {
                let s = st.borrow();
                fill_history(&list, &note, &s.history, &s.league, &of);
            }));
        }
        // Clear: empties the whole diary (one button,
        // all leagues). Nothing is sent anywhere.
        {
            let (st, list, note, of) = (state.clone(), history_list.clone(), history_note.clone(), open_folders.clone());
            clear_btn.connect_clicked(move |_| {
                let mut s = st.borrow_mut();
                s.history.clear();
                s.history.save();
                fill_history(&list, &note, &s.history, &s.league, &of);
            });
        }

        // Cog: swap to settings (refreshed with current values each time),
        // or back to the price view. History closes while in settings.
        {
            let (sl, w, p, hb, mb) = (slide.clone(), window.clone(), place.clone(), history_btn.clone(), market_btn.clone());
            let (list, pages, st, op) = (settings_list.clone(), settings_pages.clone(), state.clone(), opacity.clone());
            // "Remember window size" switch: saved at once; turning it on
            // also saves the current sizes, so they're what comes back.
            let on_remember: Rc<dyn Fn(bool)> = {
                let (rm, g, c) = (remember.clone(), grip.clone(), card.clone());
                Rc::new(move |on: bool| {
                    rm.set(on);
                    crate::config::save_bool("remember_size", on);
                    if on {
                        let (w, h) = g.want.get();
                        let mut pairs = vec![];
                        if let Some(w) = w { pairs.push(("panel_width", w as i64)); }
                        if let Some(h) = h { pairs.push(("panel_height", h as i64)); }
                        if let Some(h) = c.height.get() { pairs.push(("results_height", h as i64)); }
                        crate::config::save_numbers(&pairs);
                    }
                })
            };
            // "Searches to keep": saved at once. Lowering it trims the
            // oldest only when the next search is saved, so an accidental
            // click down and back up loses nothing.
            let on_history_size: Rc<dyn Fn(usize)> = {
                let st = st.clone();
                Rc::new(move |n: usize| {
                    st.borrow_mut().history_cap = n;
                    crate::config::save_numbers(&[("history_size", n as i64)]);
                })
            };
            // "Default panel position": saved at once; a panel sitting in its
            // usual spot moves there now.
            let on_home: Rc<dyn Fn(Home)> = {
                let (p, w) = (p.clone(), w.clone());
                Rc::new(move |h: Home| {
                    p.home.set(h);
                    crate::config::save_word("panel_home", h.word());
                    if p.chosen.get().is_none() {
                        p.apply(&w);
                    }
                })
            };
            // League, from Settings: select it in the panel's own switch.
            let on_league: Rc<dyn Fn(usize)> = {
                let dd = league_dd.clone();
                Rc::new(move |pos: usize| {
                    if dd.selected() != pos as u32 {
                        dd.set_selected(pos as u32);
                    }
                })
            };
            // History's Clear, from Settings: the same as the sidebar's button.
            let on_clear: Rc<dyn Fn()> = {
                let cb = clear_btn.clone();
                Rc::new(move || cb.emit_clicked())
            };
            // After a theme change, rebuild the open Settings page in the new
            // colours, on the same section.
            {
                let (sl, list, pages, st, op) = (sl.clone(), list.clone(), pages.clone(), st.clone(), op.clone());
                let (a, b, c, d, e) = (on_remember.clone(), on_history_size.clone(), on_home.clone(), on_clear.clone(), on_league.clone());
                crate::theme::on_change(Rc::new(move || {
                    if !sl.is_open() {
                        return;
                    }
                    let at = list.selected_row().map(|r| r.index());
                    let saved = st.borrow().history.entries.len();
                    settings_still(|| {
                        fill_settings(&list, &pages, &crate::config::load(), saved, a.clone(), b.clone(), c.clone(), d.clone(), (st.borrow().leagues.clone(), e.clone()), &op);
                        if let Some(row) = at.and_then(|i| list.row_at_index(i)) {
                            list.select_row(Some(&row));
                        }
                    });
                }));
            }
            settings_btn.connect_clicked(move |_| {
                if sl.is_open() {
                    sl.animate(false);
                } else {
                    // Settings grows out of the panel's left edge (or its
                    // right edge at top right); the panel itself stays put.
                    p.freeze_width();
                    hb.set_active(false);
                    mb.set_active(false);
                    let saved = st.borrow().history.entries.len();
                    settings_still(|| fill_settings(&list, &pages, &crate::config::load(), saved, on_remember.clone(), on_history_size.clone(), on_home.clone(), on_clear.clone(), (st.borrow().leagues.clone(), on_league.clone()), &op));
                    sl.animate(true);
                    p.apply(&w);
                }
            });
        }
        // ✕: on Settings it closes Settings only, back to the price view
        // (2026-11-18). Otherwise it hides the panel like
        // Ctrl+Alt+x, back to the usual spot (and size, unless remembered).
        {
            let (w, p, sl, r, mb) = (window.clone(), place.clone(), slide.clone(), reset_size.clone(), market_btn.clone());
            close_btn.connect_clicked(move |_| {
                if sl.is_open() {
                    sl.animate(false); // also hands the keyboard back
                    return;
                }
                w.set_visible(false);
                mb.set_active(false); // hidden: the drawer shuts at once
                keyboard_to_game(&w); // keys back to the game
                crate::kwin::return_focus_soon();
                p.reset(&w);
                r();
            });
        }


        // Clicks where the mouse really is. A click carries no position:
        // GTK uses the last one the desktop sent. KDE Plasma sends none
        // when the window moves under a still mouse, and the Market drawer
        // grows the window LEFTWARDS (its left edge moves 450 px), so the
        // next click went to a spot inside the drawer: the group dropdown
        // or the search box (2026-12-27; KWin placed the
        // window right, the click was aimed wrong). History grows to the
        // right, so its clicks were never off. So: remember where the
        // window's left edge was at the last real mouse report; if it has
        // moved since, the click goes to the button really under the mouse,
        // and nowhere else.
        {
            // The window's left edge on its monitor, as last drawn.
            let shown_left = Rc::new(Cell::new(None::<i32>));
            {
                let (sl, p) = (shown_left.clone(), place.clone());
                window.connect_realize(move |w| {
                    let Some(clock) = w.frame_clock() else { return };
                    let (sl, p, w) = (sl.clone(), p.clone(), w.clone());
                    clock.connect_after_paint(move |_| sl.set(Some(p.screen_left(&w))));
                });
            }
            // The last mouse report: (x, y in the window, left edge then).
            // Only a report with a NEW position counts: while the window
            // moves, GTK repeats the old position to itself (to update
            // hovering), and taking those as fresh moved the reference
            // along with the window — the first fix re-aimed by -104/+21/
            // +51/+65 px instead of ~450 (2026-12-27).
            let seen: Rc<Cell<Option<(f64, f64, i32)>>> = Rc::default();
            let motion = gtk4::EventControllerMotion::new();
            motion.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let note: Rc<dyn Fn(f64, f64)> = {
                let (sn, sl) = (seen.clone(), shown_left.clone());
                Rc::new(move |x, y| sn.set(fresh_report(sn.get(), x, y, sl.get())))
            };
            {
                let note = note.clone();
                motion.connect_enter(move |_, x, y| note(x, y));
            }
            motion.connect_motion(move |_, x, y| note(x, y));
            window.add_controller(motion);
            let click = gtk4::GestureClick::new();
            click.set_button(gtk4::gdk::BUTTON_PRIMARY);
            click.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let (w, sn, sl) = (window.clone(), seen.clone(), shown_left.clone());
            click.connect_pressed(move |g, _, x, y| {
                let (Some((_, _, then)), Some(now)) = (sn.get(), sl.get()) else { return };
                let Some(real_x) = real_click_x(x, then, now) else { return };
                // The spot GTK would use is stale: this click is ours. The
                // reference stays: GTK still holds the same old spot.
                g.set_state(gtk4::EventSequenceState::Claimed);
                let hit = w.pick(real_x, y, gtk4::PickFlags::DEFAULT);
                if let Some(b) = hit.and_then(|h| h.ancestor(Button::static_type())).and_then(|b| b.downcast::<Button>().ok()) {
                    eprintln!("[panel] click re-aimed {:+} px (the window moved under a still mouse)", now - then);
                    b.emit_clicked();
                }
            });
            window.add_controller(click);
        }

        // KDE Plasma: a click on a text box in Settings or the Market is
        // the moment the panel takes the keyboard (see `allow_typing`); a
        // click anywhere else in the panel hands it back to the game
        // (2026-12-27: after the Market search box it kept the
        // keyboard until the Market closed). The click itself carries on as
        // usual. Niri is unchanged.
        {
            let click = gtk4::GestureClick::new();
            click.set_button(0);
            click.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let (w, sl, mb) = (window.clone(), slide.clone(), market_btn.clone());
            click.connect_pressed(move |_, _, x, y| {
                if !on_kde() || !(sl.is_open() || mb.is_active()) {
                    return;
                }
                if w.pick(x, y, gtk4::PickFlags::DEFAULT).is_some_and(|p| is_text_box(&p)) {
                    take_keys_for_typing(&w);
                } else {
                    keyboard_to_game(&w); // only acts if the panel had it
                }
            });
            window.add_controller(click);
        }

        // --- Search: ship current UI state to the search thread (the button stays insensitive until it's attached).
        let st = state.clone();
        let status_for_search = status.clone();
        let (results_c, card_c, stale_c) = (results.clone(), card.clone(), stale_lbl.clone());
        let searching = Rc::new(std::cell::Cell::new(false));
        let searching_c = searching.clone();
        search_btn.connect_clicked(move |btn| {
            // One search at a time: presses while one is running are
            // ignored, never queued (2026-11-16 test).
            if searching_c.get() {
                return;
            }
            let payload = {
                let s = st.borrow();
                s.item
                    .as_ref()
                    .map(|ui| (ui.clone(), s.league.clone()))
                    .and_then(|(ui, lg)| s.request_tx.as_ref().map(|tx| (ui, lg, tx.clone())))
            };
            match payload {
                Some((ui, league, tx)) => {
                    // Nothing ticked is fine: that searches the plain base
                    // (2026-12-21: a white Heavy Belt). Only an
                    // item with no base name has nothing to look for.
                    if !ui.can_search() {
                        status_for_search.set_markup(
                            &format!("<span foreground=\"{fg}\">⚠ nothing here to search for</span>", fg = crate::theme::hex("warning")),
                        );
                        return;
                    }
                    searching_c.set(true);
                    btn.set_sensitive(false);
                    // Photograph the user's filters now: toggles made while
                    // the search runs must not rewrite what was asked.
                    st.borrow_mut().asked = Some((ui.clone(), league.clone()));
                    let _ = tx.send(PanelRequest::Search { ui, league });
                    // Clear the old prices; the card shows the helper text
                    // until the new results come back.
                    if results_c.first_child().is_some() {
                        card_c.keep_size();
                    }
                    clear_box(&results_c);
                    stale_c.set_visible(false);
                    card_c.clear_summary();
                    card_c.show_open();
                    status_for_search.set_markup("searching… (trade API)");
                    status_for_search.set_visible(true);
                }
                None => {
                    status_for_search.set_markup(
                        &format!("<span foreground=\"{fg}\">⚠ search not wired yet</span>", fg = crate::theme::hex("warning")),
                    );
                }
            }
        });

        // --- Open on Trade: xdg-open the deep link (search id is directly
        // usable in a trade-site URL — zero extra API calls).
        let st = state.clone();
        trade_btn.connect_clicked(move |_| {
            let url = st.borrow().trade_url.clone();
            if let Some(u) = url {
                let _ = std::process::Command::new("xdg-open").arg(&u).spawn();
            }
        });

        // --- League dropdown: selection -> SetLeague request.
        // The label is NOT optimistically updated; the daemon round-trips
        // Event::LeagueSwitched so there is exactly one source of truth.
        // Guard: selections resolve against Shared.leagues — empty list
        // (pre-Batch-5) means no request, so the placeholder cannot leak
        // into config.toml. Same-league selection also no-ops.
        let st = state.clone();
        league_dd.connect_selected_notify(move |dd| {
            let outcome = {
                let s = st.borrow();
                let pos = dd.selected() as usize;
                match s.leagues.get(pos) {
                    Some(name) if name != &s.league => Some(name.clone()),
                    _ => None,
                }
            };
            if let Some(name) = outcome {
                // Picked by hand: the overlay leaves it alone from now on.
                crate::ui_state::update(|s| s.league_parked = false);
                if let Some(tx) = st.borrow().request_tx.clone() {
                    let _ = tx.send(PanelRequest::SetLeague { league: name });
                }
            }
        });

        {
            let (m, h) = (market_btn.clone(), history_btn.clone());
            let f: Rc<dyn Fn()> = Rc::new(move || {
                let cfg = crate::config::load();
                for (btn, show) in [(&m, cfg.show_market), (&h, cfg.show_history)] {
                    if !show && btn.is_active() {
                        btn.set_active(false);
                    }
                    btn.set_visible(show);
                }
            });
            DECLUTTER.with(|d| *d.borrow_mut() = Some(f));
            apply_declutter();
        }
        Self {
            window,
            title,
            title_label_css,
            last_title,
            info,
            info_icon,
            title_icon,
            info_row,
            info_extra,
            mods_scroll,
            mods_box,
            status,
            results,
            card,
            stale_lbl,
            search_btn,
            rate_until: std::cell::Cell::new(None),
            pacing: std::cell::Cell::new(false),
            searching,
            grip,
            place,
            trade_btn,
            league_lbl,
            league_note,
            league_dd,
            main_view,
            slide,
            settings_btn: settings_btn.clone(),
            update_btn,
            market_btn: market_btn.clone(),
            market_focus,
            history_btn: history_btn.clone(),
            settings_at_check: Cell::new(None),
            settings_list: settings_list.clone(),
            reset_size,
            remember,
            columns: RefCell::new(None),
            open_folders,
            auto_folder: RefCell::new(None),
            history_scroll: history_scroll.clone(),
            history_list,
            history_note,
            sales_redraw: sales.redraw.clone(),
            sales_tab: history_tabs.buttons[1].clone(),
            state,
        }
    }

    /// No prices to show: the card stays, emptied, with the helper text in
    /// it (the status line steps aside while the card shows results).
    fn hide_card(&self) {
        self.card.clear_summary();
        self.card.show_open();
        self.status.set_visible(true);
    }

    /// A new price check or message: back to the price view — unless the
    /// user opened Settings after pressing the price-check key; then the
    /// new item fills in behind Settings and they stay where they are.
    fn leave_settings(&self) {
        if self.settings_at_check.get() == Some(false) && self.slide.is_open() {
            return;
        }
        self.slide.close_now();
    }

    /// A price check has started (the key was pressed): note whether
    /// Settings is open right now (see `settings_at_check`).
    pub fn check_started(&self) {
        self.settings_at_check.set(Some(self.slide.is_open() && self.window.is_visible()));
    }

    /// Redraw the History list for the current league.
    fn refresh_history(&self) {
        let s = self.state.borrow();
        fill_history(&self.history_list, &self.history_note, &s.history, &s.league, &self.open_folders);
        drop(s);
        (self.sales_redraw)();
    }

    /// A background sales check finished: redraw the Sales tab.
    pub fn refresh_sales(&self) {
        (self.sales_redraw)();
    }

    /// A search came back (results or a zero): save it to History.
    fn record_history(&self, comps: &[pitem::CompRow], total: u64, rung: RelaxRung) {
        {
            let mut s = self.state.borrow_mut();
            let Some((ui, league)) = s.asked.take() else { return };
            let entry = history::Entry::new(&ui, &league, comps, total, rung, history::now_utc());
            let key = entry.folder_key();
            // The previous item searched in this league (also right after
            // a restart, before this run has searched anything).
            let prev = s.history.for_league(&league).next().map(|e| e.folder_key());
            let cap = s.history_cap;
            s.history.push(entry, cap);
            s.history.save();
            drop(s);
            // Open this item's folder (it's at the top: newest first), and
            // close the previous item's folder, however it was opened
            // (2026-12-23). Other open folders stay as they are.
            let cfg = crate::config::load();
            if cfg.history_open_latest {
                let mut open = self.open_folders.borrow_mut();
                let last = self.auto_folder.borrow_mut().replace(key.clone());
                for old in [last, prev].into_iter().flatten().filter(|k| *k != key) {
                    open.folders.remove(&old);
                }
                open.folders.insert(key);
                if cfg.remember_history_folders {
                    let keep: std::collections::BTreeSet<String> = open.folders.iter().cloned().collect();
                    crate::ui_state::update(|st| st.history_folders = keep);
                }
            }
        }
        self.refresh_history();
        if crate::config::load().history_open_latest {
            self.history_scroll.vadjustment().set_value(0.0);
        }
    }

    /// The search thread's channel is attached here; this is what
    /// wakes the Search button up.
    pub fn attach_request_channel(&self, tx: Sender<PanelRequest>) {
        self.state.borrow_mut().request_tx = Some(tx);
        self.search_btn.set_sensitive(true);
        self.search_btn
            .set_tooltip_text(Some("Search live trade listings with the filters above"));
    }

    /// Currency path (unchanged contract): one flat markup message.
    pub fn show_message(&self, markup: &str) {
        self.leave_settings();
        // Single-message mode: hide the interactive sections.
        self.title.set_visible(false);
        self.title_icon.set_visible(false);
        self.mods_scroll.set_visible(false);
        self.status.set_visible(false);
        self.results.set_visible(false);
        self.card.hide(); // message mode: the status line stays hidden too
        self.search_btn.set_visible(false);
        self.trade_btn.set_visible(false);
        self.info_row.set_visible(true);
        self.info.set_visible(true);
        self.info_extra.set_visible(false);
        self.info_icon.set_visible(false); // set again by set_info_icon
        self.center_info_block(false);
        self.info.set_xalign(0.5); // plain messages stay centred
        // Each line centred too, so a two-line message is centred on
        // itself, not ragged left (2026-11-20).
        self.info.set_justify(gtk4::Justification::Center);
        self.info.set_markup(markup);
        self.grip.apply(&self.main_view, &self.mods_scroll); // filler on
        self.fit_window();
        self.reopen_side_panels();
        self.window.set_visible(true);
    }

    /// New content replaced the old while the panel stays open: let the
    /// window fit it again. A layer-shell window grows to fit but never
    /// shrinks by itself; since a price check no longer hides and reshows
    /// the panel, a shorter item left a ghost strip under the Search button
    /// (2026-11-21).
    fn fit_window(&self) {
        if self.window.is_visible() {
            self.window.set_default_size(-1, -1);
            self.window.queue_resize();
        }
    }

    /// The tray's Open (or Settings): show the panel on the configured
    /// monitor; a panel with nothing priced yet says how to start.
    /// A sales notice was clicked: the panel opens (even when closed) with
    /// History on its Sales tab. History hidden (Settings → Window): the
    /// panel only.
    pub fn open_sales(&self) {
        self.open_from_tray(false);
        if !self.history_btn.get_visible() {
            return;
        }
        if !self.history_btn.is_active() {
            self.history_btn.set_active(true);
        }
        self.sales_tab.set_active(true);
        (self.sales_redraw)();
    }

    pub fn open_from_tray(&self, settings: bool) {
        if !self.window.is_visible() {
            self.reanchor(&crate::config::load().monitor);
            if !self.title.is_visible() && !self.info_row.is_visible() {
                self.show_message("Ready. Hover an item in the game and press Ctrl+Alt+D.");
            }
            if !settings {
                self.reopen_side_panels(); // Settings shuts them anyway
            }
            self.window.set_visible(true);
        }
        if settings && !self.slide.is_open() {
            self.settings_btn.emit_clicked();
        }
    }

    /// A new item replaced one already on screen and its mod list is
    /// taller: grow the list from the old height over the usual eased slide
    /// instead of the panel jumping (2026-11-21, the same as the
    /// price results). A height set with the grip is fixed: nothing moves.
    fn grow_mods_from(&self, from: i32) {
        if from <= 0 || self.grip.want.get().1.is_some() {
            return;
        }
        let Some(child) = self.mods_scroll.child() else { return };
        let cap = DEFAULT_MODS_H.min(self.grip.max_mods_h.get());
        let (_, natural, _, _) = child.measure(gtk4::Orientation::Vertical, self.mods_scroll.width().max(1));
        let to = natural.min(cap);
        if to <= from {
            return;
        }
        self.mods_scroll.set_max_content_height(from);
        let gens = self.grip.anim_gen.clone();
        let gen = gens.get();
        let start: Cell<Option<i64>> = Cell::new(None);
        self.mods_scroll.add_tick_callback(move |sc, clock| {
            if gens.get() != gen {
                return glib::ControlFlow::Break; // resized another way
            }
            let now = clock.frame_time();
            let t0 = start.get().unwrap_or(now);
            start.set(Some(t0));
            let t = (now - t0) as f64 / 1000.0 / SLIDE_MS;
            if t >= 1.0 {
                sc.set_max_content_height(cap);
                return glib::ControlFlow::Break;
            }
            sc.set_max_content_height(from + ((to - from) as f64 * ease_out(t)).round() as i32);
            glib::ControlFlow::Continue
        });
    }

    /// A Market alert was clicked: show the panel with the Market open.
    /// If the panel was closed, the drawer is opened before it appears
    /// (no slide, no jumps), like the remembered side panels.
    /// A Market alert was clicked: open the panel (even when it's closed)
    /// with the Market showing that item.
    pub fn open_market_item(&self, name: &str) {
        self.open_market();
        if self.market_btn.is_active() {
            (self.market_focus)(name);
        }
    }

    pub fn open_market(&self) {
        // Market hidden (Settings → Window): no drawer without its button.
        // get_visible = the button's own switch; is_visible would also be
        // false whenever the panel is dismissed, and an alert's click on a
        // dismissed panel did nothing (2026-11-22).
        if !self.market_btn.get_visible() {
            return;
        }
        if !self.window.is_visible() {
            self.reanchor(&crate::config::load().monitor);
            if !self.title.is_visible() && !self.info_row.is_visible() {
                self.show_message("Ready. Hover an item in the game and press Ctrl+Alt+D.");
            }
            self.reopen_side_panels();
            if !self.market_btn.is_active() {
                self.market_btn.set_active(true);
            }
            self.place.apply(&self.window);
            self.window.set_visible(true);
        } else if !self.market_btn.is_active() {
            self.market_btn.set_active(true);
        }
    }

    /// Show the panel with one Settings section open (Key binds: the
    /// confirm test, and the clash notification's click).
    pub fn open_settings_at(&self, section: &str) {
        self.open_from_tray(true);
        if let Some(i) = settings_sections_names().iter().position(|n| *n == section) {
            if let Some(row) = self.settings_list.row_at_index(i as i32) {
                settings_still(|| self.settings_list.select_row(Some(&row)));
            }
        }
    }

    /// A relaxing search step waits out the logged-in gap (3 s between
    /// searches, so the Account limit keeps its spare slot).
    pub fn search_pacing(&self, secs: u64) {
        self.status.set_markup(&format!(
            "<b>searching… relaxing, next step in {secs}s</b> <span foreground=\"{fg}\">(logged in: one search every 3 s)</span>", fg = crate::theme::hex("text-faint")
        ));
        // The countdown also goes on the Search button (2026-11-19:
        // a grey button with no number looked stuck). The search is still
        // running, so the button stays grey at zero until results arrive.
        self.begin_cooldown(secs, false);
    }

    /// Show or hide the "!" beside the cog after a version check.
    pub fn mark_update(&self) {
        show_update_mark(&self.update_btn);
        // The Updates entry in Settings too, even with Settings open.
        if let Some(i) = settings_sections_names().iter().position(|n| *n == UPDATES_SECTION) {
            if let Some(l) = self.settings_list.row_at_index(i as i32).and_then(|r| r.child()).and_downcast::<Label>() {
                section_label(&l, UPDATES_SECTION);
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// Show the priced item's icon beside the message (None: no icon).
    /// The gear picture beside the item name (hidden when there is none).
    pub fn set_title_icon(&self, path: Option<&std::path::Path>) {
        match path {
            Some(p) => {
                self.title_icon.set_from_file(Some(p));
                self.title_icon.set_visible(true);
            }
            None => self.title_icon.set_visible(false),
        }
    }

    pub fn set_info_icon(&self, path: Option<&std::path::Path>) {
        match path {
            Some(p) => {
                self.info_icon.set_from_file(Some(p));
                self.info_icon.set_visible(true);
                self.info.set_xalign(0.0); // text beside the icon
                self.info.set_justify(gtk4::Justification::Left);
                // Picture + lines as one block, centred across the panel
                // (2026-11-22: currency checks centred at the top);
                // the lines stay left-aligned beside the picture.
                self.center_info_block(true);
            }
            None => {
                self.info_icon.set_visible(false);
                self.center_info_block(false);
            }
        }
    }

    /// Centre the info row as a block (with a picture), or let it span the
    /// panel (plain messages, which centre their own text).
    fn center_info_block(&self, on: bool) {
        self.info_row.set_halign(if on { gtk4::Align::Center } else { gtk4::Align::Fill });
        self.info.set_hexpand(!on);
        if let Some(col) = self.info_icon.next_sibling() {
            col.set_hexpand(!on);
        }
    }

    /// The currency panel: the item's icon on the left, its lines beside
    /// it — text lines as written, price lines as icon-then-amount chips
    /// (2026-11-18).
    pub fn show_info(&self, lines: &[crate::pipeline::InfoLine], icon: Option<&std::path::Path>) {
        self.show_message("");
        self.info.set_visible(false);
        clear_box(&self.info_extra);
        for l in lines {
            match l {
                crate::pipeline::InfoLine::Text(t) => {
                    let lbl = Label::new(None);
                    lbl.set_use_markup(true);
                    lbl.set_markup(t);
                    lbl.set_xalign(0.0);
                    lbl.set_wrap(true);
                    self.info_extra.append(&lbl);
                }
                crate::pipeline::InfoLine::Prices(parts) => {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                    for (i, (amount, unit)) in parts.iter().enumerate() {
                        if i > 0 {
                            row.append(&dim_dot());
                        }
                        row.append(&named_price_chip(amount, unit, 22));
                    }
                    self.info_extra.append(&row);
                }
            }
        }
        self.info_extra.set_visible(true);
        self.set_info_icon(icon);
    }

    /// The Open on Trade button spawned in with an exact-name link (opens
    /// the site only — no API request): currency poe.ninja can't price,
    /// and cut support gems.
    pub fn offer_trade(&self, url: &str) {
        self.set_trade_url(Some(url.to_string()));
        self.trade_btn.set_tooltip_text(Some("Open live listings on the trade site"));
        self.trade_btn.set_visible(true);
    }

    /// Gear path: build the full comp-station UI for this item.
    pub fn show_item(&self, ui: ItemUi, league: &str) {
        // The mod list's height on screen now (an item already showing), so
        // a taller new item can grow to its size instead of jumping.
        let old_mods_h = if self.window.is_visible() && self.mods_scroll.is_visible() { self.mods_scroll.height() } else { 0 };
        self.leave_settings();
        // The name (see paint_title).
        paint_title(&self.title, &self.title_label_css, &ui.rarity, &ui.name, &ui.base_type, &ui.facts);
        *self.last_title.borrow_mut() = Some((ui.rarity.clone(), ui.name.clone(), ui.base_type.clone(), ui.facts.clone()));
        self.title.set_visible(true);
        self.set_title_icon(crate::icons::gear_icon(&ui.rarity, &ui.name, &ui.base_type).as_deref());

        // Reset state + results before rebuilding.
        {
            let mut s = self.state.borrow_mut();
            s.league = league.to_string();
            s.trade_url = None;
        }
        clear_box(&self.results);
        self.hide_card();
        self.trade_btn.set_sensitive(false);
        self.trade_btn.set_visible(true);
        self.search_btn.set_visible(true);
        self.info_row.set_visible(false);

        // Rebuild the mod rows.
        clear_box(&self.mods_box);
        let cols = (gtk4::SizeGroup::new(gtk4::SizeGroupMode::Horizontal), gtk4::SizeGroup::new(gtk4::SizeGroupMode::Horizontal));
        // "min / max" sit on the first heading's line, right above the
        // first value boxes (2026-11-18), when any row has steppers.
        // Stepper rows always come before runes and gem effects, so the
        // first heading is over a stepper group.
        *self.columns.borrow_mut() = Some(cols.clone());
        let mut want_cols = ui.rows.iter().any(|r| !r.hidden && !r.kind.never_a_filter());
        let mut group = "";
        for (i, row) in ui.rows.iter().enumerate() {
            // A small heading whenever the kind of line changes.
            if !row.hidden && row_group(row) != group {
                group = row_group(row);
                let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                let h = Label::new(Some(group));
                h.add_css_class("group-head");
                h.set_xalign(0.0);
                h.set_hexpand(true);
                line.append(&h);
                if std::mem::take(&mut want_cols) {
                    for (text, sg) in [("min", &cols.0), ("max", &cols.1)] {
                        let l = Label::new(Some(text));
                        l.add_css_class("col-head");
                        l.set_valign(gtk4::Align::End);
                        sg.add_widget(&l);
                        line.append(&l);
                    }
                }
                self.mods_box.append(&line);
            }
            self.build_row(i, row);
        }
        self.mods_scroll.set_visible(true);
        self.grip.apply(&self.main_view, &self.mods_scroll); // filler off
        self.grow_mods_from(old_mods_h);

        if ui.mapped_enabled() == 0 {
            self.status
                .set_markup("<span size=\"smaller\">Nothing ticked yet: Search will look for this base type only. Tick the lines you want matched.</span>");
        } else {
            self.status.set_markup(&format!(
                "<span size=\"smaller\">{} mods · league {} · adjust filters then Search</span>",
                ui.rows.len(),
                glib::markup_escape_text(league)
            ));
        }
        // League-survival hardening: partial-mapping warning.
        // Zero-mapped already warns above; PARTIAL mapping was silent —
        // a silent failure, which must never happen. Overrides the
        // status markup only when some-but-not-all mods mapped.
        if ui.unmapped() > 0 && ui.mapped_enabled() > 0 {
            self.status.set_markup(&format!(
                "<span size=\"smaller\">{} mods · league {} · adjust filters then Search</span>\n<span foreground=\"{fg}\" size=\"smaller\">⚠ {}</span>",
                ui.rows.len(),
                glib::markup_escape_text(league),
                unsearchable_note(ui.unmapped()), fg = crate::theme::hex("warning")
            ));
        }
        self.status.set_visible(true);
        self.results.set_visible(true);

        // Stash the item LAST so row closures reference fresh state.
        self.state.borrow_mut().item = Some(ui);
        self.refresh_history();

        self.fit_window();
        self.reopen_side_panels();
        self.window.set_visible(true);
    }

    /// Settings → Window → Reopen side panels: about to appear, so open
    /// History and the Market now if they were open when it last closed.
    /// Done while the panel is off screen, they appear at once with it —
    /// no slide, no size jumps. Only when the panel is hidden.
    fn reopen_side_panels(&self) {
        if self.window.is_visible() || !crate::config::load().remember_side_panel {
            return;
        }
        let st = crate::ui_state::load();
        if st.history_open && self.history_btn.get_visible() && !self.history_btn.is_active() {
            self.history_btn.set_active(true);
        }
        if st.market_open && self.market_btn.get_visible() && !self.market_btn.is_active() {
            self.market_btn.set_active(true);
        }
        self.place.apply(&self.window);
    }

    /// One mod row: [✓] label  min [−][val][+]  max [−][val][+]
    fn build_row(&self, i: usize, row: &ModRow) {
        // Hidden rows (Physical DPS on a mostly-elemental weapon) are
        // disabled AND undrawn. The index stays aligned: rows are looked up
        // by position, and the hidden one simply never gets a widget.
        if row.hidden {
            return;
        }
        // Rune rows (Decision 3, panel side): runes are player choices, not
        // comps — every serializer already excludes them, so
        // a checkbox/steppers here would be controls that lie. Render as a
        // plain dim label; the tooltip explains the absence of filters.
        if row.kind.never_a_filter() {
            let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let label = Label::new(None);
            label.set_use_markup(true);
            label.set_wrap(true);
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.add_css_class("mod-label");
            label.set_opacity(0.6);
            label.set_markup(&mod_markup(row));
            label.set_tooltip_text(Some(match row.kind {
                crate::item_parse::ModKind::Corruption => {
                    "Corruption add-on — shown, never a search filter (corruption is ignored when pricing)"
                }
                crate::item_parse::ModKind::Info => {
                    "Gem effect — shown for reference; gems are priced by name, level, quality and sockets"
                }
                _ => "Rune mod — a player choice, never a search filter (runes are not comps)",
            }));
            hbox.append(&label);
            hbox.add_css_class("mod-row");
            self.mods_box.append(&hbox);
            return;
        }

        let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);

        let check = CheckButton::new();
        // Start in the row's ratified default (DPS / defence rows ON).
        // Set BEFORE connect_toggled so building the panel never fires the
        // staleness dim — and never, ever, a search (intent-gating).
        check.set_active(row.enabled);

        let label = Label::new(None);
        label.set_use_markup(true);
        label.set_wrap(true);
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.add_css_class("mod-label");
        label.set_markup(&mod_markup(row));
        // Ticked lines full brightness, unticked dimmed: the search at a glance.
        label.set_opacity(if row.enabled { 1.0 } else { UNTICKED_OPACITY });

        // --- min bound group
        // − value + in one inset (controls restyle, option A).
        let min_group = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        min_group.add_css_class("stepper-group");
        let min_minus = stepper_button("−");
        let min_plus = stepper_button("+");
        let min_lbl = bound_label();
        min_lbl.set_text(&ModRow::fmt_bound(row.min_filter));
        min_group.append(&min_minus);
        min_group.append(&min_lbl);
        min_group.append(&min_plus);

        // --- max bound group
        let max_group = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        max_group.add_css_class("stepper-group");
        let max_minus = stepper_button("−");
        let max_plus = stepper_button("+");
        let max_lbl = bound_label();
        max_lbl.set_text(&ModRow::fmt_bound(row.max_filter));
        min_group.set_valign(gtk4::Align::Center);
        max_group.set_valign(gtk4::Align::Center);
        if let Some((a, b)) = self.columns.borrow().as_ref() {
            a.add_widget(&min_group);
            b.add_widget(&max_group);
        }
        max_group.append(&max_minus);
        max_group.append(&max_lbl);
        max_group.append(&max_plus);

        hbox.append(&check);
        hbox.append(&label);
        hbox.append(&min_group);
        hbox.append(&max_group);
        hbox.add_css_class("mod-row");
        self.mods_box.append(&hbox);

        // Wire toggles / steppers — every closure carries its own clones.
        let st = self.state.clone();
        let lbl = label.clone();
        let stale_res = self.results.clone();
        let stale_cap = self.stale_lbl.clone();
        // Toggles stage filter state only. Search fires on a deliberate
        // Search press (intent-gating, since 2026-11-14 — every throttled request is a spent request).
        check.connect_toggled(move |c| {
            let active = c.is_active();
            lbl.set_opacity(if active { 1.0 } else { UNTICKED_OPACITY });
            {
                let mut s = st.borrow_mut();
                if let Some(item) = s.item.as_mut() {
                    if let Some(r) = item.rows.get_mut(i) {
                        r.enabled = active;
                    }
                }
            }
            stale_res.set_opacity(0.45);
            stale_cap.set_visible(true);
        });

        for (minus, plus, b_lbl, is_min) in [
            (min_minus, min_plus, min_lbl.clone(), true),
            (max_minus, max_plus, max_lbl, false),
        ] {
            let st = self.state.clone();
            let lm = b_lbl.clone();
            let sr = self.results.clone();
            let sc = self.stale_lbl.clone();
            minus.connect_clicked(move |_| {
                let mut s = st.borrow_mut();
                if let Some(item) = s.item.as_mut() {
                    if let Some(r) = item.rows.get_mut(i) {
                        bump(r, is_min, false);
                        lm.set_text(&ModRow::fmt_bound(bound_of(r, is_min)));
                    }
                }
            sr.set_opacity(0.45);
            sc.set_visible(true);
            });
            let st = self.state.clone();
            let lp = b_lbl.clone();
            let sr = self.results.clone();
            let sc = self.stale_lbl.clone();
            plus.connect_clicked(move |_| {
                let mut s = st.borrow_mut();
                if let Some(item) = s.item.as_mut() {
                    if let Some(r) = item.rows.get_mut(i) {
                        bump(r, is_min, true);
                        lp.set_text(&ModRow::fmt_bound(bound_of(r, is_min)));
                    }
                }
            sr.set_opacity(0.45);
            sc.set_visible(true);
            });
        }
    }

    /// Rider 1 (staleness dim): any filter change dims the displayed comps
    /// and shows the caption; fresh comps clear both. Honest-by-reflex.
    fn clear_stale(&self) {
        self.results.set_opacity(1.0);
        self.stale_lbl.set_visible(false);
    }

    /// Called when processed results arrive: the comp shelf.
    /// URL arrives via set_trade_url separately (worker owns the search id).
    pub fn show_results(&self, comps: &[pitem::CompRow], total: u64, rung: RelaxRung, instant: bool) {
        clear_box(&self.results);
        self.clear_stale();
        // Every completed search is saved, zeros included.
        self.record_history(comps, total, rung);

        if comps.is_empty() {
            self.hide_card();
            self.status.set_markup(&format!(
                "<span foreground=\"{fg}\">⚠ no results even at “{}” — market genuinely lacks it</span>",
                rung.label(), fg = crate::theme::hex("warning")
            ));
            self.trade_btn.set_sensitive(false);
            return;
        }

        // Competitive floor = cheapest normalized row (ratified design rule).
        let floor = comps.iter().find_map(|c| c.divine.map(|d| small_value(d, c.exalted)));

        if total <= 5 {
            let nz = Label::new(None);
            nz.set_xalign(0.0);
            nz.set_wrap(true);
            nz.add_css_class("dim");
            nz.set_markup(
                "<span size=\"smaller\">near-zero comps — no peers; prices below are exploratory.</span>",
            );
            self.results.append(&nz);
        }

        self.card.show_open();
        for (i, c) in comps.iter().enumerate() {
            self.results.append(&comp_row(i + 1, c));
        }
        self.card.grow_smoothly();

        // The summary lives under the card's title now; the general status
        // line steps aside while results show.
        // "relaxed to …" only when the search was loosened (2026-12-23: "relaxed to your filters" read as if it had been).
        let how = if rung == RelaxRung::UserFilters { "your filters".to_string() } else { format!("relaxed to “{}”", rung.label()) };
        self.card.summary.set_markup(&format!(
            "<span size=\"smaller\">{} {} · {how}</span>",
            total,
            if instant { "instant buyout" } else { "live" },
        ));
        clear_box(&self.card.floor);
        let floor_chip = match floor {
            Some((f, unit)) => price_chip(&f, unit, 18, true),
            None => match comps.first() {
                Some(c) => price_chip(&fmt_amount(c.amount), &c.currency, 18, true),
                None => price_chip("n/a", "", 18, false),
            },
        };
        // Apart from the text before it, so a narrow panel shortens that
        // and never the price.
        let word = Label::new(None);
        word.set_markup("<span size=\"smaller\">· floor:</span>");
        word.set_widget_name("results-summary"); // the same dim text
        word.set_tooltip_text(Some("The cheapest listing"));
        self.card.floor.append(&word);
        self.card.floor.append(&floor_chip);
        self.status.set_visible(false);
        self.trade_btn.set_sensitive(true);
    }

    /// Rate-limited state entered (Event::RateLimited): arm the countdown,
    /// gray the Search button, bench the ladder (results + deep link
    /// cleared) — we back off, never fight. Server owns the clock; we
    /// just tick it.
    pub fn begin_rate_limited(&self, secs: u64) {
        self.pacing.set(false);
        self.rate_until.set(Some(
            std::time::Instant::now() + std::time::Duration::from_secs(secs.max(1)),
        ));
        self.search_btn.set_sensitive(false);
        self.set_trade_url(None);
        clear_box(&self.results);
        self.hide_card();
        self.tick_rate_limited();
    }

    /// Pacing countdown (no refusal, nothing spent): the last results STAY
    /// on screen and the countdown lives on the Search button. `held` =
    /// a press was held back (status says why); otherwise this is the
    /// after-search countdown, shown without the user having to press.
    pub fn begin_cooldown(&self, secs: u64, held: bool) {
        if held {
            self.status.set_markup(&cooldown_markup(secs));
            self.status.set_visible(true);
        }
        self.pacing.set(true);
        self.rate_until.set(Some(
            std::time::Instant::now() + std::time::Duration::from_secs(secs.max(1)),
        ));
        self.search_btn.set_sensitive(false);
        self.tick_rate_limited();
    }

    /// A search reported back (results, error, refusal or pacing): the
    /// button wakes up unless a countdown is still running.
    pub fn search_finished(&self) {
        self.searching.set(false);
        if self.rate_until.get().is_none() {
            self.search_btn.set_sensitive(true);
        }
    }

    /// Heartbeat hook (the 50 ms event-drain tick already runs): repaint
    /// the countdown from the single deadline source of truth. At zero the
    /// button lifts — and the limiter on the worker thread still enforces
    /// server truth before the next request actually fires.
    pub fn tick_rate_limited(&self) {
        let Some(until) = self.rate_until.get() else {
            return; // no countdown armed — heartbeat no-ops
        };
        let remaining = until.saturating_duration_since(std::time::Instant::now());
        // The live countdown is always on the Search button. A GGG refusal
        // also keeps its orange notice in the status line; pacing leaves
        // the status (price floor) alone.
        let pacing = self.pacing.get();
        if remaining.is_zero() {
            self.rate_until.set(None);
            self.search_btn.set_label("Search");
            self.search_btn.set_sensitive(!self.searching.get());
            if !pacing {
                self.status.set_markup(&rate_countdown_markup(0));
            }
        } else {
            let secs = remaining.as_secs() + 1;
            self.search_btn.set_label(&search_button_label(secs));
            if !pacing {
                self.status.set_markup(&rate_countdown_markup(secs));
            }
        }
    }

    /// Deep link bookkeeping — the worker knows the search id, panel opens it.
    pub fn set_trade_url(&self, url: Option<String>) {
        self.state.borrow_mut().trade_url = url.clone();
        self.trade_btn.set_sensitive(url.is_some());
    }

    /// Search-failure display: red status line, results cleared, no link.
    pub fn show_search_error(&self, msg: &str) {
        clear_box(&self.results);
        self.hide_card();
        self.trade_btn.set_sensitive(false);
        self.status.set_markup(&format!(
            "<span foreground=\x22{}\x22>⚠ {}</span>",
            crate::theme::hex("danger"),
            glib::markup_escape_text(msg)
        ));
    }

    /// Re-resolve the target output and apply it while the surface is
    /// unmapped. Called on every trigger (Event::Checking) so the "auto"
    /// knob follows the game's monitor; explicit connectors just re-pin.
    pub fn reanchor(&self, sel: &crate::config::MonitorSel) {
        // The theme first: "System" follows the desktop, whose colours can
        // change with the wallpaper (DMS).
        crate::theme::refresh();
        let target = crate::monitorsel::resolve(sel);
        if target.is_none() {
            eprintln!("[panel] reanchor: no match — compositor default output");
        }
        // Moving to another monitor needs the panel off screen for a moment.
        // On the SAME monitor it stays up: it used to hide and reshow on
        // every price-check press, a blink (and it ran the "panel closed"
        // steps, which could shut History) — 2026-11-21.
        if self.window.is_visible() {
            let same = target.as_ref().is_some_and(|m| m.connector().map(|c| c.to_string()).unwrap_or_default() == self.place.monitor.borrow().0);
            if same || target.is_none() {
                self.fit_to_monitor(target.as_ref());
                return;
            }
            self.window.set_visible(false);
        }
        self.window.set_monitor(target.as_ref());
        self.fit_to_monitor(target.as_ref());
        self.place.on_monitor(&self.window, target.as_ref());
    }

    /// Middle click anywhere on the panel (2026-12-25): `close`
    /// runs, which sends the same Dismiss as Ctrl+Alt+x. Mouse clicks reach
    /// the panel without it having the keyboard, so nothing changes for the
    /// game. Skipped when switched off in Settings → Window, and over a text
    /// box, where a middle click pastes (a Linux habit some users keep).
    pub fn on_middle_click(&self, close: impl Fn() + 'static) {
        let g = gtk4::GestureClick::new();
        g.set_button(gdk::BUTTON_MIDDLE);
        // Capture: seen before any button or list under the pointer.
        g.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let w = self.window.clone();
        g.connect_pressed(move |g, _n, x, y| {
            if !crate::config::load().middle_click_close || over_text_box(&w, x, y) {
                return;
            }
            g.set_state(gtk4::EventSequenceState::Claimed);
            close();
        });
        self.window.add_controller(g);
    }

    /// Ctrl+Alt+x: hide, and open in the usual spot next time.
    /// The price-check key was pressed while the panel may hold the
    /// keyboard (2026-12-28: after clicking the Market, the key
    /// said "No window is in front"; on Niri the panel isn't a window).
    /// The keyboard goes back to the game so the check can go on; while
    /// Settings or the Market stays open, typing is allowed again a moment
    /// later (the game keeps the keyboard until the panel is clicked).
    pub fn release_keys_for_check(&self) {
        keyboard_to_game(&self.window);
        let (w, sl, mb) = (self.window.clone(), self.slide.clone(), self.market_btn.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(700), move || {
            if w.is_visible() && (sl.is_open() || mb.is_active()) && w.keyboard_mode() == KeyboardMode::None {
                allow_typing(&w);
            }
        });
    }

    pub fn hide(&self) {
        self.settings_at_check.set(None);
        self.window.set_visible(false);
        self.market_btn.set_active(false); // hidden: the drawer shuts at once
        self.slide.close_now(); // also hands the keyboard back to the game
        crate::kwin::return_focus_soon();
        self.place.reset(&self.window);
        (self.reset_size)();
    }

    /// Startup: the results height saved by the divider (config.toml).
    pub fn apply_saved_results_height(&self, h: Option<i32>) {
        if self.remember.get() {
            self.card.set_height(h);
        }
    }

    /// Startup: apply the size saved by the grip (config.toml).
    pub fn apply_saved_size(&self, width: Option<i32>, mods_h: Option<i32>) {
        if !self.remember.get() {
            return; // built-in size every time ("Remember window size" off)
        }
        self.grip.want.set((width, mods_h));
        self.grip.apply(&self.main_view, &self.mods_scroll);
    }

    /// Re-fit the saved height to the monitor the panel is about to open on
    /// (the two monitors differ: 1440 vs 1080 tall). Never saved — moving
    /// back to the big monitor restores the full chosen height.
    fn fit_to_monitor(&self, monitor: Option<&gdk::Monitor>) {
        if let Some(m) = monitor {
            self.grip.max_mods_h.set(max_mods_height(m.geometry().height()));
        }
        self.grip.apply(&self.main_view, &self.mods_scroll);
    }
}

// ------------------------------------------------------------ resize grip --
// "corn grip" 🌽 — codename only; users see a plain grip.
// Sizes are logical pixels (GTK's own unit), not a fraction of the monitor:
// the boring choice — the panel keeps the size you gave it on either
// monitor, and only shrinks if a monitor is too short to fit it.

const MIN_W: i32 = 400;
const MAX_W: i32 = 1400;
const MIN_MODS_H: i32 = 120;
/// The built-in mod-list height (before anyone resizes).
const DEFAULT_MODS_H: i32 = 340;
/// Room kept for everything that isn't the mod list (top margin 48,
/// league bar, title, status, results, buttons) plus breathing space.
const NON_MODS_ALLOWANCE: i32 = 48 + 360;

/// Tallest mod list that still fits a monitor `monitor_h` pixels tall.
pub fn max_mods_height(monitor_h: i32) -> i32 {
    (monitor_h - NON_MODS_ALLOWANCE).max(MIN_MODS_H)
}

/// New (panel width, mod-list height) for a grip drag: the size when the
/// grip was grabbed plus the pointer's total travel. The left edge is
/// pinned for the drag, so the corner follows the pointer one-to-one.
pub fn grip_target(w0: i32, mods_h0: i32, dx: f64, dy: f64, max_mods_h: i32) -> (i32, i32) {
    let w = (w0 as f64 + dx).round() as i32;
    let h = (mods_h0 as f64 + dy).round() as i32;
    (w.clamp(MIN_W, MAX_W), h.clamp(MIN_MODS_H, max_mods_h.max(MIN_MODS_H)))
}

struct GripState {
    /// (width, mod-list height) the user chose; None = built-in layout.
    want: Cell<(Option<i32>, Option<i32>)>,
    /// Stands in for the mod list while no item is shown, so the grip can
    /// still set the panel's height (2026-11-20: "we can't resize
    /// the window when no item is being searched"). Same height as the
    /// list would have; hidden whenever the list is shown.
    filler: gtk4::Box,
    /// Tallest mod list the current monitor allows.
    max_mods_h: Cell<i32>,
    /// Bumped by every `apply`, so a running grow animation of the mod list
    /// (`Panel::grow_mods_from`) stops when the size is set another way.
    anim_gen: Rc<Cell<u32>>,
}

impl Default for GripState {
    fn default() -> Self {
        // Until the first re-anchor tells us the monitor, assume the
        // shorter one (1080) so nothing ever spills off-screen.
        let filler = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        filler.set_visible(false);
        GripState { want: Cell::new((None, None)), filler, max_mods_h: Cell::new(max_mods_height(1080)), anim_gen: Rc::new(Cell::new(0)) }
    }
}

impl GripState {
    /// Push the chosen size onto the widgets. The panel then sizes to them
    /// (layer-shell surfaces take their size from their contents).
    /// `view` is the price view: the grip sets its width.
    fn apply(&self, view: &gtk4::Box, mods: &ScrolledWindow) {
        self.anim_gen.set(self.anim_gen.get().wrapping_add(1)); // stop a grow animation
        let (w, h) = self.want.get();
        if let Some(w) = w {
            view.set_size_request(w.clamp(MIN_W, MAX_W), -1);
        }
        // No item shown: the filler takes the chosen height instead (from
        // nothing up, so the empty panel stays small until dragged).
        // get_visible = the list's own switch; is_visible is also false
        // whenever the whole window is hidden, which left the filler on
        // BESIDE the list: the first price check opened the panel twice as
        // tall, the second put it right.
        match h {
            Some(h) if !mods.get_visible() => {
                self.filler.set_size_request(-1, h.clamp(0, self.max_mods_h.get().max(MIN_MODS_H)));
                self.filler.set_visible(true);
            }
            _ => self.filler.set_visible(false),
        }
        if let Some(h) = h {
            let h = h.clamp(MIN_MODS_H, self.max_mods_h.get().max(MIN_MODS_H));
            // Fixed height once chosen: short lists leave space, long lists
            // scroll — predictable, which is the point of choosing a size.
            set_fixed_height(mods, h);
        } else {
            mods.set_min_content_height(-1);
            mods.set_max_content_height(DEFAULT_MODS_H.min(self.max_mods_h.get()));
        }
    }
}

// ------------------------------------------------------- move handle --
// Layer-shell panels can't be moved by the compositor, but the panel can
// move itself: it is pinned to the top edge with a gap ("margin"), and
// pinning it to the LEFT edge too with a gap of x pixels puts it x pixels
// from the left. 2026-11-18: free placement while it's open;
// closing it (✕ or Ctrl+Alt+x) puts it back in the usual spot (top,
// centred) for next time — nothing is saved. A new price check while it
// is open keeps it where the user put it.

/// The usual spot's gap from the top of the screen.
const DEFAULT_TOP: i32 = 48;
/// The History sidebar's width, always: wide enough for a folder's
/// "N searches · latest price · time" line.
const SIDEBAR_W: i32 = 430;
/// Room the Market drawer adds on the panel's left when open. 450 since
/// Watchlist folders (2026-11-22).
const MARKET_W: i32 = 450;
/// The Market's refresh button: at most one poe.ninja fetch this often.
const MARKET_MIN_REFRESH: std::time::Duration = std::time::Duration::from_secs(60);
/// The keyboard goes back to the game. On KDE Plasma the click that gave
/// the panel the keyboard also made it the active window, so the game
/// fell behind the taskbar (2026-12-27): it gets its place back.
fn keyboard_to_game(w: &Window) {
    let had = w.keyboard_mode() != KeyboardMode::None;
    w.set_keyboard_mode(KeyboardMode::None);
    PANEL_KEYS.store(false, std::sync::atomic::Ordering::Relaxed);
    if had && on_kde() {
        // Unless the panel took the keyboard again meanwhile (the Key binds
        // record button: pressed outside a text box, then it asks for keys).
        let w = w.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
            if w.keyboard_mode() == KeyboardMode::None {
                crate::kwin::return_focus();
            }
        });
    }
}

fn on_kde() -> bool {
    *crate::desktop::current() == crate::desktop::Desktop::Kde
}

/// Settings or the Market is open, so the panel may take typing. Niri:
/// the keyboard comes only when the panel is clicked (OnDemand). KDE
/// Plasma makes the panel the active window the moment it may take
/// typing (KWin's source, 2026-12-27), which pushed the game behind the
/// taskbar as soon as Settings opened; there it waits until a text box
/// is clicked (`typing_on_click`).
fn allow_typing(w: &Window) {
    if !on_kde() {
        w.set_keyboard_mode(KeyboardMode::OnDemand);
        PANEL_KEYS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The panel may be holding the keyboard (Settings or the Market open and
/// clicked). Read by the price check, off the main thread.
static PANEL_KEYS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn panel_may_have_keys() -> bool {
    PANEL_KEYS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Is this spot part of something typed into (a text box, a search box,
/// a number box)? Anything else in the panel is just clicked.
fn is_text_box(w: &gtk4::Widget) -> bool {
    let mut at = Some(w.clone());
    while let Some(x) = at {
        if x.is::<gtk4::Editable>() {
            return true;
        }
        at = x.parent();
    }
    false
}

/// The keyboard is wanted now (a text box was clicked, or Key binds is
/// about to record a key).
pub fn take_keys_for_typing(w: &Window) {
    if w.keyboard_mode() == KeyboardMode::None {
        w.set_keyboard_mode(KeyboardMode::OnDemand);
        PANEL_KEYS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The overlay's name for its windows. KDE Plasma treats a window by this
/// name (KWin, 2026-12-27): an unknown name is an ordinary app window,
/// which gets the open animation (the slow spawn) and is made the active
/// window when clicked. "dock" is what Plasma's own panels use: no open
/// animation, and no focus unless it's asked for. Niri keeps the old name.
pub fn layer_namespace() -> &'static str {
    if *crate::desktop::current() == crate::desktop::Desktop::Kde {
        "dock"
    } else {
        "exiled-overlay"
    }
}

/// Panel width assumed before the panel has been drawn once.
const ASSUMED_W: i32 = 460;

/// Keep a panel `size` long fully inside a screen side `screen` long.
pub fn clamp_on_screen(pos: i32, screen: i32, size: i32) -> i32 {
    pos.clamp(0, (screen - size).max(0))
}

/// Where the panel goes during a drag: where it was when grabbed, plus
/// how far the pointer has travelled since. One-to-one, like a normal
/// window.
///
/// Evidence (test, 2026-11-18): while the button is
/// held, Niri keeps measuring the pointer from where the panel was when it
/// was grabbed — after each 80 px move the reported distance stayed ~80
/// instead of dropping to 0. So the reported distance is the total travel
/// since the grab. The earlier versions added it to the panel's CURRENT
/// place on every step, multiplying the movement ("way ahead of the
/// mouse"); the stale-report theories were wrong.
pub fn drag_target(grabbed_at: (i32, i32), travelled: (f64, f64)) -> (i32, i32) {
    (grabbed_at.0 + travelled.0.round() as i32, grabbed_at.1 + travelled.1.round() as i32)
}

/// Where a click really is, in the window, when the window's left edge
/// has moved from `then` (at the last mouse report) to `now` under a still
/// mouse; nothing when it hasn't (a pixel or two is rounding).
pub fn real_click_x(x: f64, then: i32, now: i32) -> Option<f64> {
    let moved = then - now;
    (moved.abs() > 2).then(|| x + moved as f64)
}

/// The reference for `real_click_x` after a mouse report at (x, y) in the
/// window, with the window's left edge at `left`: kept when the position
/// is the same as before (GTK repeating it to itself), renewed when it is
/// a real move.
pub fn fresh_report(old: Option<(f64, f64, i32)>, x: f64, y: f64, left: Option<i32>) -> Option<(f64, f64, i32)> {
    match old {
        Some((ox, oy, _)) if (ox - x).abs() < 0.5 && (oy - y).abs() < 0.5 => old,
        _ => left.map(|l| (x, y, l)),
    }
}

/// How the desktop reports the pointer during a drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragReports {
    /// Niri: the total travel since the grab, as if the panel hadn't moved
    /// (`drag_target`).
    SinceGrab,
    /// KDE Plasma (and Hyprland, the usual Wayland way): measured from
    /// where the panel is NOW, so each report is how far the pointer is
    /// from the grab point on the moved panel. Treating these as Niri's
    /// put the panel at the right spot one frame and back near the start
    /// the next, over and over: the lag and the "ghost" window (tests on Plasma, a Plasma VM and Hyprland, 2026-12-27).
    FromHere,
}

impl DragReports {
    pub fn for_desktop() -> DragReports {
        if *crate::desktop::current() == crate::desktop::Desktop::Niri {
            DragReports::SinceGrab
        } else {
            DragReports::FromHere
        }
    }
}

/// Where the panel goes for a pointer report (see `DragReports`).
pub fn drag_step(reports: DragReports, grabbed_at: (i32, i32), now_at: (i32, i32), offset: (f64, f64)) -> (i32, i32) {
    match reports {
        DragReports::SinceGrab => drag_target(grabbed_at, offset),
        DragReports::FromHere => drag_target(now_at, offset),
    }
}

/// The panel's usual spot along the top of the screen (2026-11-18: Settings → General → Default panel position).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Home {
    Left,
    Centre,
    Right,
}

/// Gap from the screen's side when the usual spot is left or right.
const SIDE_GAP: i32 = 24;

impl Home {
    pub const ALL: [Home; 3] = [Home::Left, Home::Centre, Home::Right];
    pub fn from_config(v: Option<&str>) -> Home {
        match v {
            Some("left") => Home::Left,
            Some("right") => Home::Right,
            _ => Home::Centre,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Home::Left => "left",
            Home::Centre => "centre",
            Home::Right => "right",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Home::Left => "Top left",
            Home::Centre => "Top centre",
            Home::Right => "Top right",
        }
    }
    /// The panel's left edge in the usual spot, for a panel `width` wide.
    pub fn x(self, mon_w: i32, width: i32) -> i32 {
        match self {
            Home::Left => SIDE_GAP,
            Home::Centre => (mon_w - width) / 2,
            Home::Right => (mon_w - width - SIDE_GAP).max(0),
        }
    }
}

/// Where the window goes, worked out in one place (placement clean-up,
/// 2026-11-21: "fix any jarring movements").
///
/// The one idea: **the price checker has a spot on screen, and the drawers
/// grow out of it** — the Market to its left, History to its right. The
/// window's edge follows from the spot and whatever is drawn beside it, so
/// opening or closing a drawer never moves the price checker, unless the
/// screen edge leaves no room (then it steps aside just enough).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// Held by the screen's right edge (true) or left edge (false).
    pub anchor_right: bool,
    /// Distance from that edge to the window.
    pub margin: i32,
    /// Where the price checker's own left edge ends up.
    pub panel_x: i32,
}

/// The layout for a price checker `panel_w` wide with `market_w` drawn on
/// its left and `history_w` on its right. `chosen_x`: where the user
/// dragged the price checker (its left edge), or None for the usual spot.
///
/// - Top right (not dragged): held by the right edge, so anything that
///   widens the window (History, Settings, the grip) grows to the left.
/// - Everything else: held by the left edge, the price checker at its spot
///   (top left, centred, or where it was dragged), the whole window kept
///   on screen.
pub fn layout(home: Home, chosen_x: Option<i32>, mon_w: i32, panel_w: i32, market_w: i32, history_w: i32) -> Layout {
    let total = market_w + panel_w + history_w;
    if chosen_x.is_none() && home == Home::Right {
        let panel_x = (mon_w - SIDE_GAP - history_w - panel_w).max(market_w);
        return Layout { anchor_right: true, margin: SIDE_GAP, panel_x };
    }
    let want = chosen_x.unwrap_or(match home {
        Home::Left => SIDE_GAP,
        _ => (mon_w - panel_w) / 2,
    });
    let window_x = clamp_on_screen(want - market_w, mon_w, total);
    Layout { anchor_right: false, margin: window_x, panel_x: window_x + market_w }
}

struct PlaceState {
    /// The usual spot (left, centre or right along the top).
    home: Cell<Home>,
    /// The monitor the panel is on now: (connector, width, height).
    monitor: RefCell<(String, i32, i32)>,
    /// Where the user put the price checker (its left edge x, top y);
    /// None = the usual spot.
    chosen: Cell<Option<(i32, i32)>>,
    /// Where the price checker actually is now (left edge x, top y).
    current: Cell<(i32, i32)>,
    /// The window's own left edge on screen, as last placed. The window is
    /// a little wider than the panels inside it (the frame and shadow), so
    /// holding its right edge must use its real width, not the panels'.
    window_x: Cell<i32>,
    /// History is drawn (or sliding) beside the panel.
    history_open: Cell<bool>,
    /// The Market drawer is drawn (or sliding) beside the panel.
    market_open: Cell<bool>,
    /// While the Market drawer slides: the window's right edge (x) and
    /// top (y), held fixed so the panel doesn't move (see `hold_right`).
    hold: Cell<Option<(i32, i32)>>,
    /// Newest pointer travel not yet applied (see `drag_target`).
    pending: Cell<Option<(f64, f64)>>,
    /// Where the panel was when the drag started.
    grabbed_at: Cell<(i32, i32)>,
    /// The once-per-redraw tick running while a drag is held.
    tick: RefCell<Option<gtk4::TickCallbackId>>,
    /// How this desktop reports the pointer while dragging.
    reports: Cell<DragReports>,
    /// The price-check panel itself (without History or the Market).
    panel: RefCell<Option<gtk4::Box>>,
    /// The price checker's width while Settings covers it (Settings widens
    /// the panel; centring on that width moved the panel). Cleared once
    /// the panel is back to that width.
    frozen_w: Cell<Option<i32>>,
    /// The price checker's last drawn width (a hidden panel reports none;
    /// estimating it instead was 22 px off — measured 2026-11-21).
    last_panel_w: Cell<i32>,
    /// How far in from the window's left edge the price checker sits with
    /// no Market drawn (the frame's shadow room); measured when drawn.
    pad_left: Cell<i32>,
    /// The price checker's width the last placement used.
    placed_w: Cell<i32>,
}

impl PlaceState {
    fn new() -> Self {
        PlaceState {
            home: Cell::new(Home::from_config(crate::config::load().panel_home.as_deref())),
            monitor: RefCell::new((String::new(), 1920, 1080)),
            chosen: Cell::new(None),
            current: Cell::new((0, DEFAULT_TOP)),
            window_x: Cell::new(0),
            history_open: Cell::new(false),
            market_open: Cell::new(false),
            hold: Cell::new(None),
            pending: Cell::new(None),
            tick: RefCell::new(None),
            reports: Cell::new(DragReports::SinceGrab),
            grabbed_at: Cell::new((0, DEFAULT_TOP)),
            panel: RefCell::new(None),
            frozen_w: Cell::new(None),
            last_panel_w: Cell::new(0),
            pad_left: Cell::new(18),
            placed_w: Cell::new(0),
        }
    }

    /// The price checker's own width (drawn, or measured if not yet;
    /// frozen while Settings covers it).
    fn panel_width(&self) -> i32 {
        let drawn = self
            .panel
            .borrow()
            .as_ref()
            .map(|p| {
                let w = p.width();
                if w > 0 && p.is_mapped() {
                    self.last_panel_w.set(w);
                    w
                } else if self.last_panel_w.get() > 0 {
                    self.last_panel_w.get()
                } else {
                    p.measure(gtk4::Orientation::Horizontal, -1).1
                }
            })
            .filter(|w| *w > 0)
            .unwrap_or(ASSUMED_W);
        match self.frozen_w.get() {
            Some(f) if drawn > f => f,
            _ => {
                self.frozen_w.set(None);
                drawn
            }
        }
    }

    /// Settings is about to widen the panel: keep placing by today's width.
    fn freeze_width(&self) {
        self.frozen_w.set(Some(self.panel_width()));
    }

    /// (room left of the price checker inside the window, room right of
    /// it for History). The left room is MEASURED when the panel is drawn
    /// (the frame's shadow plus the Market drawer, margins and all); the
    /// worked-out guess was 24 px short and moved the panel after the
    /// Market slid open (2026-11-21).
    fn drawer_widths(&self, w: &Window) -> (i32, i32) {
        let measured = self
            .panel
            .borrow()
            .as_ref()
            .filter(|p| w.is_visible() && p.is_mapped() && p.width() > 0)
            .and_then(|p| p.compute_point(w, &gtk4::graphene::Point::new(0.0, 0.0)))
            .map(|pt| pt.x().round() as i32);
        let left = match measured {
            Some(x) => {
                if !self.market_open.get() {
                    self.pad_left.set(x);
                }
                x
            }
            None => self.pad_left.get() + if self.market_open.get() { MARKET_W } else { 0 },
        };
        (left, if self.history_open.get() { SIDEBAR_W } else { 0 })
    }

    /// The layout for the current state.
    fn layout_now(&self, w: &Window) -> Layout {
        let (market_w, history_w) = self.drawer_widths(w);
        let mon_w = self.monitor.borrow().1;
        let pw = self.panel_width();
        self.placed_w.set(pw);
        layout(self.home.get(), self.chosen.get().map(|c| c.0), mon_w, pw, market_w, history_w)
    }

    /// The panel has just appeared: on its first frame, if its real width
    /// isn't the one it was placed with (the very first show can only
    /// estimate it — 22 px off, measured 2026-11-21), place it again right
    /// away, instead of it shifting the next time something moves it.
    fn check_first_frame(self: &Rc<Self>, w: &Window) {
        let me = self.clone();
        w.add_tick_callback(move |w, _| {
            let real = me.panel.borrow().as_ref().filter(|p| p.is_mapped()).map_or(0, |p| p.width());
            if real == 0 {
                return glib::ControlFlow::Continue; // not drawn yet
            }
            if real != me.placed_w.get() && me.hold.get().is_none() && !me.frozen_w.get().is_some() {
                me.apply(w);
            }
            glib::ControlFlow::Break
        });
    }

    /// The window's left edge on its monitor, from what it's anchored to.
    fn screen_left(&self, w: &Window) -> i32 {
        let mon_w = self.monitor.borrow().1;
        match (w.is_anchor(Edge::Left), w.is_anchor(Edge::Right)) {
            (true, _) => w.margin(Edge::Left),
            (false, true) => mon_w - w.margin(Edge::Right) - w.width(),
            (false, false) => (mon_w - w.width()) / 2,
        }
    }

    /// Place the window for the current state. The one place that moves it.
    fn apply(&self, w: &Window) {
        let l = self.layout_now(w);
        let mon_h = self.monitor.borrow().2;
        let y = self.chosen.get().map_or(DEFAULT_TOP, |c| c.1);
        let y = clamp_on_screen(y, mon_h, w.height().max(1));
        w.set_anchor(Edge::Left, !l.anchor_right);
        w.set_margin(Edge::Left, if l.anchor_right { 0 } else { l.margin });
        w.set_anchor(Edge::Right, l.anchor_right);
        w.set_margin(Edge::Right, if l.anchor_right { l.margin } else { 0 });
        w.set_margin(Edge::Top, y);
        self.current.set((l.panel_x, y));
        let mon_w = self.monitor.borrow().1;
        self.window_x.set(if l.anchor_right { mon_w - l.margin - w.width() } else { l.margin });
    }

    /// The panel is about to open on `monitor`. Same monitor: stay where
    /// the user put it. Different monitor: back to the usual spot.
    fn on_monitor(&self, w: &Window, monitor: Option<&gdk::Monitor>) {
        if let Some(m) = monitor {
            let name = m.connector().map(|c| c.to_string()).unwrap_or_default();
            let g = m.geometry();
            let changed = self.monitor.borrow().0 != name;
            *self.monitor.borrow_mut() = (name, g.width(), g.height());
            if changed {
                self.chosen.set(None);
            }
        }
        self.apply(w);
    }

    /// Fix the price checker where it is now, so a resize grows the panel
    /// from its left edge instead of re-centring it every frame. Closing
    /// still puts it back in the usual spot.
    fn pin(&self, w: &Window) {
        self.apply(w);
        self.chosen.set(Some(self.current.get()));
        self.apply(w);
    }

    /// A drawer has just been marked shut. If the screen edge had pushed
    /// the price checker aside to make room for it, keep it where it is
    /// now instead of jumping back once the drawer is gone.
    fn keep_here(&self, w: &Window) {
        if self.layout_now(w).panel_x != self.current.get().0 {
            self.chosen.set(Some(self.current.get()));
        }
    }

    fn begin_drag(&self, _w: &Window) {
        self.pending.set(None);
        self.grabbed_at.set(self.current.get());
        self.reports.set(DragReports::for_desktop());
    }

    /// A pointer report arrived: keep only the newest.
    fn report(&self, dx: f64, dy: f64) {
        self.pending.set(Some((dx, dy)));
    }

    /// Once per redraw while dragging: place the panel for the newest
    /// report (one move per redraw is plenty; the screen shows no more).
    fn step(&self, w: &Window) {
        if let Some((dx, dy)) = self.pending.take() {
            let to = drag_step(self.reports.get(), self.grabbed_at.get(), self.current.get(), (dx, dy));
            self.chosen.set(Some(to));
            self.apply(w);
        }
    }

    fn end_drag(&self) {
        self.pending.set(None);
        if let Some(t) = self.tick.borrow_mut().take() {
            t.remove();
        }
        // Where it really landed (the screen edge may have stopped it).
        self.chosen.set(Some(self.current.get()));
    }

    /// The Market drawer is about to slide (call AFTER marking it open or
    /// shut): hold the window by its right edge, so the slide grows or
    /// shrinks it leftwards and the price checker stays where it is. If
    /// the drawer won't fit on the left, the panel steps right first.
    fn hold_right(&self, w: &Window) {
        let l = self.layout_now(w);
        if l.anchor_right {
            self.apply(w); // already held by the right edge
            return;
        }
        let mon_w = self.monitor.borrow().1;
        let width = w.width().max(1);
        // The window's real right edge now (2026-11-21: working it
        // out from the panels' widths left out the frame, so the window sat
        // a few pixels left during the slide, then snapped back). Opening
        // near the left edge: at least far enough right for the drawer.
        let right = match self.hold.get() {
            Some((r, _)) => r, // opened and shut quickly: same edge
            None => {
                let r = self.window_x.get() + width;
                if self.market_open.get() { r.max(width + MARKET_W) } else { r }
            }
        }
        .min(mon_w);
        let y = self.current.get().1;
        self.hold.set(Some((right, y)));
        self.current.set((l.panel_x, y));
        w.set_anchor(Edge::Left, false);
        w.set_margin(Edge::Left, 0);
        w.set_anchor(Edge::Right, true);
        w.set_margin(Edge::Right, (mon_w - right).max(0));
        w.set_margin(Edge::Top, y);
        self.window_x.set(right - width);
    }

    /// The slide has ended: back to the usual placing (same spot).
    fn settle(&self, w: &Window) {
        if self.hold.take().is_some() {
            self.apply(w);
        }
    }

    /// Closed: next time it opens in the usual spot.
    fn reset(&self, w: &Window) {
        self.hold.set(None);
        self.chosen.set(None);
        self.frozen_w.set(None);
        self.apply(w);
    }
}

// -------------------------------------------------------------- market --

/// What the Market drawer is showing.
struct MarketUi {
    view: crate::market::View,
    /// None = all groups.
    group: Option<String>,
    search: String,
    /// The groups in the dropdown (poe.ninja ids), after "All groups".
    groups: Vec<String>,
    /// Watchlist folders opened since the overlay started.
    open_folders: std::collections::HashSet<String>,
}

/// The Market drawer (2026-11-20, for day traders): poe.ninja's
/// exchange in four views — Movers, Busiest, Watchlist, All — with a group
/// filter and a name search. Returns the drawer and an "opening" function
/// that fetches fresh numbers if poe.ninja's are older than the
/// currency-price refresh time. Nothing here touches GGG's trade site.
fn market_drawer() -> (gtk4::Box, Rc<dyn Fn()>, Rc<dyn Fn()>, Rc<dyn Fn(&str)>) {
    let side = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    side.set_size_request(MARKET_W - 24, -1);

    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title = Label::new(Some("Market"));
    title.set_xalign(0.0);
    title.set_widget_name("price-title");
    let age = Label::new(None);
    age.set_hexpand(true);
    age.set_xalign(1.0);
    age.set_ellipsize(gtk4::pango::EllipsizeMode::Start);
    age.set_max_width_chars(1);
    age.add_css_class("dim");
    // Refresh now (at most once a minute: poe.ninja asks for no fast
    // polling, and its numbers only move every so often).
    let refresh_btn = Button::from_icon_name("view-refresh-symbolic");
    refresh_btn.add_css_class("flat");
    refresh_btn.set_valign(gtk4::Align::Center);
    refresh_btn.set_tooltip_text(Some("Update from poe.ninja now"));
    head.append(&title);
    head.append(&age);
    head.append(&refresh_btn);
    side.append(&head);

    // Group filter and name search.
    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let group_names = gtk4::StringList::new(&["All groups"]);
    let group_dd = gtk4::DropDown::new(Some(group_names.clone()), None::<gtk4::Expression>);
    group_dd.set_tooltip_text(Some("Show one group only"));
    let search = gtk4::SearchEntry::new();
    search.set_placeholder_text(Some("Search"));
    search.set_hexpand(true);
    controls.append(&group_dd);
    controls.append(&search);
    side.append(&controls);

    // The four views, as gliding tabs (controls restyle).
    let labels: Vec<&str> = crate::market::View::ALL.iter().map(|v| v.label()).collect();
    let tabs = glide_tabs(&labels);
    tabs.bar.add_css_class("mk-tabs");
    let tab_btns = tabs.buttons.clone();
    // The starting tab: Settings → Market → Start on, or the remembered
    // one (Settings → Window); the group too, when remembering.
    let remembered = crate::ui_state::load();
    let cfg0 = crate::config::load();
    let start = crate::market::View::starting(&cfg0, remembered.market_view.as_deref());
    let start_group = if cfg0.remember_market_view { remembered.market_group.clone() } else { None };
    let start_i = crate::market::View::ALL.iter().position(|v| *v == start).unwrap_or(0);
    tab_btns[start_i].set_active(true);
    side.append(&tabs.bar);

    // History's list: cards 6 px apart, clear of the scroll bar.
    // Two copies side by side (controls restyle: "animate the new view in
    // sliding"): a new tab's list is drawn into the hidden copy, which then
    // slides in. Anything else (a refresh, the search box) redraws the
    // copy on screen in place.
    let make_page = || {
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        list.set_margin_end(14);
        let scroll = ScrolledWindow::new();
        scroll.set_hscrollbar_policy(gtk4::PolicyType::Never);
        // The drawer takes the panel's height, never sets its own: the list
        // fills what's there and scrolls (2026-11-20: a taller drawer
        // stretched the panel, even for one frame on opening).
        scroll.set_min_content_height(120);
        scroll.set_propagate_natural_height(false);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&list));
        (list, scroll)
    };
    let pages_lists: [(gtk4::Box, ScrolledWindow); 2] = [make_page(), make_page()];
    let pages = view_slider(&[pages_lists[0].1.upcast_ref(), pages_lists[1].1.upcast_ref()]);
    let lists = [pages_lists[0].0.clone(), pages_lists[1].0.clone()];
    let scrolls = [pages_lists[0].1.clone(), pages_lists[1].1.clone()];
    // Which copy is on screen.
    let cur = Rc::new(Cell::new(0usize));
    side.append(&pages);

    let foot = Label::new(Some("From poe.ninja. Movers leave out items with under 1 div traded (a single sale isn't a trend). ★ adds an item to your Watchlist."));
    foot.set_xalign(0.0);
    foot.set_wrap(true);
    foot.set_max_width_chars(1);
    foot.set_hexpand(true);
    foot.add_css_class("dim");
    side.append(&foot);

    for w in [head.upcast_ref::<gtk4::Widget>(), controls.upcast_ref(), tabs.bar.upcast_ref(), foot.upcast_ref()] {
        w.set_margin_end(10);
    }
    let ui = Rc::new(RefCell::new(MarketUi { view: start, group: start_group, search: String::new(), groups: vec![], open_folders: Default::default() }));

    // Draw the list for the current view from the newest snapshot.
    // The redraw needs itself (unpinning in the Watchlist redraws), so it
    // reaches itself through this slot. The drawer lives as long as the app.
    let me: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
    // The last fetch failed (no network, or poe.ninja is down).
    let failed = Rc::new(Cell::new(false));
    // What the list on screen was drawn from (`market_drawn_from`).
    let drawn: Rc<RefCell<String>> = Rc::default();
    let failed_seen = failed.clone();
    let render: Rc<dyn Fn()> = {
        let (lists, cur, ui, age, group_names, group_dd) = (lists.clone(), cur.clone(), ui.clone(), age.clone(), group_names.clone(), group_dd.clone());
        let failed = failed.clone();
        let me = me.clone();
        let drawn = drawn.clone();
        Rc::new(move || {
                *drawn.borrow_mut() = market_drawn_from(failed.get());
                let list = lists[cur.get()].clone();
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                }
                let Some(snap) = crate::ninja::market_snapshot() else {
                    age.set_text("");
                    list.append(&market_note(if failed.get() { MARKET_UNREACHABLE } else { "Loading the market from poe.ninja…" }));
                    return;
                };
                let rows = snap.rows;
                // Which league, and how fresh (2026-11-20: "what
                // league market is being served?").
                // The age smaller than the league, so the league name has
                // the room (2026-12-19).
                age.set_markup(&format!(
                    "{} <span size=\"smaller\">· {}</span>",
                    glib::markup_escape_text(&snap.league),
                    glib::markup_escape_text(&crate::market::age_words(snap.when)),
                ));
                // Fill the group dropdown the first time (or if it changed).
                let groups = crate::market::groups(&rows);
                if ui.borrow().groups != groups {
                    let labels: Vec<String> = groups.iter().map(|g| crate::market::group_words(g)).collect();
                    let refs: Vec<&str> = std::iter::once("All groups").chain(labels.iter().map(String::as_str)).collect();
                    ui.borrow_mut().groups = groups.clone();
                    group_names.splice(0, group_names.n_items(), &refs);
                    // Keep the chosen (or remembered) group if it's there.
                    let keep = ui.borrow().group.clone();
                    let at = keep.as_ref().and_then(|g| groups.iter().position(|x| x == g)).map_or(0, |i| i + 1);
                    if at == 0 {
                        ui.borrow_mut().group = None;
                    }
                    group_dd.set_selected(at as u32);
                }
                // poe.ninja answered with an empty list. It never says why (a
                // new league, or trouble on its side), so neither do we.
                if rows.is_empty() {
                    list.append(&market_note(&market_empty_words(&snap.league)));
                    return;
                }
                let watch = crate::market::load_watch();
                // Settings → Market, read fresh so changes apply at once.
                let cfg = crate::config::load();
                let unit = crate::market::PriceUnit::from_config(&cfg);
                let u = ui.borrow();
                let (first, second) =
                    crate::market::rows_for(&rows, u.view, u.group.as_deref(), &u.search, &watch, crate::market::top_n(&cfg), crate::market::min_volume(&cfg));
                let again: Rc<dyn Fn()> = {
                    let me = me.clone();
                    Rc::new(move || {
                        let f = me.borrow().clone();
                        if let Some(f) = f {
                            // After this click's handler returns.
                            glib::idle_add_local_once(move || f());
                        }
                    })
                };
                let watch_view = u.view == crate::market::View::Watchlist;
                drop(u);
                let add = |heading: Option<&str>, rows: &[&crate::ninja::MarketRow]| {
                    if let Some(h) = heading {
                        let l = Label::new(Some(h));
                        l.set_xalign(0.0);
                        l.add_css_class("group-head");
                        l.set_margin_top(4);
                        list.append(&l);
                    }
                    for r in rows {
                        let pair_name = r.pair.as_deref().map(|p| rows.iter().find(|x| x.id == p).map_or(p.to_string(), |x| x.name.clone()));
                        list.append(&market_row(r, unit, pair_name.as_deref(), watch.contains(&r.id), if watch_view { Some(again.clone()) } else { None }));
                    }
                };
                match ui.borrow().view {
                    crate::market::View::Movers => {
                        add(Some("Rising (7 days)"), &first);
                        add(Some("Falling (7 days)"), &second);
                        if first.is_empty() && second.is_empty() {
                            list.append(&market_note("No movers here."));
                        }
                    }
                    crate::market::View::Watchlist if first.is_empty() => {
                        list.append(&market_note("Nothing pinned yet. Press ★ on any item to watch it here."));
                    }
                    // Folders and lone items, in the order chosen in
                    // Settings → Market (2026-11-22). The group
                    // filter and search still apply: a folder shows only
                    // its matching items, and hides when none match.
                    crate::market::View::Watchlist => {
                        let shown: std::collections::HashMap<&str, &crate::ninja::MarketRow> = first.iter().map(|r| (r.id.as_str(), *r)).collect();
                        let by_id: std::collections::HashMap<&str, &str> = rows.iter().map(|r| (r.id.as_str(), r.name.as_str())).collect();
                        let fallback = crate::watchlist::names();
                        let name = |id: &str| by_id.get(id).map(|n| n.to_string()).unwrap_or_else(|| fallback(id));
                        let pair_name = |r: &crate::ninja::MarketRow| r.pair.as_deref().map(|p| by_id.get(p).map_or(p.to_string(), |n| n.to_string()));
                        for e in crate::watchlist::load().layout(&name) {
                            match e {
                                crate::watchlist::Entry::Item(id) => {
                                    if let Some(r) = shown.get(id.as_str()) {
                                        list.append(&market_row(r, unit, pair_name(r).as_deref(), true, Some(again.clone())));
                                    }
                                }
                                crate::watchlist::Entry::Folder { name: folder, items } => {
                                    let cards: Vec<gtk4::Box> = items
                                        .iter()
                                        .filter_map(|id| shown.get(id.as_str()))
                                        .map(|r| market_row(r, unit, pair_name(r).as_deref(), true, Some(again.clone())))
                                        .collect();
                                    if cards.is_empty() {
                                        continue;
                                    }
                                    let first_id = items.iter().find(|id| shown.contains_key(id.as_str())).cloned().unwrap_or_default();
                                    list.append(&watch_folder_card(&folder, &first_id, cards, &ui));
                                }
                            }
                        }
                    }
                    _ if first.is_empty() => list.append(&market_note("Nothing matches.")),
                    _ => add(None, &first),
                }
        })
    };
    *me.borrow_mut() = Some(render.clone());
    MARKET_REDRAW.with(|m| *m.borrow_mut() = Some(render.clone()));
    render();

    for (i, b) in tab_btns.iter().enumerate() {
        let (ui, render, still, pages, cur, scrolls) = (ui.clone(), render.clone(), tabs.still.clone(), pages.clone(), cur.clone(), scrolls.clone());
        b.connect_toggled(move |b| {
            if b.is_active() {
                let v = crate::market::View::ALL[i];
                let was = crate::market::View::ALL.iter().position(|x| *x == ui.borrow().view).unwrap_or(0);
                ui.borrow_mut().view = v;
                if crate::config::load().remember_market_view {
                    crate::ui_state::update(|st| st.market_view = Some(v.word().to_string()));
                }
                // Slide the new view in from the side its tab is on; drawn
                // in place when the tab was chosen for the user (opening).
                let slide = !still.get() && pages.is_mapped() && was != i;
                if slide {
                    cur.set(1 - cur.get());
                    scrolls[cur.get()].vadjustment().set_value(0.0);
                }
                render();
                if slide {
                    slide_view_to(&pages, scrolls[cur.get()].upcast_ref(), i > was);
                }
            }
        });
    }
    {
        let (ui, render) = (ui.clone(), render.clone());
        group_dd.connect_selected_notify(move |d| {
            let i = d.selected() as usize;
            let pick = if i == 0 { None } else { ui.borrow().groups.get(i - 1).cloned() };
            if ui.borrow().group != pick {
                if crate::config::load().remember_market_view {
                    let g = pick.clone();
                    crate::ui_state::update(|st| st.market_group = g);
                }
                ui.borrow_mut().group = pick;
                render();
            }
        });
    }
    {
        let (ui, render) = (ui.clone(), render.clone());
        search.connect_search_changed(move |e| {
            ui.borrow_mut().search = e.text().to_string();
            render();
        });
    }

    // Fresh numbers arrived: drawn into the hidden copy at the same scroll
    // spot, then faded over the old one (2026-12-27: "animate the
    // updates of the text, bars and numbers with a quick fade transition so
    // it isn't a jump"). A crossfade leaves what didn't change exactly as
    // it was; only changed numbers, words and bars fade.
    let fade_in: Rc<dyn Fn()> = {
        let (render, pages, cur, scrolls) = (render.clone(), pages.clone(), cur.clone(), scrolls.clone());
        Rc::new(move || {
            if !pages.is_mapped() {
                render(); // not on screen: nothing to fade
                return;
            }
            let keep = scrolls[cur.get()].vadjustment().value();
            cur.set(1 - cur.get());
            let adj = scrolls[cur.get()].vadjustment();
            render();
            adj.set_value(keep);
            // The copy learns its height when it is first laid out (in the
            // fade's first frame, before it's drawn): the spot again then.
            let once: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
            let o = once.clone();
            let id = adj.connect_changed(move |a| {
                a.set_value(keep);
                if let Some(id) = o.borrow_mut().take() {
                    a.disconnect(id);
                }
            });
            *once.borrow_mut() = Some(id);
            fade_view_to(&pages, scrolls[cur.get()].upcast_ref());
        })
    };

    // Fetch afresh: `force` = the refresh button (still at most once a
    // minute); otherwise only when the numbers are stale (older than the
    // currency-price refresh time, or for another league). One at a time.
    let busy = Rc::new(Cell::new(false));
    let fetch: Rc<dyn Fn(bool)> = {
        let (render, age, refresh_btn) = (render.clone(), age.clone(), refresh_btn.clone());
        let fade_in = fade_in.clone();
        Rc::new(move |force: bool| {
            if busy.get() {
                return;
            }
            let recent = crate::ninja::market_snapshot().and_then(|m| m.when.elapsed().ok()).is_some_and(|a| a < MARKET_MIN_REFRESH);
            let go = if force { !recent || crate::market::is_stale_league() } else { crate::market::is_stale() };
            if !go {
                if force {
                    age.set_text("just updated — try again in a minute");
                    let (render, age) = (render.clone(), age.clone());
                    glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                        if age.text().starts_with("just updated") {
                            render();
                        }
                    });
                }
                return;
            }
            busy.set(true);
            if failed.replace(false) {
                render(); // "Loading…" again while it retries
            }
            refresh_btn.set_sensitive(false);
            age.set_text("updating…");
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::market::refresh_now().map_err(|e| format!("{e:#}")));
            });
            let (render, age, busy, refresh_btn, failed) = (render.clone(), age.clone(), busy.clone(), refresh_btn.clone(), failed.clone());
            let fade_in = fade_in.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(250), move || match rx.try_recv() {
                Ok(res) => {
                    busy.set(false);
                    failed.set(res.is_err());
                    refresh_btn.set_sensitive(true);
                    if res.is_ok() {
                        fade_in();
                    } else {
                        render();
                    }
                    if let Err(e) = res {
                        eprintln!("[market] poe.ninja refresh failed: {e}");
                        // With nothing saved, the list itself says so.
                        if crate::ninja::market_snapshot().is_some() {
                            age.set_text("couldn't reach poe.ninja — showing the last numbers");
                        }
                    }
                    glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(_) => {
                    busy.set(false);
                    refresh_btn.set_sensitive(true);
                    glib::ControlFlow::Break
                }
            });
        })
    };
    {
        let fetch = fetch.clone();
        refresh_btn.connect_clicked(move |_| fetch(true));
    }
    // While the drawer is on screen: look every few seconds whether the
    // numbers went stale (time, or a league switch) and fetch if so; the
    // "updated N min ago" words stay current too.
    {
        let (fetch, render, weak) = (fetch.clone(), render.clone(), side.downgrade());
        let mut ticks = 0u32;
        glib::timeout_add_local(std::time::Duration::from_secs(5), move || {
            let Some(side) = weak.upgrade() else { return glib::ControlFlow::Break };
            if side.is_mapped() {
                fetch(false);
                ticks += 1;
                if ticks % 12 == 0 {
                    render(); // once a minute: the age words
                }
            }
            glib::ControlFlow::Continue
        });
    }
    // Opening, in two halves (2026-12-27: opening was a touch
    // less smooth than History; measured: the list was rebuilt before the
    // slide, 32-40 ms, so its first frame came late). `open`, as the slide
    // starts: only the starting tab, so the right view slides in. `opened`,
    // once the slide has ended: the list redrawn and faded over the old
    // one (invisible when nothing changed), fresh numbers if stale.
    let open: Rc<dyn Fn()> = {
        let (tabs, still) = (tab_btns.clone(), tabs.still.clone());
        Rc::new(move || {
            // Start on a fixed tab: every opening lands there (no glide or
            // slide: the drawer is only just opening).
            if let Some(v) = crate::config::load().market_start.as_deref().and_then(crate::market::View::from_word) {
                if let Some(i) = crate::market::View::ALL.iter().position(|x| *x == v) {
                    still.set(true);
                    tabs[i].set_active(true);
                    still.set(false);
                }
            }
        })
    };
    let opened: Rc<dyn Fn()> = {
        let (fade_in, fetch, failed) = (fade_in.clone(), fetch.clone(), failed_seen.clone());
        Rc::new(move || {
            // Redrawn only if something it shows has changed since; a
            // redraw costs a frame or two even when it looks the same.
            if *drawn.borrow() != market_drawn_from(failed.get()) {
                fade_in();
            }
            fetch(false);
        })
    };

    // One item (a Market alert's click, 2026-11-22): the All tab
    // (shows it even if it was unstarred since; its ★ says whether it's
    // watched), all groups, searched to the item's name.
    let focus: Rc<dyn Fn(&str)> = {
        let (tabs, search, group_dd) = (tab_btns.clone(), search.clone(), group_dd.clone());
        Rc::new(move |name: &str| {
            if let Some(i) = crate::market::View::ALL.iter().position(|x| *x == crate::market::View::All) {
                tabs[i].set_active(true);
            }
            group_dd.set_selected(0);
            search.set_text(name);
        })
    };

    let wrap = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    wrap.set_widget_name("market-wrap");
    wrap.set_size_request(MARKET_W, -1);
    wrap.append(&side);
    (wrap, open, opened, focus)
}

/// What the Market list shows that can change while it's shut: the
/// numbers (and their league and age words), the stars, a failed fetch.
/// The view, group, search and settings redraw it themselves.
fn market_drawn_from(failed: bool) -> String {
    let snap = crate::ninja::market_snapshot();
    format!(
        "{:?}|{:?}|{:?}|{failed}",
        snap.as_ref().map(|m| (m.when, m.league.clone())),
        snap.as_ref().map(|m| crate::market::age_words(m.when)),
        crate::market::load_watch(),
    )
}

/// A Settings section's name in the list. Updates carries the same gold
/// "!" as the cog while a newer version is out (2026-12-26).
fn section_label(l: &Label, name: &str) {
    match (name == UPDATES_SECTION).then(crate::app_update::available).flatten() {
        Some(v) => {
            l.set_markup(&updates_with_mark(name, &crate::theme::hex("gold")));
            l.set_tooltip_text(Some(&format!("Exiled Overlay {v} is available")));
        }
        None => {
            l.set_text(name);
            l.set_tooltip_text(None);
        }
    }
}

/// The Settings section the update notice opens.
const UPDATES_SECTION: &str = "Updates";

/// "Updates !" with the mark in the given colour (markup). Pure, for tests.
fn updates_with_mark(name: &str, colour: &str) -> String {
    format!("{} <span foreground=\"{colour}\"><b>!</b></span>", glib::markup_escape_text(name))
}

/// The "!" beside the cog: only while a newer version is out.
fn show_update_mark(b: &Button) {
    let v = crate::app_update::available();
    b.set_visible(v.is_some());
    b.set_tooltip_text(v.map(|v| format!("Exiled Overlay {v} is available")).as_deref());
}

/// The Market has nothing saved and the fetch failed.
const MARKET_UNREACHABLE: &str = "Couldn't load prices from poe.ninja.\nIt could be your connection or their site. Try the refresh button in a minute.";

/// poe.ninja answered, with nothing in it: the possible reasons, no claim.
fn market_empty_words(league: &str) -> String {
    format!("No prices to show for {league} right now.\npoe.ninja may not have any yet, or may be having trouble. Check back later.")
}

fn market_note(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l.add_css_class("dim");
    l.set_margin_top(8);
    l
}

/// A Watchlist folder (2026-11-22), drawn like a History folder:
/// the first item's picture, the folder's name and how many items, and the
/// arrow. Click to open it and see its items' cards. Stays open while the
/// overlay runs.
fn watch_folder_card(folder: &str, first_id: &str, cards: Vec<gtk4::Box>, ui: &Rc<RefCell<MarketUi>>) -> gtk4::Box {
    let icon = gtk4::Image::new();
    icon.set_pixel_size(32);
    match crate::icons::currency_icon(first_id) {
        Some((path, _)) => icon.set_from_file(Some(&path)),
        None => {
            icon.set_icon_name(Some("folder-symbolic"));
            icon.add_css_class("history-arrow");
        }
    }
    icon.set_size_request(32, 32);
    icon.set_valign(gtk4::Align::Center);
    let name = Label::new(None);
    name.set_use_markup(true);
    name.set_xalign(0.0);
    name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    name.set_max_width_chars(1);
    name.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(folder)));
    let n = cards.len();
    let small = Label::new(None);
    small.set_xalign(0.0);
    small.set_markup(&format!("<span size=\"smaller\">{n} item{}</span>", if n == 1 { "" } else { "s" }));
    small.add_css_class("dim");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk4::Align::Center);
    text.append(&name);
    text.append(&small);
    let arrow = gtk4::Image::from_icon_name("pan-down-symbolic");
    arrow.add_css_class("history-arrow");
    arrow.set_valign(gtk4::Align::Center);
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    head.append(&icon);
    head.append(&text);
    head.append(&arrow);
    head.set_cursor_from_name(Some("pointer"));

    let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    inner.add_css_class("history-details");
    for c in cards {
        inner.append(&c);
    }
    let rev = gtk4::Revealer::new();
    rev.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    rev.set_transition_duration(SLIDE_MS as u32);
    rev.set_child(Some(&inner));
    if ui.borrow().open_folders.contains(folder) {
        rev.set_reveal_child(true);
        arrow.set_icon_name(Some("pan-up-symbolic"));
    }
    {
        let (r, a, key, ui) = (rev.clone(), arrow.clone(), folder.to_string(), ui.clone());
        let click = gtk4::GestureClick::new();
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            let now_open = !r.reveals_child();
            if now_open {
                ui.borrow_mut().open_folders.insert(key.clone());
            } else {
                ui.borrow_mut().open_folders.remove(&key);
            }
            r.set_reveal_child(now_open);
            a.set_icon_name(Some(if now_open { "pan-up-symbolic" } else { "pan-down-symbolic" }));
        });
        head.add_controller(click);
    }
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("history-card");
    card.append(&head);
    card.append(&rev);
    card
}

/// Market rows waiting for a picture, by item.
type Waiting = std::collections::HashMap<String, Vec<glib::WeakRef<gtk4::Image>>>;
thread_local! {
    static WAITING: RefCell<Waiting> = RefCell::default();
}
/// A picture that couldn't be fetched is tried again after this long.
const PICTURE_RETRY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Fetch a listed item's missing picture in the background (one download
/// at a time, each once) and put it in its row when it arrives, without
/// redrawing the list. No picture to be had: a plain "no image" mark.
fn fetch_picture(id: &str, icon: &gtk4::Image) {
    use std::sync::{mpsc, Mutex, OnceLock};
    static JOBS: OnceLock<Mutex<mpsc::Sender<String>>> = OnceLock::new();
    static DONE: Mutex<Vec<(String, Option<std::path::PathBuf>)>> = Mutex::new(Vec::new());
    static FAILED: Mutex<Vec<(String, std::time::Instant)>> = Mutex::new(Vec::new());
    let no_picture = |i: &gtk4::Image| {
        i.set_icon_name(Some("image-missing-symbolic"));
        i.set_opacity(0.35);
    };
    if FAILED.lock().is_ok_and(|f| f.iter().any(|(x, t)| x == id && t.elapsed() < PICTURE_RETRY)) {
        return no_picture(icon);
    }
    let (first, asked) = WAITING.with_borrow_mut(|w| {
        let first = w.is_empty();
        let rows = w.entry(id.to_string()).or_default();
        rows.push(icon.downgrade());
        (first, rows.len() > 1)
    });
    if !asked {
        let jobs = JOBS.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<String>();
            std::thread::spawn(move || {
                for id in rx {
                    let got = crate::icons::fetch_by_id(&id);
                    if let Err(e) = &got {
                        eprintln!("[icons] no picture for {id}: {e:#}");
                    }
                    DONE.lock().unwrap().push((id, got.ok()));
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            });
            Mutex::new(tx)
        });
        let _ = jobs.lock().unwrap().send(id.to_string());
    }
    if !first {
        return; // already being looked after
    }
    glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
        for (id, path) in std::mem::take(&mut *DONE.lock().unwrap()) {
            if path.is_none() {
                let mut f = FAILED.lock().unwrap();
                f.retain(|(x, _)| *x != id);
                f.push((id.clone(), std::time::Instant::now()));
            }
            for i in WAITING.with_borrow_mut(|w| w.remove(&id)).unwrap_or_default().iter().filter_map(|w| w.upgrade()) {
                match &path {
                    Some(p) => i.set_from_file(Some(p)),
                    None => no_picture(&i),
                }
            }
        }
        if WAITING.with_borrow(|w| w.is_empty()) { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
    });
}

/// One market line, as a History card (2026-11-20): picture,
/// name with value traded under it, 7-day graph, change over price, the ★
/// that pins it to the Watchlist, and History's arrow. Click the card for
/// the trading details in History's inset panel; click again to fold.
/// `on_unpin` redraws the Watchlist when an item is taken off it there.
fn market_row(r: &crate::ninja::MarketRow, unit: crate::market::PriceUnit, pair_name: Option<&str>, watched: bool, on_unpin: Option<Rc<dyn Fn()>>) -> gtk4::Box {
    let icon = gtk4::Image::new();
    icon.set_pixel_size(32);
    match crate::icons::currency_icon(&r.id) {
        Some((path, _)) => icon.set_from_file(Some(&path)),
        None => fetch_picture(&r.id, &icon), // blank until it arrives
    }
    icon.set_size_request(32, 32);
    icon.set_valign(gtk4::Align::Center);

    let name = Label::new(None);
    name.set_use_markup(true);
    name.set_xalign(0.0);
    name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    name.set_max_width_chars(1);
    // Uncut gems: the level goes on the second line, where it can't be
    // cut off (2026-12-19).
    let (short, level) = crate::market::split_level(&r.name);
    name.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(short)));
    let volume = crate::market::volume_words(r.volume);
    let under = match level {
        Some(l) => format!("{l} · {volume}"),
        None => volume,
    };
    let small = Label::new(None);
    small.set_xalign(0.0);
    small.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    small.set_max_width_chars(1);
    small.set_markup(&format!("<span size=\"smaller\">{}</span>", glib::markup_escape_text(&under)));
    small.add_css_class("dim");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk4::Align::Center);
    let (name_clip, name_hover) = sliding_name(&name);
    text.append(&name_clip);
    text.append(&small);

    // Change over price, right-aligned, like History's price-then-time.
    let price = Label::new(Some(&crate::market::price_words(r, unit)));
    price.set_xalign(1.0);
    price.add_css_class("mk-price");
    let change = Label::new(None);
    change.set_xalign(1.0);
    if let Some(c) = r.change_7d {
        change.set_markup(&format!("<span size=\"smaller\">{}</span>", crate::market::change_words(c)));
        change.add_css_class(if c >= 0.0 { "mk-up" } else { "mk-down" });
    }
    let nums = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    nums.set_valign(gtk4::Align::Center);
    nums.set_size_request(64, -1);
    nums.append(&price);
    nums.append(&change);

    let star = gtk4::ToggleButton::with_label(if watched { "★" } else { "☆" });
    star.set_active(watched);
    star.add_css_class("mk-star");
    star.set_valign(gtk4::Align::Center);
    star.set_tooltip_text(Some("Watch this item"));
    {
        let id = r.id.clone();
        star.connect_toggled(move |b| {
            b.set_label(if b.is_active() { "★" } else { "☆" });
            crate::market::set_watched(&id, b.is_active());
            if !b.is_active() {
                if let Some(f) = &on_unpin {
                    f();
                }
            }
        });
    }

    let arrow = gtk4::Image::from_icon_name("pan-down-symbolic");
    arrow.add_css_class("history-arrow");
    arrow.set_valign(gtk4::Align::Center);

    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    head.append(&icon);
    head.append(&text);
    head.append(&sparkline(&r.spark, r.change_7d.unwrap_or(0.0)));
    head.append(&nums);
    head.append(&star);
    head.append(&arrow);
    head.add_controller(name_hover); // hovering the row slides a long name

    // The details, in History's inset panel.
    let details = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    details.add_css_class("history-details");
    let heading = |t: &str| {
        let h = Label::new(Some(t));
        h.add_css_class("group-head");
        h.set_xalign(0.0);
        details.append(&h);
    };
    let line = |t: &str| details.append(&small_label(t));
    // Icon, then amount, then name — the overlay's way everywhere
    // (2026-11-20). One row of chips with "=" between.
    let chips_row = |parts: Vec<gtk4::Box>, joiner: &str| {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        for (i, c) in parts.into_iter().enumerate() {
            if i > 0 {
                let j = Label::new(None);
                j.set_markup(&format!("<span foreground=\"{fg}\">{joiner}</span>", fg = crate::theme::hex("text-dim")));
                row.append(&j);
            }
            row.append(&c);
        }
        details.append(&row);
    };
    match (pair_name, r.pair.as_deref(), crate::market::pair_amounts(r)) {
        (Some(pn), Some(pair_id), Some((buys, costs))) => {
            heading(&format!("Mostly traded for {pn}"));
            chips_row(vec![market_chip("1", pair_id, pn), market_chip(&buys, &r.id, &r.name)], "=");
            chips_row(vec![market_chip("1", &r.id, &r.name), market_chip(&costs, pair_id, pn)], "=");
        }
        _ => line("poe.ninja gives no main trading pair for this one."),
    }
    heading("Price");
    let parts = crate::market::price_parts(r).into_iter().map(|(a, c)| inline_named_chip(&a, c, 16, false)).collect();
    chips_row(parts, "·");
    let sep = gtk4::Separator::new(gtk4::Orientation::Horizontal);
    sep.set_margin_top(4);
    sep.set_margin_bottom(2);
    details.append(&sep);
    line(&format!(
        "{} over 7 days · {} · {}",
        r.change_7d.map(crate::market::change_words).unwrap_or_else(|| "no change data".into()),
        crate::market::volume_words(r.volume),
        crate::market::group_words(&r.group),
    ));

    let fold = gtk4::Revealer::new();
    fold.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    fold.set_transition_duration(SLIDE_MS as u32);
    fold.set_child(Some(&details));
    // Off while folded, so a folded card takes no extra height.
    fold.set_visible(false);
    {
        let f = fold.clone();
        fold.connect_child_revealed_notify(move |_| {
            if !f.reveals_child() {
                f.set_visible(false);
            }
        });
    }

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("history-card");
    card.append(&head);
    card.append(&fold);
    card.set_cursor_from_name(Some("pointer"));
    slow_hint(&arrow, "Click for trading details");
    {
        let (f, a) = (fold.clone(), arrow.clone());
        let click = gtk4::GestureClick::new();
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            let open = !f.reveals_child();
            if open {
                f.set_visible(true);
            }
            f.set_reveal_child(open);
            a.set_icon_name(Some(if open { "pan-up-symbolic" } else { "pan-down-symbolic" }));
        });
        // On the whole card: a click on the open details folds them too
        // (2026-11-20). The ★ keeps its own click.
        card.add_controller(click);
    }
    card
}

/// Seconds a hovered row waits before its name starts to slide, and how
/// fast it slides (pixels a second).
const NAME_SLIDE_WAIT: f64 = 0.35;
const NAME_SLIDE_PX_S: f64 = 60.0;

/// A Market name too long for its row slides left while the row is
/// hovered, so its end can be read; at rest it ends in "…" as before
/// (2026-12-19). Returns the clipping strip that holds the name
/// and the hover watcher to put on the row.
fn sliding_name(name: &Label) -> (ScrolledWindow, gtk4::EventControllerMotion) {
    let clip = ScrolledWindow::new();
    // Scrollable sideways by the slide only: no bar, and it never takes
    // the mouse, so wheel scrolling and clicks still reach the list.
    clip.set_policy(gtk4::PolicyType::External, gtk4::PolicyType::Never);
    clip.set_can_target(false);
    clip.set_hexpand(true);
    clip.set_child(Some(name));
    let adj = clip.hadjustment();
    let anim: Rc<RefCell<Option<gtk4::TickCallbackId>>> = Rc::new(RefCell::new(None));
    let motion = gtk4::EventControllerMotion::new();
    {
        let (name, clip, adj, anim) = (name.clone(), clip.clone(), adj.clone(), anim.clone());
        motion.connect_enter(move |_, _, _| {
            name.set_ellipsize(gtk4::pango::EllipsizeMode::None);
            let started = Cell::new(None::<i64>);
            let (adj, running) = (adj.clone(), anim.clone());
            if let Some(old) = anim.take() {
                old.remove();
            }
            let id = clip.add_tick_callback(move |_, clock| {
                let now = clock.frame_time();
                let t0 = *started.get().get_or_insert(now);
                started.set(Some(t0));
                let secs = (now - t0) as f64 / 1_000_000.0 - NAME_SLIDE_WAIT;
                let room = (adj.upper() - adj.page_size()).max(0.0);
                adj.set_value((secs * NAME_SLIDE_PX_S).clamp(0.0, room));
                // Done at the end of the name, or at once if it fits.
                if (room > 0.0 && adj.value() >= room) || (room <= 0.0 && secs > 0.5) {
                    running.borrow_mut().take(); // finished: nothing to stop later
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
            *anim.borrow_mut() = Some(id);
        });
    }
    {
        let name = name.clone();
        motion.connect_leave(move |_| {
            if let Some(id) = anim.take() {
                id.remove(); // still sliding: stop it
            }
            adj.set_value(0.0);
            name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        });
    }
    (clip, motion)
}

/// Icon, amount, then the short name ("[icon] 113 (alchemy)"), like
/// History's price chips. Without a saved picture: "113 Orb of Alchemy".
fn market_chip(amount: &str, id: &str, name: &str) -> gtk4::Box {
    if crate::icons::currency_icon(id).is_some() {
        return inline_named_chip(amount, id, 16, false);
    }
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    let l = Label::new(Some(&format!("{amount} {name}")));
    l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    b.append(&l);
    b
}

/// The resize grip's grab square: invisible, 18 px, in the window's
/// bottom-right corner, so it never overlaps the Open on Trade button.
/// What it looks like is drawn by `corner_grip_drawing`, laid on top.
fn corner_grip() -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    // 18 px from the window's edge, frame included: up to, never over,
    // the Open on Trade button.
    b.set_size_request(18, 18);
    b.set_halign(gtk4::Align::End);
    b.set_valign(gtk4::Align::End);
    b
}

/// The resize grip's look (2026-11-20, option C2): two soft-lilac
/// curves in the window's bottom-right corner, parallel to the frame's
/// rounded corner, the inner one shorter. Clicks pass through it to the
/// grab square (or the button) underneath.
fn corner_grip_drawing() -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_width(28);
    area.set_content_height(28);
    area.set_halign(gtk4::Align::End);
    area.set_valign(gtk4::Align::End);
    area.set_can_target(false);
    area.set_draw_func(|_, cr, w, h| {
        let (w, h) = (w as f64, h as f64);
        let (gr, gg, gb) = crate::theme::rgb_f("grip");
        cr.set_source_rgba(gr, gg, gb, 0.75);
        cr.set_line_width(3.25);
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        cr.set_line_join(gtk4::cairo::LineJoin::Round);
        // Option C2 (2026-11-20, after five rounds of drawn
        // options): two curves sharing the frame corner's own centre (12 px
        // in from the window's edges, frame included), so they run exactly
        // parallel to it; the inner one shorter, tucked into the middle.
        // Bigger and brighter (option A of the "bigger C2" batch: it was
        // hard to see).
        let (cx, cy) = (w - 12.0, h - 12.0);
        cr.set_source_rgba(gr, gg, gb, 0.9);
        cr.set_line_width(3.25);
        cr.arc(cx, cy, 6.5, 0.0, std::f64::consts::FRAC_PI_2);
        let _ = cr.stroke();
        cr.arc(cx, cy, 3.0, 15f64.to_radians(), 75f64.to_radians());
        let _ = cr.stroke();
    });
    area
}

/// The Market button's icon (2026-11-20, option C): the weight
/// of solid rising bars with the movement of a trend line running up over
/// their tops. Drawn in the widget's own text colour so it matches the
/// theme's icons (dim at rest, bright on hover, like History's); the bars
/// a little fainter so the line reads on top.
fn trend_icon() -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_width(16);
    area.set_content_height(16);
    // Exactly 16×16, never stretched by the button (2026-11-20: a taller area pulled the last stroke up and squashed
    // the bars). The drawing is also centred in a 16-unit square, so
    // whatever room it gets, it matches the approved preview.
    area.set_halign(gtk4::Align::Center);
    area.set_valign(gtk4::Align::Center);
    area.set_draw_func(|a, cr, w, h| {
        let c = a.color();
        let (r, g, b, al) = (c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64);
        let side = (w.min(h) as f64).max(1.0);
        cr.translate((w as f64 - side) / 2.0, (h as f64 - side) / 2.0);
        cr.scale(side / 16.0, side / 16.0);
        let bottom = 15.0;
        // Bars: (left x, top y), 3 px wide, rounded tops.
        let bars = [(1.5, bottom - 4.5), (6.5, bottom - 7.0), (11.5, bottom - 9.5)];
        cr.set_source_rgba(r, g, b, al * 0.6);
        for (x, top) in bars {
            let (w, rad) = (3.0, 1.0);
            cr.new_sub_path();
            cr.arc(x + w - rad, top + rad, rad, -std::f64::consts::FRAC_PI_2, 0.0);
            cr.line_to(x + w, bottom);
            cr.line_to(x, bottom);
            cr.arc(x + rad, top + rad, rad, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2);
            cr.close_path();
        }
        let _ = cr.fill();
        // The trend line, rising above the bars, with a dip for movement.
        cr.set_source_rgba(r, g, b, al);
        // Shorter and thicker (2026-11-20).
        cr.set_line_width(2.8);
        cr.set_line_join(gtk4::cairo::LineJoin::Round);
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        // More up-and-down, less straight up: a zigzag that still ends
        // higher than it starts (2026-11-20).
        // Rising strokes shortened, line thicker (2026-11-20).
        // The chosen shape, from four drawn options
        // (2026-11-20): up, a dip, then one long climb to the top corner.
        cr.move_to(2.5, bottom - 6.5);
        cr.line_to(4.75, bottom - 10.0);
        cr.line_to(7.5, bottom - 7.5);
        cr.line_to(10.0, bottom - 10.0);
        cr.line_to(13.5, 1.5);
        let _ = cr.stroke();
    });
    area
}

/// A small 7-day line graph: green when up over the week, red when down.
fn sparkline(points: &[Option<f64>], change: f64) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_width(52);
    area.set_content_height(22);
    area.set_valign(gtk4::Align::Center);
    let pts: Vec<f64> = points.iter().flatten().copied().collect();
    let up = change >= 0.0;
    area.set_draw_func(move |_, cr, w, h| {
        if pts.len() < 2 {
            return;
        }
        let (lo, hi) = pts.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        let span = (hi - lo).max(1e-9);
        let (w, h) = (w as f64, h as f64);
        let step = w / (pts.len() - 1) as f64;
        for (i, v) in pts.iter().enumerate() {
            let (x, y) = (i as f64 * step, h - 2.0 - (v - lo) / span * (h - 4.0));
            if i == 0 {
                cr.move_to(x, y);
            } else {
                cr.line_to(x, y);
            }
        }
        if up {
            let (r, g, b) = crate::theme::rgb_f("up");
            cr.set_source_rgb(r, g, b);
        } else {
            let (r, g, b) = crate::theme::rgb_f("down");
            cr.set_source_rgb(r, g, b);
        }
        cr.set_line_width(1.5);
        let _ = cr.stroke();
    });
    area
}

// ------------------------------------------------------------- helpers --

/// First press on an UNSET bound seeds from the rolled value
/// ("+" starts at the roll itself, "−" starts a step below it), then
/// subsequent presses move by the row's step granularity.
fn bump(row: &mut ModRow, min_side: bool, up: bool) {
    let step = row.step();
    let seed = row.value.unwrap_or(1.0);
    let cur = if min_side { row.min_filter } else { row.max_filter };
    let next = match (cur, up) {
        (Some(v), true) => v + step,
        (Some(v), false) => v - step,
        (None, true) => seed,
        (None, false) => seed - step,
    };
    if min_side {
        row.min_filter = Some(next);
    } else {
        row.max_filter = Some(next);
    }
}

fn bound_of(row: &ModRow, min_side: bool) -> Option<f64> {
    if min_side { row.min_filter } else { row.max_filter }
}

/// The plain-English note when some lines can't be searched (2026-11-18: easier to understand than "unmapped — partial pricing").
pub fn unsearchable_note(n: usize) -> String {
    if n == 1 {
        "1 line can't be searched on the trade site, so the price leaves it out.".to_string()
    } else {
        format!("{n} lines can't be searched on the trade site, so the price leaves them out.")
    }
}

/// How bright an unticked line's text is (ticked = 1.0).
const UNTICKED_OPACITY: f64 = 0.6;

/// Which heading a row sits under (facelift step 4).
pub fn row_group(r: &ModRow) -> &'static str {
    r.group()
}

/// How long a tab's card glides and a view slides (controls restyle).
pub(crate) const MOTION_MS: u32 = 200;

/// The desktop's "animations" setting (off = everything jumps).
fn animations_on() -> bool {
    gtk4::Settings::default().is_none_or(|s| s.is_gtk_enable_animations())
}

/// Tabs (controls restyle, option A, 2026-12-21): a dark groove
/// with the chosen tab as a raised card that glides to the tab pressed
/// ("animate a moving style"). `still`: while on, a change jumps instead
/// (a tab picked for the user, e.g. on opening).
pub(crate) struct Tabs {
    pub bar: gtk4::Box,
    pub buttons: Vec<gtk4::ToggleButton>,
    pub still: Rc<Cell<bool>>,
}

/// A row of `labels` as tabs, the first chosen. Equal widths; the card is
/// laid under the labels and placed by hand, so it can sit between two.
fn glide_tabs(labels: &[&str]) -> Tabs {
    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    bar.add_css_class("tabs");
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    row.set_homogeneous(true);
    let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    card.add_css_class("tab-card");
    card.set_can_target(false);
    // Card first, labels over it; the labels give the bar its size.
    let ov = gtk4::Overlay::new();
    ov.set_hexpand(true);
    ov.set_child(Some(&gtk4::Box::new(gtk4::Orientation::Horizontal, 0)));
    ov.add_overlay(&card);
    ov.add_overlay(&row);
    ov.set_measure_overlay(&row, true);
    bar.append(&ov);
    let n = labels.len().max(1) as f64;
    // Where the card is, in tabs (1.5 = halfway between the 2nd and 3rd).
    let pos = Rc::new(Cell::new(0.0f64));
    {
        let (pos, card) = (pos.clone(), card.clone());
        ov.connect_get_child_position(move |ov, w| {
            if w != card.upcast_ref::<gtk4::Widget>() {
                return None;
            }
            let slot = ov.width() as f64 / n;
            let x = (pos.get() * slot).round() as i32;
            let right = ((pos.get() + 1.0) * slot).round() as i32;
            Some(gdk::Rectangle::new(x, 0, (right - x).max(1), ov.height()))
        });
    }
    let mut buttons: Vec<gtk4::ToggleButton> = vec![];
    for l in labels {
        let b = gtk4::ToggleButton::with_label(l);
        if let Some(first) = buttons.first() {
            b.set_group(Some(first));
        }
        row.append(&b);
        buttons.push(b);
    }
    if let Some(b) = buttons.first() {
        b.set_active(true);
    }
    let still = Rc::new(Cell::new(false));
    let glide = Glide::new(&ov);
    *glide.pos.borrow_mut() = pos;
    for (i, b) in buttons.iter().enumerate() {
        let (still, glide) = (still.clone(), glide.clone());
        b.connect_toggled(move |b| {
            if b.is_active() {
                glide.to(i as f64, !still.get());
            }
        });
    }
    Tabs { bar, buttons, still }
}

/// A marker (a tab's card, the chosen Settings section) that glides from
/// where it is to a new spot: `pos` is read by whoever places it, and the
/// `host` is re-laid out each frame of the glide.
#[derive(Clone)]
struct Glide {
    host: gtk4::Widget,
    pos: Rc<RefCell<Rc<Cell<f64>>>>,
    running: Rc<RefCell<Option<gtk4::TickCallbackId>>>,
}

impl Glide {
    fn new(host: &impl IsA<gtk4::Widget>) -> Self {
        Glide { host: host.clone().upcast(), pos: Rc::new(RefCell::new(Rc::new(Cell::new(0.0)))), running: Rc::default() }
    }

    /// Move to `target`, gliding when `smooth` (and the host is on screen
    /// and the desktop allows animations), else jumping.
    fn to(&self, target: f64, smooth: bool) {
        let pos = self.pos.borrow().clone();
        if let Some(id) = self.running.borrow_mut().take() {
            id.remove();
        }
        if !smooth || !self.host.is_mapped() || !animations_on() || (pos.get() - target).abs() < 0.001 {
            pos.set(target);
            self.host.queue_allocate();
            return;
        }
        // From wherever it is now (a quick second press carries on from
        // mid-glide), easing out.
        let from = pos.get();
        let start = Cell::new(None::<i64>);
        let running = self.running.clone();
        let id = self.host.add_tick_callback(move |host, clock| {
            let now = clock.frame_time();
            let t0 = start.get().unwrap_or(now);
            start.set(Some(t0));
            let t = ((now - t0) as f64 / (MOTION_MS as f64 * 1000.0)).min(1.0);
            pos.set(from + (target - from) * (1.0 - (1.0 - t).powi(3)));
            host.queue_allocate();
            if t >= 1.0 {
                running.borrow_mut().take();
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        *self.running.borrow_mut() = Some(id);
    }
}

thread_local! {
    /// On while Settings changes section for the user (opening, a rebuild,
    /// a jump to a section): the page and the marker jump, not slide.
    static SETTINGS_STILL: Cell<bool> = const { Cell::new(false) };
}

/// Run `f` with Settings' section changes jumping instead of sliding.
fn settings_still(f: impl FnOnce()) {
    let was = SETTINGS_STILL.with(|s| s.replace(true));
    f();
    SETTINGS_STILL.with(|s| s.set(was));
}

/// Pages that slide sideways when changed (controls restyle). Each page is
/// as big as the biggest, so the window never changes size mid-slide.
fn view_slider(pages: &[&gtk4::Widget]) -> gtk4::Stack {
    let stack = gtk4::Stack::new();
    stack.set_hhomogeneous(true);
    stack.set_vhomogeneous(true);
    stack.set_interpolate_size(false);
    stack.set_transition_duration(MOTION_MS);
    stack.set_vexpand(true);
    for p in pages {
        stack.add_child(*p);
    }
    stack
}

/// Show `page`, sliding it in from the right (`forward`) or the left.
/// GTK skips the slide by itself when the desktop turns animations off.
fn slide_view_to(stack: &gtk4::Stack, page: &gtk4::Widget, forward: bool) {
    stack.set_transition_duration(MOTION_MS);
    stack.set_transition_type(if forward { gtk4::StackTransitionType::SlideLeft } else { gtk4::StackTransitionType::SlideRight });
    stack.set_visible_child(page);
}

/// Show `page` by fading it in over the one on screen (fresh numbers in
/// the same view). Quicker than a slide: it's an update, not a move.
fn fade_view_to(stack: &gtk4::Stack, page: &gtk4::Widget) {
    stack.set_transition_duration(FADE_MS);
    stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
    stack.set_visible_child(page);
}

/// How long fresh numbers take to fade in.
const FADE_MS: u32 = 160;

/// A − or + stepper: the same small square everywhere.
fn stepper_button(text: &str) -> Button {
    let b = Button::with_label(text);
    b.add_css_class("stepper");
    b.set_valign(gtk4::Align::Center);
    b
}

/// A stepper's value: a fixed-width, centred box, so "—", "18" and "1240"
/// take the same room and the buttons never shift.
fn bound_label() -> Label {
    let l = Label::new(None);
    l.add_css_class("bound");
    l.set_width_chars(5);
    l.set_xalign(0.5);
    l
}

/// The colour of an item's own rolled numbers. Gold for now (2026-11-18); themes (a future build) will choose it.

/// Markup for a mod line with its rolls standing out: the numbers in gold
/// and bold, a roll range like "(65-84)" small and faint.
/// "83(65-84)% increased Physical Damage" → **83**(65-84)% increased …
pub fn highlight_rolls(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '(' && chars[i..].iter().position(|&x| x == ')').is_some_and(|j| {
            j > 1 && chars[i + 1..i + j].iter().all(|x| x.is_ascii_digit() || matches!(x, '-' | '.' | '+'))
        }) {
            let j = i + chars[i..].iter().position(|&x| x == ')').unwrap();
            let range: String = chars[i..=j].iter().collect();
            out.push_str(&format!("<span size=\"smaller\" foreground=\"{fg}\">{range}</span>", fg = crate::theme::hex("text-faint")));
            i = j + 1;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || (chars[i] == '.' && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()))) {
                i += 1;
            }
            let n: String = chars[start..i].iter().collect();
            out.push_str(&format!("<span foreground=\"{}\" weight=\"bold\">{n}</span>", crate::theme::hex("gold")));
        } else {
            out.push_str(&glib::markup_escape_text(&c.to_string()));
            i += 1;
        }
    }
    out
}

fn mod_markup(r: &ModRow) -> String {
    let esc = highlight_rolls(&r.text);
    match (&r.stat_id, r.prop) {
        (Some(_), _) | (None, Some(_)) => esc.to_string(),
        (None, None) => format!("{esc} <span size=\"smaller\" foreground=\"{fg}\">· can't be searched</span>", fg = crate::theme::hex("text-off")),
    }
}

/// One result row: "1.  [icon] 3   ≈ [icon] 0.4   listed 3 h ago   ×2".
/// (The market / b/o tag is gone — 2026-11-18; how long ago the
/// listing went up says more.)
/// No seller name (2026-11-18: we don't care, and no doxxing);
/// ×N still says one seller listed N of these (cheapest shown).
fn comp_row(rank: usize, c: &pitem::CompRow) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let n = Label::new(None);
    n.set_markup(&format!("<b>{rank}.</b>"));
    row.append(&n);
    row.append(&price_chip(&fmt_amount(c.amount), &c.currency, 22, true));
    if let Some(d) = c.divine {
        let (value, unit) = small_value(d, c.exalted);
        // Already listed in that currency: nothing to convert.
        if c.currency != "divine" && c.currency != unit {
            let approx = Label::new(None);
            approx.set_markup(&format!("<span foreground=\"{fg}\">≈</span>", fg = crate::theme::hex("text-dim")));
            row.append(&approx);
            row.append(&price_chip(&value, unit, 18, false));
        }
    }
    if let Some(when) = c.listed_utc {
        let t = Label::new(None);
        t.set_markup(&format!(
            "<span size=\"smaller\" foreground=\"{fg}\">listed {}</span>",
            listed_ago(history::now_utc() - when), fg = crate::theme::hex("text-dim")
        ));
        row.append(&t);
    }
    if c.seller_count > 1 {
        let m = Label::new(None);
        m.set_markup(&format!("<span foreground=\"{fg}\">×{}</span>", c.seller_count, fg = crate::theme::hex("text-faint")));
        m.set_tooltip_text(Some(&format!("One seller lists {} of these; the cheapest is shown", c.seller_count)));
        row.append(&m);
    }
    row
}

thread_local! {
    /// Currency pictures already loaded, so a long History doesn't re-read files.
    static TEXTURES: RefCell<std::collections::HashMap<std::path::PathBuf, gtk4::gdk::Texture>> = RefCell::default();
}

/// A price the overlay's way: the currency's icon, then the amount
/// (2026-11-18: "icon-price"). The currency's name is the
/// tooltip. No cached icon (an unknown currency): the amount and a short
/// word instead, so a price is never lost.
pub fn price_chip(amount: &str, currency: &str, px: i32, bold: bool) -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
    let text = glib::markup_escape_text(amount).to_string();
    let text = if bold { format!("<b>{text}</b>") } else { text };
    let lbl = Label::new(None);
    let texture = crate::icons::currency_icon(currency).and_then(|(path, name)| {
        let t = TEXTURES.with(|m| {
            let mut m = m.borrow_mut();
            if let Some(t) = m.get(&path) {
                return Some(t.clone());
            }
            let t = gtk4::gdk::Texture::from_filename(&path).ok()?;
            m.insert(path, t.clone());
            Some(t)
        })?;
        Some((t, name))
    });
    match texture {
        Some((t, name)) => {
            let img = gtk4::Image::from_paintable(Some(&t));
            img.set_pixel_size(px);
            b.append(&img);
            lbl.set_markup(&text);
            b.set_tooltip_text(Some(&name));
        }
        None => {
            let unit = unit_word(currency);
            lbl.set_markup(&format!("{text} {}", glib::markup_escape_text(unit)));
        }
    }
    b.append(&lbl);
    b
}

/// A price with the currency's name centred under it — "(divine)" — so a
/// new player isn't left guessing what the icon is (2026-11-18;
/// currency panel first, to see how it reads).
fn named_price_chip(amount: &str, currency: &str, px: i32) -> gtk4::Box {
    let col = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let chip = price_chip(amount, currency, px, true);
    chip.set_halign(gtk4::Align::Center);
    col.append(&chip);
    let name = crate::icons::currency_icon(currency).map(|(_, n)| n).unwrap_or_else(|| currency.to_string());
    let lbl = Label::new(None);
    lbl.set_markup(&format!(
        "<span size=\"smaller\" foreground=\"{fg}\">({})</span>",
        glib::markup_escape_text(&currency_short_name(&name)), fg = crate::theme::hex("text-dim")
    ));
    lbl.set_halign(gtk4::Align::Center);
    col.append(&lbl);
    col
}

/// A price with the currency's short name beside it — "[icon] 2 (exalted)"
/// — for History (2026-11-18).
fn inline_named_chip(amount: &str, currency: &str, px: i32, bold: bool) -> gtk4::Box {
    let chip = price_chip(amount, currency, px, bold);
    if let Some((_, name)) = crate::icons::currency_icon(currency) {
        let lbl = Label::new(None);
        lbl.set_markup(&format!(
            "<span size=\"smaller\" foreground=\"{fg}\">({})</span>",
            glib::markup_escape_text(&currency_short_name(&name)), fg = crate::theme::hex("text-dim")
        ));
        chip.append(&lbl);
    }
    chip
}

/// "Divine Orb" → "divine", "Orb of Augmentation" → "augmentation",
/// "Chaos Orb" → "chaos"; other names just lower-cased.
pub fn currency_short_name(name: &str) -> String {
    let n = name.to_lowercase();
    let n = n.strip_prefix("orb of ").unwrap_or(&n);
    n.strip_suffix(" orb").unwrap_or(n).to_string()
}

/// Short currency words for the no-icon fallback.
fn unit_word(id: &str) -> &str {
    match id {
        "divine" => "div",
        "exalted" => "ex",
        other => other,
    }
}

/// The faint "·" between prices on one line.
fn dim_dot() -> Label {
    let l = Label::new(None);
    l.set_markup(&format!("<span foreground=\"{fg}\">·</span>", fg = crate::theme::hex("text-faint")));
    l
}

/// A value to show: divines, or exalted when it's under 0.1 div (which
/// would read "0.0" and say nothing).
fn small_value(divine: f64, exalted: Option<f64>) -> (String, &'static str) {
    match exalted {
        Some(ex) if divine < 0.1 => (fmt_amount((ex * 10.0).round() / 10.0), "exalted"),
        _ => (format!("{divine:.1}"), "divine"),
    }
}

fn fmt_amount(a: f64) -> String {
    if a.fract() == 0.0 {
        format!("{}", a as i64)
    } else {
        format!("{a:.1}")
    }
}

/// Fill the History sidebar with this league's entries, newest first.
/// Each entry is a fold-out: the header says when, what and the outcome
/// (zeros said plainly); inside are the ticked filters (check marks are a
/// memory aid, not controls) and the cheapest captured prices. Nothing
/// here ever sends a request.
fn fill_history(
    list: &gtk4::Box,
    note: &Label,
    h: &History,
    league: &str,
    open: &Rc<RefCell<HistoryOpen>>,
) {
    clear_box(list);
    let shown: Vec<&history::Entry> = h.for_league(league).collect();
    let others = h.entries.len() - shown.len();
    let mut lines = vec![if league.is_empty() { "Saved searches".to_string() } else { format!("Saved searches · {league}") }];
    if others > 0 {
        lines.push(format!("{others} from other leagues not shown"));
    }
    note.set_text(&lines.join("\n"));
    if shown.is_empty() {
        let empty = Label::new(Some("No searches yet. Each Search press is saved here automatically."));
        empty.set_wrap(true);
        empty.set_xalign(0.0);
        empty.add_css_class("dim");
        list.append(&empty);
        return;
    }
    for f in h.folders(league) {
        list.append(&folder_card(&f, open));
    }
}

/// The game's item-name colours by rarity (2026-11-18: the name
/// in its own colour — rare yellow, magic blue, …).
/// The item name: its rarity colour, as in the game (2026-11-20); uniques show "name — base", others the base type only
/// (random rare names strangle trade searches). With a loot-filter theme
/// the name wears the filter's verdict on this exact item (text, border,
/// background), as on the ground.
fn paint_title(title: &Label, css: &CssProvider, rarity: &str, name: &str, base: &str, facts: &crate::theme::ItemFacts) {
    let verdict = crate::theme::verdict(facts);
    let colour = verdict.and_then(|v| v.text).map(crate::theme::hex_rgb).unwrap_or_else(|| rarity_color(rarity));
    let header = if rarity.eq_ignore_ascii_case("unique") {
        format!("<b><span foreground=\"{colour}\">{}</span></b> — {}", glib::markup_escape_text(name), glib::markup_escape_text(base))
    } else {
        format!("<b><span foreground=\"{colour}\">{}</span></b>", glib::markup_escape_text(base))
    };
    title.set_markup(&header);
    css.load_from_string(&match verdict {
        Some(v) => {
            // The game's own label backdrop when the filter sets none.
            let bg = v.bg.map(crate::theme::hex_rgb).unwrap_or("rgba(0, 0, 0, 0.75)");
            let border = v.border.map(|c| format!("border: 2px solid {};", crate::theme::hex_rgb(c))).unwrap_or_default();
            format!("label#item-title {{ background-color: {bg}; {border} border-radius: 4px; padding: 2px 10px; }}")
        }
        None => String::new(),
    });
    title.set_halign(if verdict.is_some() { gtk4::Align::Start } else { gtk4::Align::Fill });
}

pub fn rarity_color(rarity: &str) -> &'static str {
    match rarity.to_ascii_lowercase().as_str() {
        "magic" => crate::theme::hex("rarity-magic"),
        "rare" => crate::theme::hex("rarity-rare"),
        "unique" => crate::theme::hex("rarity-unique"),
        "gem" => crate::theme::hex("rarity-gem"),
        "currency" => crate::theme::hex("rarity-currency"),
        _ => crate::theme::hex("rarity-normal"),
    }
}

/// A History entry's headline price as a widget: the cheapest price as
/// icon-then-amount, or a bold orange ZERO when the user's own filters
/// found nothing.
fn history_price(e: &history::Entry, px: i32) -> gtk4::Widget {
    match headline_price(e) {
        Some(p) => inline_named_chip(&amount_text(p.amount), &p.currency, px, true).upcast(),
        None => {
            let l = Label::new(None);
            l.set_markup(&format!("<b><span foreground=\"{fg}\">ZERO</span></b>", fg = crate::theme::hex("warning")));
            l.upcast()
        }
    }
}

/// The heading over a card's saved prices: "5 lowest-priced listings:".
pub fn lowest_label(n: usize) -> String {
    if n == 1 { "Lowest-priced listing:".to_string() } else { format!("{n} lowest-priced listings:") }
}

/// How long ago, the short way: "just now", "12 min ago", "3 h ago",
/// "5 days ago".
pub fn listed_ago(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=172_799 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// An amount as players write it: whole numbers bare, else one decimal.
pub fn amount_text(a: f64) -> String {
    if a.fract() == 0.0 { format!("{}", a as i64) } else { format!("{a:.1}") }
}

/// The card's headline price: the cheapest one, or None for a plain ZERO
/// when the user's own filters found nothing (the zero is the intel —
/// prices a loosened search found show inside the card).
pub fn headline_price(e: &history::Entry) -> Option<&history::PriceLine> {
    if e.exact { e.prices.first() } else { None }
}

/// One History entry as a small card (2026-11-18): the item name
/// in its rarity colour, the lowest price under it with the time to the
/// right, and a down arrow that slides open a "lower layer" listing EVERY
/// filter — a filled box for the ticked ones, an outlined box for the ones
/// left out — and the prices gathered. A frozen snapshot: nothing here
/// sends a request.
/// A folder's name: the item's name followed by its base, on one line —
/// "Horror Eye Gold Ring" (2026-11-18). Items whose name already
/// is the base (white items) or ends with it (magic items, whose name
/// wraps the base) aren't doubled.
pub fn folder_title(name: &str, base: &str) -> String {
    if name.is_empty() || name.contains(base) {
        if name.is_empty() { base.to_string() } else { name.to_string() }
    } else {
        format!("{name} {base}")
    }
}

/// History's "Saved searches · league" text: one line per line of text,
/// shortened if a league's name is long. Not wrapped: while History is
/// closed it has no width, and wrapped text became one word per line, a
/// hidden column that made the whole panel taller (2026-12-21,
/// currency checks with "Remember window size" off).
fn history_note_label() -> Label {
    let l = Label::new(None);
    l.set_xalign(0.0);
    l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    l.set_max_width_chars(1); // never widens the sidebar
    l.add_css_class("dim");
    l
}

/// One item's folder (2026-11-18): the item's full name in its
/// rarity colour (a rare's name over its base), how many searches, and the
/// newest price and time. Click the top to open it: that item's search
/// cards, newest first, built only when first opened (a long History stays
/// quick). Open folders stay open when the list redraws.
/// Which History folders, and which search cards inside them, are open.
/// Kept while the overlay runs so a redraw doesn't shut them; saved to
/// ui-state.json only when their Settings switches are on.
#[derive(Default)]
pub struct HistoryOpen {
    pub folders: std::collections::HashSet<String>,
    pub searches: std::collections::HashSet<String>,
}

/// A search card's name in the "open" list: its folder plus the moment it
/// was saved (two searches of one item are never saved in the same second).
fn search_key(folder: &str, e: &history::Entry) -> String {
    format!("{folder}|{}", e.when_utc)
}

fn folder_card(f: &history::Folder, open: &Rc<RefCell<HistoryOpen>>) -> gtk4::Box {
    let newest = f.entries[0];
    // The item's gear picture when one is cached, else a folder.
    let icon = match crate::icons::gear_icon(&newest.rarity, &newest.name, &newest.base_type) {
        Some(p) => {
            let i = gtk4::Image::from_file(&p);
            i.set_pixel_size(32);
            i
        }
        None => gtk4::Image::from_icon_name("folder-symbolic"),
    };
    icon.add_css_class("history-arrow");
    icon.set_valign(gtk4::Align::Start);
    let name = Label::new(None);
    name.set_use_markup(true);
    name.set_xalign(0.0);
    name.set_wrap(true);
    let title = glib::markup_escape_text(&folder_title(&newest.name, &newest.base_type)).to_string();
    name.set_markup(&format!("<b><span foreground=\"{}\">{title}</span></b>", rarity_color(&newest.rarity)));
    let n = f.entries.len();
    // "N searches · latest [icon] 2 · time"
    let info = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
    let smaller = |t: &str| {
        let l = Label::new(None);
        l.set_markup(&format!("<span size=\"smaller\">{}</span>", glib::markup_escape_text(t)));
        l
    };
    info.append(&smaller(&format!("{n} search{} · latest", if n == 1 { "" } else { "es" })));
    info.append(&history_price(newest, 16));
    // The time shortens when the line is too long for the sidebar.
    let time = smaller(&format!("· {}", local_time(newest.when_utc)));
    time.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    info.append(&time);
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&name);
    text.append(&info);
    let arrow = gtk4::Image::from_icon_name("pan-down-symbolic");
    arrow.add_css_class("history-arrow");
    arrow.set_valign(gtk4::Align::Center);
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    head.append(&icon);
    head.append(&text);
    head.append(&arrow);
    head.set_cursor_from_name(Some("pointer"));

    let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    inner.add_css_class("history-details");
    let entries: Vec<history::Entry> = f.entries.iter().map(|e| (*e).clone()).collect();
    let built = Rc::new(Cell::new(false));
    let build = {
        let (inner, built, open, fkey) = (inner.clone(), built.clone(), open.clone(), f.key.clone());
        move || {
            if !built.replace(true) {
                for e in &entries {
                    inner.append(&history_card(e, false, Some((search_key(&fkey, e), open.clone()))));
                }
            }
        }
    };
    let rev = gtk4::Revealer::new();
    rev.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    rev.set_transition_duration(SLIDE_MS as u32);
    rev.set_child(Some(&inner));
    let was_open = open.borrow().folders.contains(&f.key);
    if was_open {
        build();
        rev.set_reveal_child(true);
        arrow.set_icon_name(Some("pan-up-symbolic"));
    }
    {
        let (r, a, key, open) = (rev.clone(), arrow.clone(), f.key.clone(), open.clone());
        let click = gtk4::GestureClick::new();
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            let now_open = !r.reveals_child();
            if now_open {
                build();
                open.borrow_mut().folders.insert(key.clone());
            } else {
                open.borrow_mut().folders.remove(&key);
            }
            if crate::config::load().remember_history_folders {
                let keep: std::collections::BTreeSet<String> = open.borrow().folders.iter().cloned().collect();
                crate::ui_state::update(|st| st.history_folders = keep);
            }
            r.set_reveal_child(now_open);
            a.set_icon_name(Some(if now_open { "pan-up-symbolic" } else { "pan-down-symbolic" }));
        });
        head.add_controller(click);
    }
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("history-card");
    card.append(&head);
    card.append(&rev);
    card
}

/// One search. Inside a folder the item name is left off (`show_name`
/// false) — the folder already says it. `remember`: the card's key and the
/// open list, so an opened card stays open (Settings → History).
fn history_card(e: &history::Entry, show_name: bool, remember: Option<(String, Rc<RefCell<HistoryOpen>>)>) -> gtk4::Box {
    let name = Label::new(None);
    name.set_visible(show_name);
    name.set_use_markup(true);
    name.set_xalign(0.0);
    name.set_wrap(true);
    name.set_markup(&format!(
        "<b><span foreground=\"{}\">{}</span></b>",
        rarity_color(&e.rarity),
        glib::markup_escape_text(&e.item_label())
    ));
    let price_lbl = history_price(e, 20);
    price_lbl.set_hexpand(true);
    price_lbl.set_halign(gtk4::Align::Start);
    let time_lbl = Label::new(Some(&local_time(e.when_utc)));
    time_lbl.add_css_class("dim");
    let price_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    price_row.append(&price_lbl);
    price_row.append(&time_lbl);
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&name);
    text.append(&price_row);
    // Just an icon: the whole card is the button (2026-11-18).
    let arrow = gtk4::Image::from_icon_name("pan-down-symbolic");
    arrow.add_css_class("history-arrow");
    arrow.set_valign(gtk4::Align::Center);
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    head.append(&text);
    head.append(&arrow);

    // The lower layer: every filter, ticked or not, then the prices.
    let details = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    details.add_css_class("history-details");
    let mut group = "";
    for f in &e.filters {
        // The same look as the panel (2026-11-18): headings when
        // the kind of line changes, gold rolls, faint ranges and dividers.
        if !f.group.is_empty() && f.group != group {
            group = &f.group;
            let h = Label::new(Some(group));
            h.add_css_class("group-head");
            h.set_xalign(0.0);
            details.append(&h);
        }
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        row.add_css_class("mod-row");
        let mark = Label::new(None);
        mark.set_use_markup(true);
        mark.set_valign(gtk4::Align::Start);
        mark.set_markup(&if f.enabled {
            format!("<span foreground=\"{}\">■</span>", crate::theme::hex("accent-bright"))
        } else {
            format!("<span foreground=\"{}\">□</span>", crate::theme::hex("text-faint"))
        });
        let line = small_label("");
        line.set_markup(&format!(
            "{}<span foreground=\"{fg}\">{}</span>",
            highlight_rolls(&f.text),
            glib::markup_escape_text(&bounds_text(f.min, f.max)), fg = crate::theme::hex("text-dim")
        ));
        line.set_hexpand(true);
        if !f.enabled {
            line.set_opacity(UNTICKED_OPACITY);
        }
        row.append(&mark);
        row.append(&line);
        details.append(&row);
    }
    if e.filters.is_empty() {
        details.append(&small_label("No filters (searched by name)"));
    }
    let sep = gtk4::Separator::new(gtk4::Orientation::Horizontal);
    sep.set_margin_top(4);
    sep.set_margin_bottom(2);
    details.append(&sep);
    let listed = if e.exact {
        format!("{} listed", e.total)
    } else if !e.prices.is_empty() {
        format!("ZERO with these filters · {}: {} listed", e.relaxed_to.as_deref().unwrap_or("loosened"), e.total)
    } else {
        "ZERO — nothing listed, even loosened".to_string()
    };
    details.append(&small_label(&listed));
    if !e.prices.is_empty() {
        details.append(&small_label(&lowest_label(e.prices.len())));
        // The gathered prices, icon-then-amount, on one wrapping line.
        let row = gtk4::FlowBox::new();
        row.set_selection_mode(gtk4::SelectionMode::None);
        row.set_max_children_per_line(10);
        row.set_column_spacing(8);
        row.set_homogeneous(false);
        for p in &e.prices {
            row.insert(&inline_named_chip(&amount_text(p.amount), &p.currency, 16, false), -1);
        }
        details.append(&row);
    }
    let rev = gtk4::Revealer::new();
    rev.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    rev.set_transition_duration(SLIDE_MS as u32);
    rev.set_child(Some(&details));
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("history-card");
    card.append(&head);
    card.append(&rev);
    // A click anywhere on the card opens or closes it.
    card.set_cursor_from_name(Some("pointer"));
    // The hint lives on the arrow only, and only after the pointer rests
    // on it for a second (2026-11-18: over the whole card it was
    // distracting).
    slow_hint(&arrow, "Click to show or hide this search's filters and prices");
    if let Some((key, set)) = &remember {
        if set.borrow().searches.contains(key) {
            rev.set_reveal_child(true);
            arrow.set_icon_name(Some("pan-up-symbolic"));
        }
    }
    {
        let (r, a) = (rev.clone(), arrow.clone());
        let click = gtk4::GestureClick::new();
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            let open = !r.reveals_child();
            r.set_reveal_child(open);
            a.set_icon_name(Some(if open { "pan-up-symbolic" } else { "pan-down-symbolic" }));
            if let Some((key, set)) = &remember {
                if open {
                    set.borrow_mut().searches.insert(key.clone());
                } else {
                    set.borrow_mut().searches.remove(key);
                }
                if crate::config::load().remember_history_searches {
                    let keep: std::collections::BTreeSet<String> = set.borrow().searches.iter().cloned().collect();
                    crate::ui_state::update(|st| st.history_searches = keep);
                }
            }
        });
        card.add_controller(click);
    }
    card
}

// ---------------------------------------------------------------- sales --
// History → Sales (2026-12-21): your own sales, from the trade
// site's history with your POESESSID (`sales.rs`, `trade::fetch_sales`).
// Step 1: the tab, the saved sales and the refresh button with GGG's
// rate limit shown live. While the game runs nothing checks by itself:
// opening the tab checks when the last check is over `SALES_EVERY` old,
// and the refresh button checks now.

/// How old the last check may be before opening the tab checks again:
/// 10 checks per 3 hours (2026-12-21), leaving 5 of GGG's 15.
const SALES_EVERY: i64 = 18 * 60;

/// The most sale cards drawn at once (newest first).
const SALES_SHOWN: usize = 200;

/// The Sales page and what the rest of the panel needs from it.
struct SalesView {
    page: gtk4::Box,
    /// Draw again from what's saved (league change, a check came back).
    redraw: Rc<dyn Fn()>,
    /// The tab was opened: check if the last check is old enough.
    shown: Rc<dyn Fn()>,
    /// The trash (after its second click): forget every saved sale.
    clear: Rc<dyn Fn()>,
}

/// "checked just now", "checked 5 min ago", "checked 3 h ago", or the date.
fn checked_words(age_s: i64, when: i64) -> String {
    match age_s {
        a if a < 60 => "checked just now".into(),
        a if a < 3600 => format!("checked {} min ago", a / 60),
        a if a < 86_400 => format!("checked {} h ago", a / 3600),
        _ => format!("checked {}", local_time(when)),
    }
}

/// "0:41", "23:41", "1:02:05": a countdown.
fn clock_words(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "40 s", "24 min", "2 h 5 min": how long until something comes back.
fn wait_words(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s.div_ceil(60)),
        s => format!("{} h {} min", s / 3600, (s % 3600).div_ceil(60)),
    }
}

/// The small line under the league: how many checks GGG's rate limit
/// leaves, and its colour class (2026-12-21: grey with plenty,
/// orange at 3 or fewer, red when used up — the trash icon's red). The
/// second value: may the refresh button be pressed.
pub fn sales_limit_words(b: &crate::trade::SalesBudget) -> (String, &'static str, bool) {
    let n = |k: u32| if k == 1 { "1 refresh left".to_string() } else { format!("{k} refreshes left") };
    match b.left {
        None if b.wait_s > 0 => (format!("GGG's rate limit reached · refresh again in {}", clock_words(b.wait_s)), "limit-out", false),
        None => ("refreshes left show after the first check (GGG's rate limit)".into(), "limit-plenty", true),
        Some(0) => (
            format!("GGG's rate limit reached · refresh again in {}", clock_words(b.wait_s.max(b.back_in_s.unwrap_or(0)))),
            "limit-out",
            false,
        ),
        Some(k) if b.wait_s > 0 => (format!("{} · ready again in {}", n(k), clock_words(b.wait_s)), "limit-plenty", false),
        Some(k) if k <= 3 => match b.back_in_s {
            Some(back) => (format!("{} (GGG's rate limit) · next one back in {}", n(k), wait_words(back)), "limit-low", true),
            None => (format!("{} (GGG's rate limit)", n(k)), "limit-low", true),
        },
        Some(k) => (format!("{} (GGG's rate limit)", n(k)), "limit-plenty", true),
    }
}

/// What a check brought, in plain words for the small line (None: fine).
fn sales_fail_words(f: &crate::trade::SalesFail) -> String {
    use crate::trade::SalesFail::*;
    match f {
        NoCookie => "Add your POESESSID in Settings → Trade account to see your sales.".into(),
        NotAccepted => "GGG didn't accept your POESESSID. Paste a fresh one in Settings → Trade account.".into(),
        Wait(s) => format!("GGG's rate limit reached · refresh again in {}", clock_words(*s)),
        Other(e) => format!("Couldn't check: {e}"),
    }
}

/// Check one league now (off the main thread): see `sales::check`.
/// Returns how many sales were new.
fn check_sales(league: &str) -> Result<usize, crate::trade::SalesFail> {
    crate::sales::check(league).map(|c| c.new.len())
}

/// A divine total: "4.1", "38.5", "412", "2,140".
pub fn div_total_text(v: f64) -> String {
    if v < 100.0 {
        return format!("{v:.1}");
    }
    let n = v.round() as i64;
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A tile's small amount: under 1 divine in exalted ("12 ex") when the
/// rate is known, else in divines ("1.6 div").
pub fn tile_amount(divine: f64, ex_per_div: Option<f64>) -> String {
    match ex_per_div {
        Some(r) if divine < 1.0 && divine > 0.0 => format!("{} ex", amount_text((divine * r).round())),
        _ if divine == 0.0 => "0".into(),
        _ => format!("{divine:.1} div"),
    }
}

/// "Sep 5", local time.
fn short_date(utc: i64) -> String {
    glib::DateTime::from_unix_local(utc)
        .ok()
        .and_then(|d| Some(format!("{} {}", d.format("%b").ok()?, d.day_of_month())))
        .unwrap_or_default()
}

/// A currency picture at `px` (None when the overlay has no picture).
fn currency_image(id: &str, px: i32) -> Option<gtk4::Image> {
    let (path, _) = crate::icons::currency_icon(id)?;
    let i = gtk4::Image::from_file(&path);
    i.set_pixel_size(px);
    Some(i)
}

/// A label with a CSS class.
fn classed(text: &str, class: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class(class);
    l.set_xalign(0.0);
    l
}

/// "[mirror] Earned a Mirror's worth        Nov 14" (2026-12-21:
/// an achievement line that stays for the league).
fn mirror_line(on: i64) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    if let Some(i) = currency_image("mirror", 22) {
        row.append(&i);
    }
    let l = classed("Earned a Mirror's worth", "sales-mirror");
    l.set_hexpand(true);
    row.append(&l);
    row.append(&classed(&short_date(on), "dim"));
    row
}

/// The scoreboard (2026-12-21): "Earned from sales this league",
/// the total in divines (the gold standard since 0.6), Today / Last 7
/// days / Items sold, the Mirror line once earned; a click opens the
/// ledger: each currency the sales brought, "count · icon · name".
fn sales_scoreboard(t: &crate::sales::LeagueTotal, today: f64, week: f64, ex_per_div: Option<f64>, open: Rc<Cell<bool>>) -> gtk4::Box {
    let title = classed("Earned from sales this league", "sales-board-title");
    title.set_hexpand(true);
    let arrow = gtk4::Image::from_icon_name(if open.get() { "pan-up-symbolic" } else { "pan-down-symbolic" });
    arrow.add_css_class("history-arrow");
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    top.append(&title);
    top.append(&arrow);
    let big = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    if let Some(i) = currency_image("divine", 34) {
        big.append(&i);
    }
    big.append(&classed(&div_total_text(t.divine), "sales-big"));
    let unit = classed("divine", "sales-big-unit");
    unit.set_valign(gtk4::Align::Center);
    big.append(&unit);
    let tiles = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    tiles.set_homogeneous(true);
    for (name, value) in [("Today", tile_amount(today, ex_per_div)), ("Last 7 days", tile_amount(week, ex_per_div)), ("Items sold", t.items.to_string())] {
        let tile = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
        tile.add_css_class("sales-tile");
        tile.append(&classed(name, "sales-tile-name"));
        tile.append(&classed(&value, "sales-tile-value"));
        tiles.append(&tile);
    }
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("history-card");
    card.add_css_class("sales-board");
    card.append(&top);
    card.append(&big);
    card.append(&tiles);
    if let Some(on) = t.mirror_on {
        card.append(&mirror_line(on));
    }
    // The ledger: plain lines with thin dividers.
    let ledger = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    ledger.set_margin_top(4);
    let mut lines: Vec<(&String, &f64)> = t.earned.iter().collect();
    // Divines first, then the most of everything else.
    lines.sort_by(|a, b| (b.0 == "divine").cmp(&(a.0 == "divine")).then(b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal)));
    for (id, amount) in lines {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        row.add_css_class("sales-ledger-row");
        let count = classed(&amount_text(*amount), "sales-count");
        count.set_width_chars(5);
        count.set_xalign(1.0);
        row.append(&count);
        match currency_image(id, 24) {
            Some(i) => row.append(&i),
            None => row.append(&gtk4::Box::new(gtk4::Orientation::Horizontal, 0)),
        }
        let name = crate::icons::currency_icon(id).map(|(_, n)| n).unwrap_or_else(|| id.clone());
        row.append(&classed(&name, "sales-ledger-name"));
        ledger.append(&row);
    }
    if let Some(since) = t.since {
        let n = classed(&format!("Counted from {} (the trade site lists only your latest sales).", short_date(since)), "dim");
        n.set_wrap(true);
        n.set_max_width_chars(1);
        n.set_hexpand(true);
        n.set_margin_top(4);
        ledger.append(&n);
    }
    let rev = gtk4::Revealer::new();
    rev.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    rev.set_transition_duration(SLIDE_MS as u32);
    rev.set_child(Some(&ledger));
    rev.set_reveal_child(open.get());
    card.append(&rev);
    card.set_cursor_from_name(Some("pointer"));
    let click = gtk4::GestureClick::new();
    click.connect_released(move |g, _, _, _| {
        g.set_state(gtk4::EventSequenceState::Claimed);
        let now_open = !rev.reveals_child();
        open.set(now_open);
        rev.set_reveal_child(now_open);
        arrow.set_icon_name(Some(if now_open { "pan-up-symbolic" } else { "pan-down-symbolic" }));
    });
    card.add_controller(click);
    card
}

/// A fold-out: `head` always shows; a click on it opens `body` under it.
/// `open` remembers it across redraws.
fn fold(head: &gtk4::Box, body: &gtk4::Widget, open: bool, on_toggle: impl Fn(bool) + 'static) -> gtk4::Box {
    let arrow = gtk4::Image::from_icon_name(if open { "pan-up-symbolic" } else { "pan-down-symbolic" });
    arrow.add_css_class("history-arrow");
    arrow.set_valign(gtk4::Align::Center);
    head.append(&arrow);
    head.set_cursor_from_name(Some("pointer"));
    let rev = gtk4::Revealer::new();
    rev.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    rev.set_transition_duration(SLIDE_MS as u32);
    rev.set_child(Some(body));
    rev.set_reveal_child(open);
    let click = gtk4::GestureClick::new();
    {
        let rev = rev.clone();
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            let now_open = !rev.reveals_child();
            rev.set_reveal_child(now_open);
            arrow.set_icon_name(Some(if now_open { "pan-up-symbolic" } else { "pan-down-symbolic" }));
            on_toggle(now_open);
        });
    }
    head.add_controller(click);
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("history-card");
    card.append(head);
    card.append(&rev);
    card
}

/// "Items sold                412": a label and a value on one row.
fn stat_row(name: &str, value: &str) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("mod-row");
    let n = small_label(name);
    n.set_hexpand(true);
    row.append(&n);
    let v = classed(value, "sales-stat");
    row.append(&v);
    row
}

/// Past leagues (2026-12-21: "just the total scoreboard"), nested
/// like History's folders: a card, a darker inset with one row per league,
/// each opening to its numbers. Hidden until there is one.
fn past_leagues_card(totals: Vec<(&String, &crate::sales::LeagueTotal)>, open: Rc<RefCell<std::collections::BTreeSet<String>>>) -> gtk4::Box {
    let best = totals.iter().max_by(|a, b| a.1.divine.partial_cmp(&b.1.divine).unwrap_or(std::cmp::Ordering::Equal)).map(|(l, t)| ((*l).clone(), t.divine));
    let icon = gtk4::Image::from_icon_name("folder-symbolic");
    icon.add_css_class("history-arrow");
    icon.set_valign(gtk4::Align::Start);
    let name = Label::new(None);
    name.set_xalign(0.0);
    name.set_markup("<b>Past leagues</b>");
    let info = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
    let n = totals.len();
    info.append(&classed(&format!("{n} league{} · best", if n == 1 { "" } else { "s" }), "dim"));
    if let Some((league, div)) = &best {
        if let Some(i) = currency_image("divine", 16) {
            info.append(&i);
        }
        let v = Label::new(None);
        v.set_markup(&format!("<b>{}</b>", div_total_text(*div)));
        info.append(&v);
        let l = classed(&format!("({league})"), "dim");
        l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        info.append(&l);
    }
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&name);
    text.append(&info);
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    head.append(&icon);
    head.append(&text);

    let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    inner.add_css_class("history-details");
    for (league, t) in &totals {
        let lname = Label::new(None);
        lname.set_xalign(0.0);
        lname.set_hexpand(true);
        lname.set_wrap(true);
        lname.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(league)));
        let lhead = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        lhead.append(&lname);
        if let Some(i) = currency_image("divine", 18) {
            lhead.append(&i);
        }
        lhead.append(&classed(&div_total_text(t.divine), "sales-past-total"));
        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
        body.add_css_class("history-details");
        body.append(&stat_row("Items sold", &t.items.to_string()));
        if t.first > 0 {
            body.append(&stat_row("First to last sale", &format!("{} – {}", short_date(t.first), short_date(t.last))));
        }
        if let Some(on) = t.mirror_on {
            body.append(&mirror_line(on));
        }
        let key = (*league).clone();
        let is_open = open.borrow().contains(&key);
        let o = open.clone();
        inner.append(&fold(&lhead, body.upcast_ref(), is_open, move |now| {
            if now {
                o.borrow_mut().insert(key.clone());
            } else {
                o.borrow_mut().remove(&key);
            }
        }));
    }
    let key = "\u{0}past".to_string();
    let is_open = open.borrow().contains(&key);
    fold(&head, inner.upcast_ref(), is_open, move |now| {
        if now {
            open.borrow_mut().insert(key.clone());
        } else {
            open.borrow_mut().remove(&key);
        }
    })
}

/// One sale as a card, like a saved search's: picture, name in its rarity
/// colour, "Sold for [icon] 1 (exalted) · Dec 19 22:57"; a click opens its
/// lines.
fn sale_card(s: &crate::sales::Sale) -> gtk4::Box {
    let icon = match crate::icons::gear_icon(&s.rarity, &s.name, &s.base) {
        Some(p) => gtk4::Image::from_file(&p),
        None => gtk4::Image::from_icon_name("image-missing-symbolic"),
    };
    icon.set_pixel_size(32);
    icon.set_valign(gtk4::Align::Start);
    icon.add_css_class("history-arrow");
    let name = Label::new(None);
    name.set_xalign(0.0);
    name.set_wrap(true);
    name.set_markup(&format!("<b><span foreground=\"{}\">{}</span></b>", rarity_color(&s.rarity), glib::markup_escape_text(&s.title())));
    let price = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
    let sold = Label::new(Some("Sold for"));
    sold.add_css_class("dim");
    price.append(&sold);
    price.append(&inline_named_chip(&amount_text(s.amount), &s.currency, 18, true));
    let when = Label::new(Some(&format!("· {}", local_time(s.time))));
    when.add_css_class("dim");
    price.append(&when);
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&name);
    text.append(&price);
    let arrow = gtk4::Image::from_icon_name("pan-down-symbolic");
    arrow.add_css_class("history-arrow");
    arrow.set_valign(gtk4::Align::Center);
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    head.append(&icon);
    head.append(&text);
    head.append(&arrow);

    let details = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    details.add_css_class("history-details");
    if let Some(l) = s.ilvl {
        let il = small_label(&format!("Item level {l}"));
        il.add_css_class("dim");
        details.append(&il);
    }
    let mut kind = "";
    for line in &s.lines {
        if line.kind != kind {
            kind = &line.kind;
            let h = Label::new(Some(kind));
            h.add_css_class("group-head");
            h.set_xalign(0.0);
            details.append(&h);
        }
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        row.add_css_class("mod-row");
        let l = small_label("");
        l.set_markup(&highlight_rolls(&line.text));
        l.set_hexpand(true);
        row.append(&l);
        details.append(&row);
    }
    if s.lines.is_empty() {
        details.append(&small_label("No mod lines"));
    }
    if s.corrupted {
        let c = small_label("");
        c.set_markup(&format!("<span foreground=\"{}\">Corrupted</span>", crate::theme::hex("danger")));
        details.append(&c);
    }
    let rev = gtk4::Revealer::new();
    rev.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
    rev.set_transition_duration(SLIDE_MS as u32);
    rev.set_child(Some(&details));
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    card.add_css_class("history-card");
    card.append(&head);
    card.append(&rev);
    card.set_cursor_from_name(Some("pointer"));
    slow_hint(&arrow, "Click to show or hide this item's lines");
    let click = gtk4::GestureClick::new();
    {
        let (r, a) = (rev.clone(), arrow.clone());
        click.connect_released(move |g, _, _, _| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            let open = !r.reveals_child();
            r.set_reveal_child(open);
            a.set_icon_name(Some(if open { "pan-up-symbolic" } else { "pan-down-symbolic" }));
        });
    }
    card.add_controller(click);
    card
}

/// A plain note in the Sales list (no cookie, nothing yet).
fn sales_note(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_wrap(true);
    l.set_xalign(0.0);
    l.set_max_width_chars(1);
    l.set_hexpand(true);
    l.add_css_class("dim");
    l.set_margin_top(6);
    l
}

/// Build History's Sales page. `league` gives the overlay's league.
fn sales_view(league: Rc<dyn Fn() -> String>) -> SalesView {
    let head_line = Label::new(None);
    head_line.set_xalign(0.0);
    head_line.set_wrap(true);
    head_line.add_css_class("sales-head");
    let limit_line = Label::new(None);
    limit_line.set_xalign(0.0);
    limit_line.set_wrap(true);
    limit_line.add_css_class("sales-limit");
    let lines = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
    lines.set_hexpand(true);
    lines.append(&head_line);
    lines.append(&limit_line);
    let refresh = Button::from_icon_name("view-refresh-symbolic");
    refresh.add_css_class("flat");
    refresh.set_valign(gtk4::Align::Center);
    refresh.set_tooltip_text(Some("Check your sales on the trade site now"));
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    head.append(&lines);
    head.append(&refresh);
    head.set_margin_end(10);

    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    list.set_margin_end(14);
    let scroll = ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::External, gtk4::PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_min_content_height(200);
    scroll.set_child(Some(&list));

    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    page.append(&head);
    page.append(&scroll);

    let store = Rc::new(RefCell::new(crate::sales::Store::load()));
    let busy = Rc::new(Cell::new(false));
    // The last check's trouble, shown instead of the limit line until the
    // next check (or the wait it names runs out).
    let trouble: Rc<RefCell<Option<(crate::trade::SalesFail, std::time::Instant)>>> = Rc::default();

    // The two small lines, every second while on screen.
    let lines_now: Rc<dyn Fn()> = {
        let (head_line, limit_line, refresh, store, league, busy, trouble) =
            (head_line.clone(), limit_line.clone(), refresh.clone(), store.clone(), league.clone(), busy.clone(), trouble.clone());
        Rc::new(move || {
            let lg = league();
            let checked = store.borrow().checked.get(&lg).copied();
            let when = match checked {
                Some(t) => checked_words(history::now_utc() - t, t),
                None => "not checked yet".into(),
            };
            head_line.set_text(&format!("{lg} · {when}"));
            for c in ["limit-plenty", "limit-low", "limit-out"] {
                limit_line.remove_css_class(c);
            }
            let has_cookie = crate::session::present(&crate::config::load());
            if busy.get() {
                limit_line.set_text("checking…");
                limit_line.add_css_class("limit-plenty");
                refresh.set_sensitive(false);
                return;
            }
            if !has_cookie {
                limit_line.set_text("Needs your POESESSID (Settings → Trade account)");
                limit_line.add_css_class("limit-plenty");
                refresh.set_sensitive(false);
                return;
            }
            let b = crate::trade::sales_budget();
            // A trouble message stays until a check succeeds; a rate-limit
            // one only while its wait lasts.
            let shown = trouble.borrow().as_ref().and_then(|(f, at)| match f {
                crate::trade::SalesFail::Wait(s) => (at.elapsed().as_secs() < *s).then(|| sales_fail_words(&crate::trade::SalesFail::Wait(*s - at.elapsed().as_secs()))),
                f => Some(sales_fail_words(f)),
            });
            let (text, class, can) = sales_limit_words(&b);
            match shown {
                Some(t) if !matches!(trouble.borrow().as_ref(), Some((crate::trade::SalesFail::Wait(_), _))) => {
                    limit_line.set_text(&t);
                    limit_line.add_css_class("limit-out");
                    refresh.set_sensitive(can);
                }
                Some(t) => {
                    limit_line.set_text(&t);
                    limit_line.add_css_class("limit-out");
                    refresh.set_sensitive(false);
                }
                None => {
                    limit_line.set_text(&text);
                    limit_line.add_css_class(class);
                    refresh.set_sensitive(can);
                }
            }
        })
    };

    // What's open, kept across redraws: the ledger, past leagues.
    let board_open = Rc::new(Cell::new(false));
    let past_open: Rc<RefCell<std::collections::BTreeSet<String>>> = Rc::default();
    let redraw: Rc<dyn Fn()> = {
        let (list, store, league, lines_now) = (list.clone(), store.clone(), league.clone(), lines_now.clone());
        let (board_open, past_open) = (board_open.clone(), past_open.clone());
        Rc::new(move || {
            *store.borrow_mut() = crate::sales::Store::load();
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let lg = league();
            let st = store.borrow();
            let mine: Vec<&crate::sales::Sale> = st.in_league(&lg).collect();
            if !crate::session::present(&crate::config::load()) && mine.is_empty() {
                list.append(&sales_note(
                    "Your sales show here: what sold, its lines and the price, kept on this computer. They come from the trade site's sales history, which needs your POESESSID: add it in Settings → Trade account. Only your own sales are read; nothing about the buyer.",
                ));
            } else if mine.is_empty() {
                list.append(&sales_note(if st.checked.contains_key(&lg) {
                    "No sales in this league yet."
                } else {
                    "Nothing saved for this league yet. Press refresh to check."
                }));
            }
            // The scoreboard, then past leagues, then the sales.
            if let Some(t) = st.totals.get(&lg).filter(|t| t.items > 0) {
                let day_start = glib::DateTime::now_local()
                    .ok()
                    .and_then(|d| glib::DateTime::from_local(d.year(), d.month(), d.day_of_month(), 0, 0, 0.0).ok())
                    .map_or(history::now_utc() - 86_400, |d| d.to_unix());
                let (today, _) = st.earned_since(&lg, day_start);
                let (week, _) = st.earned_since(&lg, history::now_utc() - 7 * 86_400);
                let ex = crate::ninja::market_snapshot()
                    .filter(|m| m.league == lg)
                    .and_then(|m| m.rows.iter().find(|r| r.id == "exalted").map(|r| r.divine))
                    .filter(|d| *d > 0.0)
                    .map(|d| 1.0 / d);
                list.append(&sales_scoreboard(t, today, week, ex, board_open.clone()));
            }
            let past: Vec<(&String, &crate::sales::LeagueTotal)> = st.totals.iter().filter(|(l, t)| **l != lg && t.items > 0).collect();
            if !past.is_empty() {
                list.append(&past_leagues_card(past, past_open.clone()));
            }
            for s in mine.iter().take(SALES_SHOWN) {
                list.append(&sale_card(s));
            }
            if mine.len() > SALES_SHOWN {
                list.append(&sales_note(&format!("Showing your newest {SALES_SHOWN} of {} sales.", mine.len())));
            }
            drop(st);
            lines_now();
        })
    };

    // A check: off the main thread, then draw what's new.
    let check: Rc<dyn Fn()> = {
        let (busy, trouble, redraw, lines_now, league) = (busy.clone(), trouble.clone(), redraw.clone(), lines_now.clone(), league.clone());
        Rc::new(move || {
            if busy.replace(true) {
                return;
            }
            lines_now();
            let lg = league();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(check_sales(&lg));
            });
            let (busy, trouble, redraw) = (busy.clone(), trouble.clone(), redraw.clone());
            glib::timeout_add_local(std::time::Duration::from_millis(250), move || match rx.try_recv() {
                Ok(res) => {
                    busy.set(false);
                    *trouble.borrow_mut() = res.err().map(|f| (f, std::time::Instant::now()));
                    redraw();
                    glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(_) => {
                    busy.set(false);
                    redraw();
                    glib::ControlFlow::Break
                }
            });
        })
    };
    {
        let check = check.clone();
        refresh.connect_clicked(move |_| check());
    }
    let shown: Rc<dyn Fn()> = {
        let (redraw, check, store, league) = (redraw.clone(), check.clone(), store.clone(), league.clone());
        Rc::new(move || {
            redraw();
            if !crate::session::present(&crate::config::load()) {
                return;
            }
            let last = store.borrow().checked.get(&league()).copied();
            let old = last.is_none_or(|t| history::now_utc() - t > SALES_EVERY);
            if old && crate::trade::sales_budget().wait_s == 0 {
                check();
            }
        })
    };
    {
        let (page, lines_now) = (page.clone(), lines_now.clone());
        glib::timeout_add_seconds_local(1, move || {
            if page.is_mapped() {
                lines_now();
            }
            glib::ControlFlow::Continue
        });
    }
    let clear: Rc<dyn Fn()> = {
        let redraw = redraw.clone();
        Rc::new(move || {
            let mut st = crate::sales::Store::load();
            st.clear();
            st.save();
            redraw();
        })
    };
    redraw();
    SalesView { page, redraw, shown, clear }
}

/// A tooltip that appears only after the pointer has rested on `w` for a
/// second (GTK's own delay is about half that), and goes when it leaves.
fn slow_hint(w: &impl IsA<gtk4::Widget>, text: &'static str) {
    let w = w.clone().upcast::<gtk4::Widget>();
    let timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    let motion = gtk4::EventControllerMotion::new();
    {
        let (w, timer) = (w.clone(), timer.clone());
        motion.connect_enter(move |_, _, _| {
            let (w2, t2) = (w.clone(), timer.clone());
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || {
                t2.borrow_mut().take();
                w2.set_tooltip_text(Some(text));
                w2.trigger_tooltip_query();
            });
            if let Some(old) = timer.borrow_mut().replace(id) {
                old.remove();
            }
        });
    }
    {
        let (w, timer) = (w.clone(), timer.clone());
        motion.connect_leave(move |_| {
            if let Some(id) = timer.borrow_mut().take() {
                id.remove();
            }
            w.set_tooltip_text(None);
        });
    }
    w.add_controller(motion);
}

fn small_label(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_wrap(true);
    l.set_xalign(0.0);
    l.add_css_class("mod-label");
    l
}

/// " (min 90)", " (max 2.5)", " (90–120)" or nothing.
fn bounds_text(min: Option<f64>, max: Option<f64>) -> String {
    let f = |v: f64| if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v:.2}") };
    match (min, max) {
        (Some(a), Some(b)) => format!(" ({}–{})", f(a), f(b)),
        (Some(a), None) => format!(" (min {})", f(a)),
        (None, Some(b)) => format!(" (max {})", f(b)),
        (None, None) => String::new(),
    }
}

/// Stored as UTC seconds; shown in the user's local time.
fn local_time(utc: i64) -> String {
    glib::DateTime::from_unix_local(utc)
        .ok()
        .and_then(|d| d.format("%b %d %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

// ------------------------------------------------------------ settings --
// Placeholders (2026-11-18: "I've not fully thought of all the
// settings we need"). Each line shows what the overlay does today, read
// live from config.toml, and says where it's changed now or that it's
// planned. Nothing here writes anything yet. Sections cover settings, the first install guide, the tray, themes, keys, update checks, the session cookie and config.toml's own keys.

/// The settings view's comfortable reading size.
/// Roomier for the larger text (2026-11-20).
const SETTINGS_W: i32 = 800;
const SETTINGS_H: i32 = 560;

/// One line in a settings section.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingLine {
    pub name: &'static str,
    pub value: String,
    pub note: String,
}

/// Settings → Storage: switch for fetching item pictures, and the line with
/// the Delete button.
const FETCH_PICTURES: &str = "Fetch item pictures";
/// Settings → Trade account: the session cookie box (session.rs).
const TRADE_COOKIE: &str = "Session cookie (POESESSID)";

/// The Trade account status line: the words, and gold when GGG accepts
/// the cookie (orange when it no longer does). Never the value.
fn show_cookie_status(l: &Label, has_cookie: bool) {
    let word = crate::session::status_word(has_cookie);
    if l.text() != word {
        l.set_text(&word);
    }
    let state = if has_cookie { crate::session::state() } else { crate::session::State::Unknown };
    l.remove_css_class("cookie-accepted");
    l.remove_css_class("cookie-refused");
    match state {
        crate::session::State::Accepted => l.add_css_class("cookie-accepted"),
        crate::session::State::NotAccepted => l.add_css_class("cookie-refused"),
        crate::session::State::Unknown => {}
    }
}

/// Settings → Startup: the tray icon switch.
const TRAY_ICON: &str = "Show tray icon";

/// Settings → Notifications: the test buttons. A sample Market alert and
/// a sample sale notice.
const TEST_NOTIFY: &str = "Test notification";
const NOTIFY_ALL: &str = "All notifications";
const NOTIFY_KEYBINDS: &str = "Key bind notices";
const NOTIFY_TRADE: &str = "Trade account notices";
const NOTIFY_MARKET: &str = "Market alerts";
const NOTIFY_SALES: &str = "Sales notices";
const MARKET_ALERT_PCT: &str = "Alert when a starred item moves";
/// Market alerts' threshold choices, percent.
const ALERT_PCTS: [i64; 3] = [10, 25, 50];

/// Settings → General: which monitor the panel opens on.
const MONITOR: &str = "Monitor";

/// The Monitor dropdown's entries: (config word, label). "auto" first; then
/// each connected screen by its connector name (never a bare number —
/// numbers change when plugs do); then a pinned screen that isn't plugged
/// in now, so the choice isn't silently lost.
pub fn monitor_choices(current: &str, screens: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = vec![("auto".to_string(), "Auto — follows the game".to_string())];
    for (conn, desc) in screens {
        let label = if desc.is_empty() { conn.clone() } else { format!("{conn} — {desc}") };
        out.push((conn.clone(), label));
    }
    if current != "auto" && !out.iter().any(|(w, _)| w == current) {
        out.push((current.to_string(), format!("{current} (not connected)")));
    }
    out
}

/// Connected screens from GTK: (connector, "maker model width×height").
fn connected_screens() -> Vec<(String, String)> {
    let Some(display) = gdk::Display::default() else { return vec![] };
    let list = display.monitors();
    (0..list.n_items())
        .filter_map(|i| list.item(i)?.downcast::<gdk::Monitor>().ok())
        .filter_map(|m| {
            let conn = m.connector()?.to_string();
            let g = m.geometry();
            let who = [m.manufacturer().map(|s| s.to_string()), m.model().map(|s| s.to_string())]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            let size = format!("{}×{}", g.width(), g.height());
            Some((conn, if who.is_empty() { size } else { format!("{who} {size}") }))
        })
        .collect()
}

/// Settings → General: the league switch.
const LEAGUE: &str = "League";
/// Settings → General: which desktop (2026-12-27).
const DESKTOP: &str = "Desktop";

/// The Desktop dropdown's entries: (config word, label).
fn desktop_choices(detected: &crate::desktop::Desktop) -> Vec<(crate::desktop::Choice, String)> {
    use crate::desktop::{Choice, Desktop};
    let auto = match detected {
        Desktop::Other(_) => format!("Automatic (found {}: not supported)", detected.name()),
        d => format!("Automatic ({} detected)", d.name()),
    };
    vec![(Choice::Auto, auto), (Choice::Niri, "Niri".into()), (Choice::Kde, "KDE Plasma".into())]
}

/// The Desktop card's words for a choice: (status line, warning when the
/// pick doesn't match this session).
fn desktop_words(choice: crate::desktop::Choice, detected: &crate::desktop::Desktop) -> (String, Option<String>) {
    use crate::desktop::{Choice, Desktop};
    let used = match choice {
        Choice::Auto => detected.clone(),
        Choice::Niri => Desktop::Niri,
        Choice::Kde => Desktop::Kde,
    };
    let status = match (&used, choice) {
        (Desktop::Other(_), _) => format!(
            "Not supported: {}. The Market and History still work, but the price-check key can't run here, because the overlay can't check that Path of Exile 2 is the window in front. Supported: Niri and KDE Plasma.",
            used.name()
        ),
        (_, Choice::Auto) => "The price-check key works here. Automatic checks again each time the overlay starts.".into(),
        _ => format!("Pinned to {}. The price-check key asks {} which window is in front.", used.name(), used.name()),
    };
    let warning = (choice != Choice::Auto && used != *detected).then(|| match detected {
        Desktop::Other(_) => format!("You picked {}, but it wasn't found in this session ({} was). The price-check key may refuse every press.", used.name(), detected.name()),
        d => format!("You picked {}, but this session is {}. The price-check key may refuse every press.", used.name(), d.name()),
    });
    (status, warning)
}

/// Settings → Price check number boxes, and History's Clear line.
const COPY_DELAY: &str = "Copy delay (ms)";
const RELAX_SEARCH: &str = "Loosen a search that finds nothing";
const PRICE_REFRESH: &str = "Currency prices refresh (min)";
const SAVED_SEARCHES: &str = "Saved searches";

/// A number box that saves as soon as a number is typed or stepped (held
/// to `min..=max`). The keyboard reaches it while Settings is open.
fn number_box(value: f64, min: f64, max: f64, step: f64, on: Rc<dyn Fn(i64)>) -> gtk4::SpinButton {
    let spin = gtk4::SpinButton::with_range(min, max, step);
    spin.set_value(value);
    spin.set_numeric(true);
    spin.set_update_policy(gtk4::SpinButtonUpdatePolicy::IfValid);
    {
        let on = on.clone();
        spin.connect_changed(move |s| {
            if let Ok(n) = s.text().trim().parse::<i64>() {
                on(n.clamp(min as i64, max as i64));
            }
        });
    }
    spin.connect_value_changed(move |s| on(s.value() as i64));
    spin.set_hexpand(true);
    spin.set_halign(gtk4::Align::End);
    spin.set_valign(gtk4::Align::Center);
    spin
}

/// Settings → General: where the panel opens.
const PANEL_HOME: &str = "Default panel position";
const ITEM_PICTURES: &str = "Item pictures";
const THEME: &str = "Theme";
const LOOT_FILTER: &str = "Loot filter";
const USER_THEME: &str = "Theme file";
/// Settings entries marked "Experimental" beside their name (2026-12-30): sale notices can arrive late, and loot-filter themes are
/// only tested with a few filters.
const EXPERIMENTAL: &[&str] = &[NOTIFY_SALES, LOOT_FILTER];

/// The small dimmed "Experimental" word, as the first install guide shows
/// it on the trade account card.
fn experimental_tag() -> Label {
    let tag = Label::new(Some("Experimental"));
    tag.add_css_class("dim");
    tag.set_valign(gtk4::Align::Center);
    tag
}

/// The one setting that works already: shown as an on/off switch.
const REMEMBER_SIZE: &str = "Remember window size";
const SHOW_MARKET: &str = "Show Market button";
const STARTED_NOTICE: &str = "Show a notice at start";
const FIRST_INSTALL: &str = "First install guide";
const SHOW_HISTORY: &str = "Show History button";

thread_local! {
    /// Applies Settings → Window's Show Market / Show History switches to
    /// the panel's buttons (set when the panel is built).
    static DECLUTTER: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Hide or show the Market and History buttons per the saved switches. A
/// hidden button's drawer is closed, so it can't be left open with no way
/// to close it. The league name stays centred (its row centres it).
/// The point (window coordinates) is over a text box, or inside one.
fn over_text_box(w: &Window, x: f64, y: f64) -> bool {
    let mut at = w.pick(x, y, gtk4::PickFlags::DEFAULT);
    while let Some(widget) = at {
        if widget.dynamic_cast_ref::<gtk4::Editable>().is_some() || widget.is::<gtk4::TextView>() {
            return true;
        }
        at = widget.parent();
    }
    false
}

pub(crate) fn apply_declutter() {
    if let Some(f) = DECLUTTER.with(|d| d.borrow().clone()) {
        f();
    }
}
const REMEMBER_SIDE: &str = "Reopen side panels";
const REMEMBER_MARKET: &str = "Remember the Market's view";
const REMEMBER_FOLDERS: &str = "Remember open History folders";
const REMEMBER_SEARCHES: &str = "Remember open searches";
const OPEN_LATEST: &str = "Open the latest item's folder";
const MIDDLE_CLOSE: &str = "Middle-click to close";
const MARKET_START: &str = "Start on";
const MARKET_PRICES: &str = "Show prices in";
const MARKET_ROWS: &str = "Rows per list";
const MARKET_THRESHOLD: &str = "Movers threshold";
const CLEAR_WATCHLIST: &str = "Watchlist";
/// Settings → Market: folders, order and sorting for the Watchlist.
const WATCH_ORGANIZE: &str = "Organize Watchlist";
/// Working setting: a number stepper.
const HISTORY_SIZE: &str = "Searches to keep";
/// Working: when GGG's lists were last checked, plus an Update now button.
const MOD_LIST: &str = "GGG mod list";
/// A button that copies the update command, while a newer version is out.
const APP_UPDATES: &str = "Exiled Overlay updates";
/// Working setting: a slider (shared with the panel's bottom-left one).
const OPACITY: &str = "Opacity";
/// The faintest the panel may be, in percent (2026-11-18: never
/// below 20%, so it can't be made invisible).
pub const MIN_OPACITY: u8 = 20;

/// A saved opacity, held to 20–100 (unset = fully solid).
pub fn opacity_percent(saved: Option<u8>) -> u8 {
    saved.unwrap_or(100).clamp(MIN_OPACITY, 100)
}

/// Section names, in list order.
pub fn settings_sections_names() -> Vec<&'static str> {
    // Most-used first, housekeeping last (2026-11-20).
    vec![
        "General", "Window", "Price check", "Market", "History", "Key binds", "Trade account", "Appearance", "Notifications", "Storage", "Startup",
        "Updates", "About",
    ]
}

/// Every section and its lines, from the current config. A session cookie
/// is only ever shown as set / not set — never its value.
pub fn settings_sections(cfg: &crate::config::Config, saved_searches: usize) -> Vec<(&'static str, Vec<SettingLine>)> {
    let line = |name: &'static str, value: String, note: &str| SettingLine { name, value, note: note.to_string() };
    let names = settings_sections_names();
    let on_off = |b: bool| if b { "on".to_string() } else { "off".to_string() };
    let mut sections = vec![
        ("General", vec![
            line(DESKTOP, crate::desktop::choice().word().into(), ""),
            line(LEAGUE, cfg.league.clone(), "The league prices come from. The same switch as the ▾ next to the league name on the panel; changing either changes both."),
            line(MONITOR, cfg.monitor.to_string(), "Where the panel opens. Auto follows the monitor the game is on, at each price check."),
            line(
                PANEL_HOME,
                Home::from_config(cfg.panel_home.as_deref()).word().into(),
                "Where the panel opens. Drag the title bar to move it; closing puts it back here.",
            ),
        ]),
        // Window (2026-11-20): what the overlay shows, and what it
        // remembers between opens.
        ("Window", vec![
            line(SHOW_MARKET, on_off(cfg.show_market), "Off hides the Market button and closes the Market. For a panel that only checks prices."),
            line(SHOW_HISTORY, on_off(cfg.show_history), "Off hides the History button and closes History. Your searches are still saved, so turning it back on shows them."),
            line(REMEMBER_SIZE, on_off(cfg.remember_size), "On: the panel keeps the size you give it. Off: closing it puts it back to the built-in size."),
            line(REMEMBER_SIDE, on_off(cfg.remember_side_panel), "If History or the Market was open when you closed the panel, it opens again with it."),
            line(REMEMBER_MARKET, on_off(cfg.remember_market_view), "The Market opens on the tab and group you last used (when Market → Start on is \"Last used\")."),
            line(REMEMBER_FOLDERS, on_off(cfg.remember_history_folders), "History folders you opened stay open next time."),
            line(MIDDLE_CLOSE, on_off(cfg.middle_click_close), "A middle click anywhere on the panel closes it, like Ctrl+Alt+x. No need to click the panel first, and the game keeps the keyboard. Inside a text box a middle click still pastes."),
        ]),
        ("Market", vec![
            line(
                MARKET_START,
                cfg.market_start.clone().unwrap_or_else(|| "last".into()),
                "The tab the Market opens on. Last used picks up where you left off.",
            ),
            line(
                MARKET_PRICES,
                crate::market::PriceUnit::from_config(cfg).word().into(),
                "Automatic shows divines, or exalted for anything under 1 div. Or pick one currency for every price.",
            ),
            line(MARKET_ROWS, crate::market::top_n(cfg).to_string(), "How many items Movers and Busiest list."),
            line(
                MARKET_THRESHOLD,
                cfg.market_threshold.clone().unwrap_or_else(|| "1".into()),
                "Movers only count items with at least this much traded over 7 days. A big swing on a few sales isn't a trend.",
            ),
            line(CLEAR_WATCHLIST, format!("{} starred", crate::market::load_watch().len()), "Your starred items. Clear removes them all (click twice to be sure)."),
            line(
                WATCH_ORGANIZE,
                String::new(),
                "Tiers of one item share a folder by themselves (Chaos holds Chaos Orb, Greater and Perfect). Rename a folder, move items between folders, or make your own. ▲ ▼ set your own order.",
            ),
        ]),
        ("Price check", vec![
            line(COPY_DELAY, cfg.inject_delay_ms.to_string(), "Milliseconds the overlay waits before pressing the copy keys, so your price-check keys are let go first. 0 to 1000. Raise it if a price check sometimes says there's no item on the clipboard."),
            line(PRICE_REFRESH, cfg.refresh_minutes.to_string(), "Minutes before poe.ninja currency prices are fetched again. 5 to 240."),
            line(
                RELAX_SEARCH,
                on_off(cfg.relax_search),
                "On: when your filters find no listings, the overlay searches again with your min and max numbers dropped, then the base type alone, and says how far it went (up to 3 searches per press). Off: only your filters are searched; nothing found shows ZERO, and each press uses fewer of GGG's requests.",
            ),
        ]),
        // Key binds: its own page (keybinds_ui.rs), record and apply.
        ("Key binds", vec![]),
        ("Trade account", vec![
            line(
                TRADE_COOKIE,
                crate::session::status_word(crate::session::present(cfg)),
                "Experimental. Optional: the overlay searches anonymously by default. With your pathofexile.com session cookie, GGG gives logged-in trade limits (about double). It's kept in a private file only you can read, and never shown or logged. Treat it like a password: never share it. Logging out of pathofexile.com ends it.",
            ),
        ]),
        ("History", vec![
            line(
                OPEN_LATEST,
                on_off(cfg.history_open_latest),
                "After each search, History opens that item's folder, so its earlier searches are right there. The previous item's folder closes; other folders you opened stay open.",
            ),
            line(
                REMEMBER_SEARCHES,
                on_off(cfg.remember_history_searches),
                "Searches you opened inside a History folder stay open next time (the folder itself opens if \"Remember open History folders\" is on).",
            ),
            line(
                HISTORY_SIZE,
                cfg.history_size.unwrap_or(crate::history::DEFAULT_CAPACITY).to_string(),
                "10 to 1000; the file never passes 5 MB. Lowering it drops your oldest searches the next time a search is saved.",
            ),
            line(
                SAVED_SEARCHES,
                format!("{saved_searches} of {}", cfg.history_size.unwrap_or(crate::history::DEFAULT_CAPACITY)),
                "Kept on this computer only, in folders by item. Clear deletes them all (also the red trash icon at the top of History).",
            ),
        ]),
        // Notifications (2026-11-21): key bind and trade account
        // notices on by default (they rescue a user when something went
        // wrong); Market alerts off.
        ("Notifications", vec![
            line(NOTIFY_ALL, on_off(cfg.notify_all), "Off: the overlay shows no desktop notifications at all. The test below still works."),
            line(NOTIFY_KEYBINDS, on_off(cfg.notify_keybinds), "A new key saved, a key change undone because it wasn't confirmed, or another program using one of the overlay's keys. Click one to open Key binds."),
            line(NOTIFY_TRADE, on_off(cfg.notify_trade_account), "Your POESESSID stopped working, so searches are anonymous again. Click it to open Trade account."),
            line(NOTIFY_MARKET, on_off(cfg.notify_market_alerts), "An alert when an item you starred (★) in the Market has moved over 7 days. Only while this is on, the overlay checks poe.ninja (never GGG's trade site) about every 30 minutes, even with the panel closed. Nothing starred: no checks."),
            line(MARKET_ALERT_PCT, cfg.market_alert_pct.unwrap_or(25).to_string(), "How big a move (over 7 days) earns an alert."),
            line(
                NOTIFY_SALES,
                on_off(cfg.notify_sales),
                if crate::session::present(cfg) {
                    "A notice when something you listed sells while the game is closed. Only while this is on, the overlay asks the trade site for your own sales: once when the game closes, then about every 18 minutes until you play again (10 times in 3 hours at most, within GGG's limit). Never while the game is running: you'll see sales in game."
                } else {
                    "Needs your POESESSID: add it in Trade account first. Then the overlay can tell you when something you listed sells while the game is closed."
                },
            ),
            line(
                TEST_NOTIFY,
                String::new(),
                "Sends a sample notice, to check your desktop shows notifications. Market: click it to open the Market on Divine Orb. Sale: click it to open History on your sales. Both work like the real ones.",
            ),
        ]),
        ("Startup", vec![
            line(TRAY_ICON, if cfg.tray_icon { "on".into() } else { "off".into() }, "An icon in your desktop's tray: click it to open the panel; right-click for Open, Settings and Quit. It never starts the overlay with the desktop."),
            line(STARTED_NOTICE, on_off(cfg.show_started_notice), "A small window at the top of the screen for about three seconds when the overlay starts, so you know it's running. A click closes it early."),
            line(FIRST_INSTALL, String::new(), "The short guide from the first run: league, keys, panel, trade account, notifications and theme. Finishing it opens the panel."),
        ]),
        ("Appearance", vec![
            line(
                THEME,
                cfg.theme.clone().unwrap_or_else(|| "system".into()),
                "System follows your desktop's colours, or bring your own: a loot filter or a theme file. Below them: Theme Zero, Light, Dark, Wraeclast and nine endgame themes.",
            ),
            line(
                LOOT_FILTER,
                cfg.theme_filter.clone().unwrap_or_default(),
                &format!(
                    "Put .filter files in {}. Picking one applies it. Read only, never shared.",
                    crate::theme::filters_dir().display()
                ),
            ),
            line(
                USER_THEME,
                cfg.theme_user.clone().unwrap_or_default(),
                &format!("Your own theme: put a .toml file in {}. Picking one applies it.", crate::theme::themes_dir().display()),
            ),
            line(OPACITY, format!("{}%", opacity_percent(cfg.opacity)), "20 to 100%, so the panel never disappears."),
        ]),
        ("Storage", {
            let d = crate::storage::measure();
            use crate::storage::mb;
            vec![
                line(
                    "On disk",
                    mb(d.total()),
                    &format!(
                        "Program {} · currency pictures {} · item pictures {} · GGG's lists {} · settings and History {}.",
                        mb(d.program), mb(d.currency_pictures), mb(d.item_pictures), mb(d.lists_and_other_cache), mb(d.settings_and_history)
                    ),
                ),
                line(
                    FETCH_PICTURES,
                    if cfg.skip_item_pictures { "off".into() } else { "on".into() },
                    "On: an item's picture is saved whenever it shows up in your search results, so the next price check shows it at once. Off: no pictures are downloaded.",
                ),
                line(
                    ITEM_PICTURES,
                    format!("{} saved · {}", d.item_picture_count, mb(d.item_pictures)),
                    "Kept until you delete them. Deleting frees the room; with fetching on, pictures come back as items show up in results.",
                ),
            ]
        }),
        ("Updates", vec![
            line(
                MOD_LIST,
                crate::lists::status_text(),
                "GGG's lists of mods, item names and item types. Checked by themselves every day, and when an item has a line or type the overlay doesn't know (at most hourly). An unchanged list is left alone.",
            ),
            line(
                APP_UPDATES,
                match crate::app_update::available() {
                    Some(v) => format!("version {} → {v}", crate::app_update::running()),
                    None => format!("version {}", crate::app_update::running()),
                },
                &crate::app_update::settings_note(),
            ),
        ]),
        ("About", vec![
            line("Exiled Overlay", format!("version {}", env!("CARGO_PKG_VERSION")), "Working name."),
            line("Prices from", "poe.ninja and GGG's trade site".into(), "Not affiliated with Grinding Gear Games."),
        ]),
    ];
    sections.sort_by_key(|(n, _)| names.iter().position(|x| x == n).unwrap_or(usize::MAX));
    sections
}

/// The card at the top or bottom end of the Settings page on show (the
/// page heading or the last child if a page has no cards box).
fn settings_end_card(pages: &gtk4::Stack, last: bool) -> Option<gtk4::Widget> {
    // The page box, inside its own scroller (and the scroller's viewport).
    let mut page = pages.visible_child()?;
    while let Some(inner) = page.downcast_ref::<ScrolledWindow>().and_then(|s| s.child()).or_else(|| page.downcast_ref::<gtk4::Viewport>().and_then(|v| v.child())) {
        page = inner;
    }
    let mut child = page.first_child();
    let mut cards = None;
    while let Some(c) = child {
        if c.has_css_class("settings-cards") {
            cards = Some(c.clone());
        }
        child = c.next_sibling();
    }
    let holder = cards.unwrap_or(page);
    if last { holder.last_child() } else { holder.first_child() }
}

/// Settings' top and bottom shadows follow the scroll: each is as strong
/// as the share of the card at that end still out of view, so it fades as
/// that card comes in, and is gone when nothing is past the edge (like the
/// price list's, `ResultsCard::shade_follows_last_row`).
fn settings_shades_follow(pages: &gtk4::Stack, top: &gtk4::Box, bottom: &gtk4::Box) {
    // Each page has its own scroller; the shades follow the one on screen.
    let follow: Rc<dyn Fn()> = {
        let (pages, top, bottom) = (pages.clone(), top.clone(), bottom.clone());
        Rc::new(move || {
            let Some(adj) = pages.visible_child().and_downcast::<ScrolledWindow>().map(|s| s.vadjustment()) else { return };
            let below = adj.upper() - (adj.value() + adj.page_size());
            let last = settings_end_card(&pages, true).map_or(0, |c| c.height());
            bottom.set_opacity(shade_strength(below, last));
            let first = settings_end_card(&pages, false).map_or(0, |c| c.height());
            top.set_opacity(shade_strength(adj.value(), first));
        })
    };
    SETTINGS_SHADES.with(|s| *s.borrow_mut() = Some(follow.clone()));
    pages.connect_visible_child_notify(move |_| follow());
}

/// Update Settings' shades now (a page scrolled or changed size).
fn settings_shades_now() {
    if let Some(f) = SETTINGS_SHADES.with(|s| s.borrow().clone()) {
        f();
    }
}

thread_local! {
    /// Settings' shade update, for each page's scroller to call.
    static SETTINGS_SHADES: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Rebuild the settings list and pages with current values.
/// A warning card: the settings file has a problem (`config::problem`).
fn settings_problem_card(problem: &str) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    card.add_css_class("setting-card");
    let head = Label::new(None);
    head.set_xalign(0.0);
    head.set_markup(&format!(
        "<b><span foreground=\"{}\">⚠ Your settings file has a problem</span></b>",
        crate::theme::hex("warning")
    ));
    card.append(&head);
    let body = Label::new(Some(problem));
    body.set_xalign(0.0);
    body.set_wrap(true);
    body.set_max_width_chars(1);
    body.set_hexpand(true);
    card.append(&body);
    card
}

fn fill_settings(
    list: &gtk4::ListBox,
    pages: &gtk4::Stack,
    cfg: &crate::config::Config,
    saved: usize,
    on_remember: Rc<dyn Fn(bool)>,
    on_history_size: Rc<dyn Fn(usize)>,
    on_home: Rc<dyn Fn(Home)>,
    on_clear: Rc<dyn Fn()>,
    leagues: (Vec<String>, Rc<dyn Fn(usize)>),
    opacity: &gtk4::Adjustment,
) {
    let keep = pages.visible_child_name().map(|n| n.to_string());
    list.remove_all();
    while let Some(c) = pages.first_child() {
        pages.remove(&c);
    }
    for (name, lines) in settings_sections(cfg, saved) {
        let l = Label::new(Some(name));
        l.set_xalign(0.0);
        section_label(&l, name);
        list.append(&l);

        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let head = Label::new(Some(name));
        head.set_xalign(0.0);
        head.add_css_class("settings-page-head");
        page.append(&head);
        if name == "Key binds" {
            page.append(&crate::keybinds_ui::page());
        }
        // The settings file has a problem: say which line, at the top of
        // General (the start-up notification opens here).
        if name == "General" {
            if let Some(problem) = crate::config::problem() {
                page.append(&settings_problem_card(&problem));
            }
        }
        // One card per row (2026-11-20: two columns were tried;
        // one reads easier, and the second column ran off the edge).
        let cards = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        cards.add_css_class("settings-cards"); // the shadows find the end cards here
        page.append(&cards);
        let place_card = |row: &gtk4::Box| cards.append(row);
        for sl in lines {
            if sl.name == WATCH_ORGANIZE {
                place_card(&watch_organizer_card(&sl.note));
                continue;
            }
            let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            row.add_css_class("setting-card");
            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let n = Label::new(Some(sl.name));
            n.set_xalign(0.0);
            n.add_css_class("setting-name");
            top.append(&n);
            if EXPERIMENTAL.contains(&sl.name) {
                top.append(&experimental_tag());
            }
            if sl.name == TRADE_COOKIE {
                // Status ("set" / "not set" / accepted or not), never the value.
                let status = Label::new(Some(&sl.value));
                status.add_css_class("setting-value");
                status.set_hexpand(true);
                status.set_xalign(1.0);
                show_cookie_status(&status, sl.value != "not set");
                top.append(&status);
                {
                    // Kept current while Settings is open: a search can
                    // change the answer (accepted / no longer accepted).
                    let weak = status.downgrade();
                    glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
                        let Some(l) = weak.upgrade() else { return glib::ControlFlow::Break };
                        if !l.is_mapped() {
                            return glib::ControlFlow::Continue; // Settings not on screen
                        }
                        let has = crate::session::present(&crate::config::load());
                        show_cookie_status(&l, has);
                        glib::ControlFlow::Continue
                    });
                }
                row.append(&top);
                let note = Label::new(Some(sl.note.as_str()));
                note.set_xalign(0.0);
                note.set_wrap(true);
                note.set_max_width_chars(1);
                note.set_hexpand(true);
                note.add_css_class("dim");
                row.append(&note);
                // Masked box: what's typed or pasted is never shown.
                let entry = gtk4::PasswordEntry::new();
                entry.set_show_peek_icon(false);
                entry.set_placeholder_text(Some("Paste your POESESSID"));
                entry.set_hexpand(true);
                let save = Button::with_label("Save");
                let remove = Button::with_label("Remove");
                remove.set_sensitive(sl.value != "not set");
                let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                bar.append(&entry);
                bar.append(&save);
                bar.append(&remove);
                row.append(&bar);
                // Where to find the cookie: the first install guide's words.
                let guide = Label::new(Some(crate::session::COOKIE_GUIDE));
                guide.set_xalign(0.0);
                guide.set_wrap(true);
                guide.set_max_width_chars(1);
                guide.set_hexpand(true);
                guide.add_css_class("dim");
                row.append(&guide);
                let said = Label::new(None);
                said.set_xalign(0.0);
                said.set_wrap(true);
                said.set_max_width_chars(1);
                said.set_hexpand(true);
                said.add_css_class("dim");
                row.append(&said);
                {
                    let (entry, status, said, remove) = (entry.clone(), status.clone(), said.clone(), remove.clone());
                    save.connect_clicked(move |_| {
                        let typed = entry.text().to_string();
                        entry.set_text(""); // never left sitting in the box
                        match crate::session::clean(&typed).map_err(str::to_string).and_then(|v| crate::session::save(&v)) {
                            Ok(()) => {
                                show_cookie_status(&status, true);
                                remove.set_sensitive(true);
                                said.set_text("Saved. It's used from your next search. If you copied it, delete it from your clipboard history too.");
                            }
                            Err(e) => said.set_text(&e),
                        }
                    });
                }
                {
                    // Two clicks, like History's Clear.
                    let (status, said) = (status.clone(), said.clone());
                    let armed = Rc::new(Cell::new(false));
                    remove.connect_clicked(move |b| {
                        if !armed.get() {
                            armed.set(true);
                            b.set_label("Click again to remove");
                            let (b2, a2) = (b.clone(), armed.clone());
                            glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                                a2.set(false);
                                b2.set_label("Remove");
                            });
                            return;
                        }
                        armed.set(false);
                        crate::session::remove();
                        b.set_label("Remove");
                        b.set_sensitive(false);
                        show_cookie_status(&status, crate::session::present(&crate::config::load()));
                        said.set_text("Removed. Searches are anonymous again (unless config.toml still has a poesessid line).");
                    });
                }
                place_card(&row);
                continue;
            } else if sl.name == DESKTOP {
                // Automatic, or pinned (2026-12-27). Saved and
                // used at once; a pin that doesn't match the session says
                // so, with a button back to Automatic.
                use crate::desktop::Choice;
                let detected = crate::desktop::detected();
                let choices = desktop_choices(detected);
                let labels: Vec<&str> = choices.iter().map(|c| c.1.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&labels);
                let now = crate::desktop::choice();
                dd.set_selected(choices.iter().position(|c| c.0 == now).unwrap_or(0) as u32);
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                top.append(&dd);
                row.append(&top);
                let status = Label::new(None);
                status.set_xalign(0.0);
                status.set_wrap(true);
                status.set_max_width_chars(1);
                status.set_hexpand(true);
                status.add_css_class("dim");
                row.append(&status);
                let warn = Label::new(None);
                warn.set_xalign(0.0);
                warn.set_wrap(true);
                warn.set_max_width_chars(1);
                warn.set_hexpand(true);
                row.append(&warn);
                let switch = Button::with_label(&format!("Switch to Automatic ({})", detected.name()));
                switch.set_halign(gtk4::Align::End);
                row.append(&switch);
                let show = {
                    let (status, warn, switch) = (status.clone(), warn.clone(), switch.clone());
                    move |c: Choice| {
                        let (s, w) = desktop_words(c, detected);
                        status.set_text(&s);
                        warn.set_visible(w.is_some());
                        switch.set_visible(w.is_some());
                        if let Some(w) = w {
                            warn.set_markup(&format!(
                                "<span foreground=\"{}\">⚠ {}</span>",
                                crate::theme::hex("warning"),
                                glib::markup_escape_text(&w)
                            ));
                        }
                    }
                };
                show(now);
                {
                    let show = show.clone();
                    let choices = choices.clone();
                    dd.connect_selected_notify(move |d| {
                        if let Some((c, _)) = choices.get(d.selected() as usize) {
                            crate::desktop::set_choice(*c);
                            show(*c);
                        }
                    });
                }
                {
                    let dd = dd.clone();
                    switch.connect_clicked(move |_| dd.set_selected(0));
                }
                place_card(&row);
                continue;
            } else if sl.name == FIRST_INSTALL {
                let b = Button::with_label("Show again");
                b.set_hexpand(true);
                b.set_halign(gtk4::Align::End);
                b.set_valign(gtk4::Align::Center);
                b.connect_clicked(|_| crate::first_install::show());
                top.append(&b);
            } else if sl.name == SHOW_MARKET || sl.name == SHOW_HISTORY {
                // Settings → Window, declutter: saved and applied at once.
                let key = if sl.name == SHOW_MARKET { "show_market" } else { "show_history" };
                let sw = gtk4::Switch::new();
                sw.set_active(sl.value == "on");
                sw.set_hexpand(true);
                sw.set_halign(gtk4::Align::End);
                sw.set_valign(gtk4::Align::Center);
                sw.connect_active_notify(move |s| {
                    crate::config::save_bool(key, s.is_active());
                    apply_declutter();
                });
                top.append(&sw);
            } else if sl.name == STARTED_NOTICE {
                // Settings → Startup. Saved at once; it takes effect at
                // the next start.
                let sw = gtk4::Switch::new();
                sw.set_active(sl.value == "on");
                sw.set_hexpand(true);
                sw.set_halign(gtk4::Align::End);
                sw.set_valign(gtk4::Align::Center);
                sw.connect_active_notify(|s| crate::config::save_bool("show_started_notice", s.is_active()));
                top.append(&sw);
            } else if [REMEMBER_SIDE, REMEMBER_MARKET, REMEMBER_FOLDERS, REMEMBER_SEARCHES, OPEN_LATEST, RELAX_SEARCH, MIDDLE_CLOSE].contains(&sl.name) {
                // Settings → Window (2026-11-20), and History's
                // switches. Saved at once.
                let key = match sl.name {
                    REMEMBER_SIDE => "remember_side_panel",
                    REMEMBER_MARKET => "remember_market_view",
                    REMEMBER_SEARCHES => "remember_history_searches",
                    OPEN_LATEST => "history_open_latest",
                    RELAX_SEARCH => "relax_search",
                    MIDDLE_CLOSE => "middle_click_close",
                    _ => "remember_history_folders",
                };
                let sw = gtk4::Switch::new();
                sw.set_active(sl.value == "on");
                sw.set_hexpand(true);
                sw.set_halign(gtk4::Align::End);
                sw.set_valign(gtk4::Align::Center);
                sw.connect_active_notify(move |s| crate::config::save_bool(key, s.is_active()));
                top.append(&sw);
            } else if sl.name == MARKET_START || sl.name == MARKET_PRICES || sl.name == MARKET_ROWS || sl.name == MARKET_THRESHOLD {
                // Settings → Market (2026-11-20): (word saved, label).
                let choices: Vec<(String, String)> = match sl.name {
                    MARKET_START => std::iter::once(("last".to_string(), "Last used".to_string()))
                        .chain(crate::market::View::ALL.iter().map(|v| (v.word().to_string(), v.label().to_string())))
                        .collect(),
                    MARKET_PRICES => crate::market::PriceUnit::ALL.iter().map(|u| (u.word().to_string(), u.label().to_string())).collect(),
                    MARKET_ROWS => crate::market::ROW_CHOICES.iter().map(|n| (n.to_string(), format!("{n} rows"))).collect(),
                    _ => crate::market::THRESHOLDS.iter().map(|t| (t.0.to_string(), t.2.to_string())).collect(),
                };
                let labels: Vec<&str> = choices.iter().map(|c| c.1.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&labels);
                dd.set_selected(choices.iter().position(|c| c.0 == sl.value).unwrap_or(0) as u32);
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                let name = sl.name;
                dd.connect_selected_notify(move |d| {
                    let Some((word, _)) = choices.get(d.selected() as usize) else { return };
                    match name {
                        MARKET_START => crate::config::save_word("market_start", word),
                        MARKET_PRICES => crate::config::save_word("market_prices", word),
                        MARKET_ROWS => crate::config::save_numbers(&[("market_rows", word.parse().unwrap_or(15))]),
                        _ => crate::config::save_word("market_threshold", word),
                    }
                });
                top.append(&dd);
            } else if sl.name == CLEAR_WATCHLIST {
                // "N starred" and a Clear that asks for a second click.
                let v = Label::new(Some(&sl.value));
                v.set_hexpand(true);
                v.set_xalign(1.0);
                v.add_css_class("setting-value");
                let b = Button::with_label("Clear");
                b.set_valign(gtk4::Align::Center);
                b.set_sensitive(!sl.value.starts_with("0 "));
                let armed = Rc::new(Cell::new(false));
                let v2 = v.clone();
                b.connect_clicked(move |b| {
                    if !armed.get() {
                        armed.set(true);
                        b.set_label("Click again to clear");
                        let (b2, a2) = (b.clone(), armed.clone());
                        glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                            if a2.replace(false) {
                                b2.set_label("Clear");
                            }
                        });
                        return;
                    }
                    armed.set(false);
                    crate::market::clear_watch();
                    watch_changed();
                    v2.set_text("0 starred");
                    b.set_label("Cleared");
                    b.set_sensitive(false);
                });
                top.append(&v);
                top.append(&b);
            } else if sl.name == TRAY_ICON {
                let sw = gtk4::Switch::new();
                sw.set_active(sl.value == "on");
                sw.set_hexpand(true);
                sw.set_halign(gtk4::Align::End);
                sw.set_valign(gtk4::Align::Center);
                sw.connect_active_notify(|s| {
                    crate::config::save_bool("tray_icon", s.is_active());
                    crate::tray::set_enabled(s.is_active());
                });
                top.append(&sw);
            } else if [NOTIFY_ALL, NOTIFY_KEYBINDS, NOTIFY_TRADE, NOTIFY_MARKET, NOTIFY_SALES].contains(&sl.name) {
                // Settings → Notifications switches. Saved at once.
                let key = match sl.name {
                    NOTIFY_ALL => "notify_all",
                    NOTIFY_KEYBINDS => "notify_keybinds",
                    NOTIFY_TRADE => "notify_trade_account",
                    NOTIFY_SALES => "notify_sales",
                    _ => "notify_market_alerts",
                };
                let sw = gtk4::Switch::new();
                sw.set_active(sl.value == "on");
                // Sales notices need a POESESSID: greyed until there is one
                // (its note says why).
                if sl.name == NOTIFY_SALES && !crate::session::present(cfg) {
                    sw.set_sensitive(false);
                }
                sw.set_hexpand(true);
                sw.set_halign(gtk4::Align::End);
                sw.set_valign(gtk4::Align::Center);
                sw.connect_active_notify(move |s| crate::config::save_bool(key, s.is_active()));
                top.append(&sw);
            } else if sl.name == THEME {
                // Settings → Appearance → Theme (2026-11-21).
                let labels: Vec<&str> = crate::theme::CHOICES.iter().map(|c| c.1).collect();
                let dd = gtk4::DropDown::from_strings(&labels);
                dd.set_selected(crate::theme::CHOICES.iter().position(|c| c.0 == sl.value).unwrap_or(0) as u32);
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                dd.connect_selected_notify(|d| {
                    if let Some((word, _)) = crate::theme::CHOICES.get(d.selected() as usize) {
                        crate::config::save_word("theme", word);
                        crate::theme::refresh();
                    }
                });
                top.append(&dd);
            } else if sl.name == LOOT_FILTER {
                // Settings → Appearance → Loot filter (2026-11-21:
                // a dropdown — the list with buttons was too noisy). Picking
                // a filter applies it, like the Theme dropdown. The folder is
                // re-read each time Settings opens.
                let names = crate::theme::list_filters();
                let labels: Vec<String> = if names.is_empty() {
                    vec!["No filters in the folder".to_string()]
                } else {
                    names.iter().map(|n| n.trim_end_matches(".filter").to_string()).collect()
                };
                let refs: Vec<&str> = labels.iter().map(|l| l.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&refs);
                dd.set_sensitive(!names.is_empty());
                // Nothing chosen yet: show no selection, so opening Settings
                // never applies a filter by itself.
                dd.set_selected(names.iter().position(|n| *n == sl.value).map_or(gtk4::INVALID_LIST_POSITION, |i| i as u32));
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                dd.connect_selected_notify(move |d| {
                    let Some(name) = names.get(d.selected() as usize) else { return };
                    crate::config::save_text("theme_filter", name);
                    crate::config::save_word("theme", "filter");
                    crate::theme::forget_filter();
                    crate::theme::refresh();
                });
                let open = gtk4::Button::from_icon_name("folder-open-symbolic");
                open.set_tooltip_text(Some("Open the filters folder"));
                open.set_valign(gtk4::Align::Center);
                open.connect_clicked(|_| {
                    let _ = std::process::Command::new("xdg-open").arg(crate::theme::filters_dir()).spawn();
                });
                top.append(&dd);
                top.append(&open);
                row.append(&top);
                let note = Label::new(Some(sl.note.as_str()));
                note.set_xalign(0.0);
                note.set_wrap(true);
                note.set_max_width_chars(1);
                note.set_hexpand(true);
                note.add_css_class("dim");
                row.append(&note);
                for n in crate::theme::filter_notes() {
                    let l = Label::new(Some(&format!("⚠ {n}")));
                    l.set_xalign(0.0);
                    l.set_wrap(true);
                    l.set_max_width_chars(1);
                    l.add_css_class("cookie-refused");
                    row.append(&l);
                }
                place_card(&row);
                continue;
            } else if sl.name == USER_THEME {
                // Settings → Appearance → Theme file (2026-11-21): like the loot-filter dropdown. Picking one
                // applies it; problems show below in plain words.
                let names = crate::theme::list_user_themes();
                let labels: Vec<String> = if names.is_empty() {
                    vec!["No theme files in the folder".to_string()]
                } else {
                    names.iter().map(|n| n.trim_end_matches(".toml").to_string()).collect()
                };
                let refs: Vec<&str> = labels.iter().map(|l| l.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&refs);
                dd.set_sensitive(!names.is_empty());
                dd.set_selected(names.iter().position(|n| *n == sl.value).map_or(gtk4::INVALID_LIST_POSITION, |i| i as u32));
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                dd.connect_selected_notify(move |d| {
                    let Some(name) = names.get(d.selected() as usize) else { return };
                    crate::config::save_text("theme_user", name);
                    crate::config::save_word("theme", "user");
                    crate::theme::refresh();
                });
                let open = gtk4::Button::from_icon_name("folder-open-symbolic");
                open.set_tooltip_text(Some("Open the themes folder"));
                open.set_valign(gtk4::Align::Center);
                open.connect_clicked(|_| {
                    let _ = std::process::Command::new("xdg-open").arg(crate::theme::themes_dir()).spawn();
                });
                top.append(&dd);
                top.append(&open);
                row.append(&top);
                let note = Label::new(Some(sl.note.as_str()));
                note.set_xalign(0.0);
                note.set_wrap(true);
                note.set_max_width_chars(1);
                note.set_hexpand(true);
                note.add_css_class("dim");
                row.append(&note);
                for n in crate::theme::user_theme_notes() {
                    let l = Label::new(Some(&format!("⚠ {n}")));
                    l.set_xalign(0.0);
                    l.set_wrap(true);
                    l.set_max_width_chars(1);
                    l.add_css_class("cookie-refused");
                    row.append(&l);
                }
                place_card(&row);
                continue;
            } else if sl.name == MARKET_ALERT_PCT {
                let labels: Vec<String> = ALERT_PCTS.iter().map(|p| format!("{p}% or more")).collect();
                let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&refs);
                dd.set_selected(ALERT_PCTS.iter().position(|p| p.to_string() == sl.value).unwrap_or(1) as u32);
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                dd.connect_selected_notify(|d| {
                    if let Some(p) = ALERT_PCTS.get(d.selected() as usize) {
                        crate::config::save_numbers(&[("market_alert_pct", *p)]);
                    }
                });
                top.append(&dd);
            } else if sl.name == TEST_NOTIFY {
                let pair = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                pair.set_hexpand(true);
                pair.set_halign(gtk4::Align::End);
                pair.set_valign(gtk4::Align::Center);
                let samples: [(&str, &str, &str, String); 2] = [
                    (
                        "Market",
                        "Divine Orb up 25% this week (test)",
                        "Test notification from Exiled Overlay. Click to see Divine Orb in your Market.",
                        crate::notify::market_link("Divine Orb"),
                    ),
                    (
                        "Sale",
                        "Sold: Tempest Ward Clandestine Jacket (test)",
                        "For 1 Exalted Orb. Test notification from Exiled Overlay. Click to see your sales.",
                        crate::notify::SALES_LINK.to_string(),
                    ),
                ];
                for (label, summary, body, link) in samples {
                    let b = Button::with_label(label);
                    b.connect_clicked(move |b| {
                        // The Market test carries the orb's picture, like a real alert.
                        let picture = (label == "Market").then(|| crate::icons::currency_icon("divine").map(|(p, _)| p)).flatten();
                        let ok = crate::notify::send_pictured(summary, body, Some(&link), picture.as_deref());
                        b.set_label(if ok { "Sent" } else { "No service" });
                        let b2 = b.clone();
                        glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || b2.set_label(label));
                    });
                    pair.append(&b);
                }
                top.append(&pair);
            } else if sl.name == MONITOR {
                let mut current = sl.value.clone();
                // A legacy number in config.toml: show the screen it points at.
                let screens = connected_screens();
                if let Ok(i) = current.parse::<usize>() {
                    current = screens.get(i).map(|s| s.0.clone()).unwrap_or_else(|| "auto".into());
                }
                let choices = monitor_choices(&current, &screens);
                let labels: Vec<&str> = choices.iter().map(|c| c.1.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&labels);
                dd.set_selected(choices.iter().position(|c| c.0 == current).unwrap_or(0) as u32);
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                // Saved at once; used at the next price check.
                dd.connect_selected_notify(move |d| {
                    if let Some((word, _)) = choices.get(d.selected() as usize) {
                        crate::config::save_word("monitor", word);
                    }
                });
                top.append(&dd);
            } else if sl.name == LEAGUE && !leagues.0.is_empty() {
                // One source of truth (2026-11-18): this picks
                // the same entry in the panel's league switch, which sends
                // the one league request; the two can never disagree.
                let names: Vec<&str> = leagues.0.iter().map(|s| s.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&names);
                dd.set_selected(leagues.0.iter().position(|l| *l == sl.value).unwrap_or(0) as u32);
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                let cb = leagues.1.clone();
                dd.connect_selected_notify(move |d| cb(d.selected() as usize));
                top.append(&dd);
            } else if sl.name == COPY_DELAY || sl.name == PRICE_REFRESH {
                let (key, min, max, step) =
                    if sl.name == COPY_DELAY { ("inject_delay_ms", 0.0, 1000.0, 10.0) } else { ("refresh_minutes", 5.0, 240.0, 5.0) };
                let on: Rc<dyn Fn(i64)> = Rc::new(move |n| crate::config::save_numbers(&[(key, n)]));
                top.append(&number_box(sl.value.parse().unwrap_or(min), min, max, step, on));
            } else if sl.name == SAVED_SEARCHES {
                let v = Label::new(Some(&sl.value));
                v.set_hexpand(true);
                v.set_xalign(1.0);
                v.add_css_class("setting-value");
                let b = Button::with_label("Clear");
                b.set_valign(gtk4::Align::Center);
                b.set_tooltip_text(Some("Delete every saved search (all leagues)"));
                let armed = Rc::new(Cell::new(false));
                {
                    let (v, on_clear) = (v.clone(), on_clear.clone());
                    b.connect_clicked(move |b| {
                        // Two clicks, like Delete pictures.
                        if !armed.replace(true) {
                            b.set_label("Click again to clear");
                            let (b2, a2) = (b.clone(), armed.clone());
                            glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                                if a2.replace(false) {
                                    b2.set_label("Clear");
                                }
                            });
                            return;
                        }
                        armed.set(false);
                        on_clear();
                        let cap = v.text().split(" of ").nth(1).map(str::to_string).unwrap_or_default();
                        v.set_text(&format!("0 of {cap}"));
                        b.set_label("Clear");
                    });
                }
                top.append(&v);
                top.append(&b);
            } else if sl.name == PANEL_HOME {
                let labels: Vec<&str> = Home::ALL.iter().map(|h| h.label()).collect();
                let dd = gtk4::DropDown::from_strings(&labels);
                let now = Home::ALL.iter().position(|h| h.word() == sl.value).unwrap_or(1);
                dd.set_selected(now as u32);
                dd.set_hexpand(true);
                dd.set_halign(gtk4::Align::End);
                dd.set_valign(gtk4::Align::Center);
                let cb = on_home.clone();
                dd.connect_selected_notify(move |d| {
                    if let Some(h) = Home::ALL.get(d.selected() as usize) {
                        cb(*h);
                    }
                });
                top.append(&dd);
            } else if sl.name == FETCH_PICTURES {
                let sw = gtk4::Switch::new();
                sw.set_active(sl.value == "on");
                sw.set_hexpand(true);
                sw.set_halign(gtk4::Align::End);
                sw.set_valign(gtk4::Align::Center);
                sw.connect_active_notify(|s| crate::config::save_bool("skip_item_pictures", !s.is_active()));
                top.append(&sw);
            } else if sl.name == ITEM_PICTURES {
                let v = Label::new(Some(&sl.value));
                v.set_hexpand(true);
                v.set_xalign(1.0);
                v.add_css_class("setting-value");
                // Two clicks to delete, so a stray click loses nothing.
                let b = Button::with_label("Delete");
                b.set_valign(gtk4::Align::Center);
                b.set_tooltip_text(Some("Delete every saved item picture (currency pictures stay)"));
                let armed = Rc::new(Cell::new(false));
                {
                    let v = v.clone();
                    b.connect_clicked(move |b| {
                        if !armed.replace(true) {
                            b.set_label("Click again to delete");
                            let (b2, a2) = (b.clone(), armed.clone());
                            glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                                if a2.replace(false) {
                                    b2.set_label("Delete");
                                }
                            });
                            return;
                        }
                        armed.set(false);
                        let n = crate::icons::delete_item_pictures();
                        v.set_text(&format!("deleted {n} · 0 KB"));
                        b.set_label("Delete");
                    });
                }
                top.append(&v);
                top.append(&b);
            } else if sl.name == REMEMBER_SIZE {
                let sw = gtk4::Switch::new();
                sw.set_active(sl.value == "on");
                sw.set_hexpand(true);
                sw.set_halign(gtk4::Align::End);
                sw.set_valign(gtk4::Align::Center);
                let cb = on_remember.clone();
                sw.connect_active_notify(move |s| cb(s.is_active()));
                top.append(&sw);
            } else if sl.name == OPACITY {
                // The same adjustment as the bottom-left slider.
                let scale = gtk4::Scale::new(gtk4::Orientation::Horizontal, Some(opacity));
                scale.set_draw_value(true);
                scale.set_value_pos(gtk4::PositionType::Right);
                scale.set_digits(0);
                scale.set_format_value_func(|_, v| format!("{}%", v.round()));
                scale.set_size_request(200, -1);
                scale.set_hexpand(true);
                scale.set_halign(gtk4::Align::End);
                top.append(&scale);
            } else if sl.name == APP_UPDATES && crate::app_update::available().is_some() {
                let v = Label::new(Some(&sl.value));
                v.set_hexpand(true);
                v.set_xalign(1.0);
                v.add_css_class("setting-value");
                let b = Button::with_label("Copy update command");
                b.set_valign(gtk4::Align::Center);
                b.set_tooltip_text(Some(&crate::app_update::command(crate::app_update::route())));
                b.connect_clicked(|b| {
                    // wl-copy keeps the text after the overlay is quit.
                    let cmd = crate::app_update::command(crate::app_update::route());
                    let ok = std::process::Command::new("wl-copy").arg("--").arg(cmd).status().is_ok_and(|s| s.success());
                    b.set_label(if ok { "Copied ✓" } else { "Couldn't copy" });
                    let b = b.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || b.set_label("Copy update command"));
                });
                top.append(&v);
                top.append(&b);
            } else if sl.name == MOD_LIST {
                let v = Label::new(Some(&sl.value));
                v.set_hexpand(true);
                v.set_xalign(1.0);
                v.add_css_class("setting-value");
                let b = Button::with_label("Update now");
                b.set_valign(gtk4::Align::Center);
                b.set_tooltip_text(Some("Fetch GGG's latest mod, item-name and item-type lists now"));
                {
                    let v = v.clone();
                    b.connect_clicked(move |b| {
                        b.set_sensitive(false);
                        v.set_text("checking…");
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let _ = tx.send((crate::lists::refresh_mods(), crate::lists::refresh_names(), crate::lists::refresh_types()));
                        });
                        let (v, b) = (v.clone(), b.clone());
                        glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
                            let Ok((mods, names, types)) = rx.try_recv() else { return glib::ControlFlow::Continue };
                            use crate::lists::Outcome::*;
                            let all = [&mods, &names, &types];
                            v.set_text(match () {
                                _ if all.iter().any(|r| r.is_err()) => "couldn't reach GGG — kept the saved lists",
                                _ if all.iter().any(|r| matches!(r, Ok(Updated))) => "updated just now",
                                _ => "no change — checked just now",
                            });
                            b.set_sensitive(true);
                            glib::ControlFlow::Break
                        });
                    });
                }
                top.append(&v);
                top.append(&b);
            } else if sl.name == HISTORY_SIZE {
                let spin = gtk4::SpinButton::with_range(
                    history::MIN_CAPACITY as f64,
                    history::MAX_CAPACITY as f64,
                    10.0,
                );
                spin.set_value(sl.value.parse::<f64>().unwrap_or(history::DEFAULT_CAPACITY as f64));
                spin.set_numeric(true); // digits only
                spin.set_update_policy(gtk4::SpinButtonUpdatePolicy::IfValid);
                // Typed numbers count as soon as they're typed (no Enter
                // needed): anything outside 10–1000 is held to the range.
                {
                    let cb = on_history_size.clone();
                    spin.connect_changed(move |s| {
                        if let Ok(n) = s.text().trim().parse::<usize>() {
                            cb(n.clamp(history::MIN_CAPACITY, history::MAX_CAPACITY));
                        }
                    });
                }
                spin.set_hexpand(true);
                spin.set_halign(gtk4::Align::End);
                spin.set_valign(gtk4::Align::Center);
                let cb = on_history_size.clone();
                spin.connect_value_changed(move |s| cb(s.value() as usize));
                top.append(&spin);
            } else {
                let v = Label::new(Some(&sl.value));
                v.set_xalign(1.0);
                v.set_hexpand(true);
                v.set_wrap(true);
                v.set_max_width_chars(1);
                v.add_css_class("setting-value");
                top.append(&v);
            }
            let note = Label::new(Some(sl.note.as_str()));
            note.set_xalign(0.0);
            note.set_wrap(true);
            // Fill the card's width, wrapping only at its edge.
            note.set_max_width_chars(1);
            note.set_hexpand(true);
            note.add_css_class("dim");
            row.append(&top);
            row.append(&note);
            place_card(&row);
        }
        // Its own scroller (see where the pages are made). Room on the
        // right for the scroll bar (GTK draws it over the content), so it
        // never covers the cards (2026-11-21); cards end 24 px
        // from the edge (22 here + 2 on the view); the bar sits just inside
        // the edge (nudged right).
        page.set_margin_end(22);
        let scroll = ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_child(Some(&page));
        let adj = scroll.vadjustment();
        adj.connect_value_changed(|_| settings_shades_now());
        adj.connect_changed(|_| settings_shades_now());
        pages.add_named(&scroll, Some(name));
    }
    let names = settings_sections_names();
    let idx = keep.and_then(|k| names.iter().position(|n| *n == k)).unwrap_or(0);
    if let Some(row) = list.row_at_index(idx as i32) {
        list.select_row(Some(&row));
    }
}

// ------------------------------------------------- organize watchlist --

thread_local! {
    /// The Market's redraw, so Watchlist changes made in Settings show at once.
    static MARKET_REDRAW: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    /// The organizer's redraw, so Clear empties it at once.
    static ORGANIZER_REDRAW: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// The Watchlist changed: redraw the Market and the organizer.
fn watch_changed() {
    for slot in [&MARKET_REDRAW, &ORGANIZER_REDRAW] {
        if let Some(f) = slot.with(|m| m.borrow().clone()) {
            glib::idle_add_local_once(move || f());
        }
    }
}

/// Settings → Market → Organize Watchlist (2026-11-22): sort
/// choice (A–Z or My order), then each folder and item with its buttons —
/// Rename / ▲ ▼ / ✕ for folders; Move to / ▲ ▼ / ✕ (unstar) for items —
/// and a box to make a new folder. Every change is saved at once.
fn watch_organizer_card(note_text: &str) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    row.add_css_class("setting-card");
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let n = Label::new(Some(WATCH_ORGANIZE));
    n.set_xalign(0.0);
    n.add_css_class("setting-name");
    top.append(&n);
    let sort_dd = gtk4::DropDown::from_strings(&["A–Z", "My order"]);
    sort_dd.set_hexpand(true);
    sort_dd.set_halign(gtk4::Align::End);
    sort_dd.set_valign(gtk4::Align::Center);
    sort_dd.set_tooltip_text(Some("Sort the Watchlist"));
    top.append(&sort_dd);
    let note = Label::new(Some(note_text));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.set_max_width_chars(1);
    note.set_hexpand(true);
    note.add_css_class("dim");
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    body.set_margin_top(6);
    row.append(&top);
    row.append(&note);
    row.append(&body);

    // Each button saves, then redraws through `watch_changed`.
    let syncing = Rc::new(Cell::new(false));
    let redraw: Rc<dyn Fn()> = {
        let (body, sort_dd, syncing) = (body.clone(), sort_dd.clone(), syncing.clone());
        Rc::new(move || {
            while let Some(c) = body.first_child() {
                body.remove(&c);
            }
            let w = crate::watchlist::load();
            syncing.set(true);
            sort_dd.set_selected(if w.sort == crate::watchlist::Sort::Mine { 1 } else { 0 });
            syncing.set(false);
            let name = crate::watchlist::names();
            // Change the Watchlist, save, and redraw everything.
            let change = move |f: Box<dyn Fn(&mut crate::watchlist::Watch, &dyn Fn(&str) -> String)>| {
                let name = crate::watchlist::names();
                crate::watchlist::update(|w| f(w, &name));
                watch_changed();
            };
            let change = Rc::new(change);
            let small_btn = |label: &str, tip: &str| {
                let b = Button::with_label(label);
                b.add_css_class("flat");
                b.set_valign(gtk4::Align::Center);
                b.set_tooltip_text(Some(tip));
                b
            };
            let folders = w.folder_names(&name);
            let entries = w.layout(&name);
            if entries.is_empty() {
                let l = Label::new(Some("Nothing starred yet. Press ★ on any item in the Market."));
                l.set_xalign(0.0);
                l.add_css_class("dim");
                body.append(&l);
            }
            // An item's line: name, Move to, ▲ ▼, ✕.
            let item_line = |id: &str, in_folder: Option<&str>| {
                let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                if in_folder.is_some() {
                    line.set_margin_start(28);
                }
                let icon = gtk4::Image::new();
                icon.set_pixel_size(20);
                if let Some((p, _)) = crate::icons::currency_icon(id) {
                    icon.set_from_file(Some(&p));
                }
                icon.set_size_request(20, 20);
                line.append(&icon);
                let l = Label::new(Some(&name(id)));
                l.set_xalign(0.0);
                l.set_hexpand(true);
                l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                l.set_max_width_chars(1);
                line.append(&l);
                let mut choices = vec![String::new()];
                choices.extend(folders.iter().cloned());
                let labels: Vec<String> = choices.iter().map(|c| if c.is_empty() { "No folder".to_string() } else { c.clone() }).collect();
                let label_refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
                let dd = gtk4::DropDown::from_strings(&label_refs);
                dd.set_tooltip_text(Some("Move to a folder"));
                dd.set_valign(gtk4::Align::Center);
                dd.set_selected(choices.iter().position(|c| Some(c.as_str()) == in_folder.or(Some(""))).unwrap_or(0) as u32);
                {
                    let (id, change) = (id.to_string(), change.clone());
                    dd.connect_selected_notify(move |d| {
                        let Some(f) = choices.get(d.selected() as usize).cloned() else { return };
                        let id = id.clone();
                        change(Box::new(move |w, _| w.move_to(&id, &f)));
                    });
                }
                line.append(&dd);
                for (label, up) in [("▲", true), ("▼", false)] {
                    let b = small_btn(label, if up { "Move up" } else { "Move down" });
                    let (id, change, inside) = (id.to_string(), change.clone(), in_folder.is_some());
                    b.connect_clicked(move |_| {
                        let id = id.clone();
                        change(Box::new(move |w, name| if inside { w.shift_in_folder(&id, up, name) } else { w.shift(&id, up, name) }));
                    });
                    line.append(&b);
                }
                let x = small_btn("✕", "Unstar: take it off the Watchlist");
                {
                    let (id, change) = (id.to_string(), change.clone());
                    x.connect_clicked(move |_| {
                        let id = id.clone();
                        change(Box::new(move |w, _| w.unstar(&id)));
                    });
                }
                line.append(&x);
                line
            };
            for e in &entries {
                match e {
                    crate::watchlist::Entry::Item(id) => body.append(&item_line(id, None)),
                    crate::watchlist::Entry::Folder { name: folder, items } => {
                        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                        let icon = gtk4::Image::from_icon_name("folder-symbolic");
                        icon.add_css_class("history-arrow");
                        icon.set_pixel_size(20);
                        line.append(&icon);
                        // The name, and an edit box in its place while renaming.
                        let stack = gtk4::Stack::new();
                        stack.set_hexpand(true);
                        let l = Label::new(None);
                        l.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(folder)));
                        l.set_xalign(0.0);
                        l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                        l.set_max_width_chars(1);
                        let entry = gtk4::Entry::new();
                        entry.set_text(folder);
                        entry.set_placeholder_text(Some("Blank puts the automatic name back"));
                        stack.add_named(&l, Some("name"));
                        stack.add_named(&entry, Some("edit"));
                        line.append(&stack);
                        let rename = small_btn("Rename", "Rename this folder");
                        {
                            let (stack, entry, rename2) = (stack.clone(), entry.clone(), rename.clone());
                            let (old, change) = (folder.clone(), change.clone());
                            rename.connect_clicked(move |_| {
                                if stack.visible_child_name().as_deref() == Some("edit") {
                                    let (old, new) = (old.clone(), entry.text().to_string());
                                    change(Box::new(move |w, name| w.rename(&old, &new, name)));
                                } else {
                                    stack.set_visible_child_name("edit");
                                    rename2.set_label("Save");
                                    entry.grab_focus();
                                }
                            });
                        }
                        {
                            let (old, change) = (folder.clone(), change.clone());
                            entry.connect_activate(move |e| {
                                let (old, new) = (old.clone(), e.text().to_string());
                                change(Box::new(move |w, name| w.rename(&old, &new, name)));
                            });
                        }
                        line.append(&rename);
                        for (label, up) in [("▲", true), ("▼", false)] {
                            let b = small_btn(label, if up { "Move up" } else { "Move down" });
                            let (key, change) = (folder.clone(), change.clone());
                            b.connect_clicked(move |_| {
                                let key = key.clone();
                                change(Box::new(move |w, name| w.shift(&key, up, name)));
                            });
                            line.append(&b);
                        }
                        let x = small_btn("✕", "Remove the folder (its items stay starred)");
                        {
                            let (key, change) = (folder.clone(), change.clone());
                            x.connect_clicked(move |_| {
                                let key = key.clone();
                                change(Box::new(move |w, name| w.remove_folder(&key, name)));
                            });
                        }
                        line.append(&x);
                        body.append(&line);
                        if items.is_empty() {
                            let l = Label::new(Some("Empty: use Move to on an item to put it here."));
                            l.set_xalign(0.0);
                            l.set_margin_start(28);
                            l.add_css_class("dim");
                            body.append(&l);
                        }
                        for id in items {
                            body.append(&item_line(id, Some(folder)));
                        }
                    }
                }
            }
            // A new folder.
            let add = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            add.set_margin_top(6);
            let entry = gtk4::Entry::new();
            entry.set_placeholder_text(Some("New folder name"));
            entry.set_hexpand(true);
            let b = Button::with_label("Add folder");
            let said = Label::new(None);
            said.add_css_class("dim");
            let make = {
                let (entry, said) = (entry.clone(), said.clone());
                Rc::new(move || {
                    let name = crate::watchlist::names();
                    let f = entry.text().to_string();
                    let mut w = crate::watchlist::load();
                    if w.new_folder(&f, &name) {
                        crate::watchlist::save(&w);
                        watch_changed();
                    } else if !f.trim().is_empty() {
                        said.set_text("That name is taken.");
                    }
                })
            };
            {
                let make = make.clone();
                b.connect_clicked(move |_| make());
            }
            entry.connect_activate(move |_| make());
            add.append(&entry);
            add.append(&b);
            body.append(&add);
            body.append(&said);
        })
    };
    ORGANIZER_REDRAW.with(|m| *m.borrow_mut() = Some(redraw.clone()));
    sort_dd.connect_selected_notify(move |d| {
        if syncing.get() {
            return;
        }
        let sort = if d.selected() == 1 { crate::watchlist::Sort::Mine } else { crate::watchlist::Sort::Name };
        crate::watchlist::update(|w| w.sort = sort);
        watch_changed();
    });
    redraw();
    row
}

// -------------------------------------------------------- price results --
// 2026-11-18: the results sit in a "Price Results" card with a
// shadow along its top (so it looks on top of the filters), a down arrow
// that slides the list closed and open, and a title bar that is also a
// divider: drag it up for more results, down for more filters.

/// Shortest results list / tallest, when sized by the divider.
const MIN_RESULTS_H: i32 = 60;
const MAX_RESULTS_H: i32 = 700;
/// Results list's tallest natural height before anyone drags the divider.
const DEFAULT_RESULTS_H: i32 = 260;
/// The line under "Price Results": room for one line and its price picture.
const SUMMARY_H: i32 = 24;

/// New (filter list height, results height) when the divider has moved
/// `moved` pixels (up = negative) from where the drag began. The total
/// stays the same, so the divider tracks the pointer; both lists keep a
/// usable minimum and the filter list never exceeds what fits on screen.
/// `all_rows`: the list's full height with every price in it. Pulling the
/// bar up stops once the last price is fully shown (2026-12-19):
/// 10 prices stop at #10, 4 at #4.
/// How strong the list's bottom shadow is (0..1): `hidden` pixels of the
/// list sit below the cut, the last price is `last_row` pixels tall.
/// Full while the whole last price is hidden; fades as it comes in.
pub fn shade_strength(hidden: f64, last_row: i32) -> f64 {
    if hidden <= 0.5 {
        return 0.0;
    }
    (hidden / last_row.max(1) as f64).clamp(0.0, 1.0)
}

pub fn divider_split(mods0: i32, res0: i32, moved: f64, max_mods_h: i32, all_rows: i32) -> (i32, i32) {
    let moved = moved.round() as i32;
    // Room each way: the filters can shrink to their minimum, the results
    // to theirs (and grow no taller than their maximum, or their rows).
    let tallest = all_rows.clamp(MIN_RESULTS_H, MAX_RESULTS_H);
    let up_room = (mods0 - MIN_MODS_H).min(tallest - res0).max(0);
    let down_room = (res0 - MIN_RESULTS_H).min(max_mods_h.max(MIN_MODS_H) - mods0).max(0);
    let moved = moved.clamp(-up_room, down_room);
    (mods0 + moved, res0 - moved)
}

struct ResultsCard {
    card: gtk4::Box,
    /// Title bar: "Price Results", the grab strip for the divider.
    bar: gtk4::Box,
    rev: gtk4::Revealer,
    scroll: ScrolledWindow,
    /// "N live · relaxed to … · competitive floor …", under the title.
    summary: Label,
    /// The competitive-floor price chip, after the summary text.
    floor: gtk4::Box,
    /// Height set by the divider; None = natural (up to the default).
    height: Cell<Option<i32>>,
    /// The card's height while it last showed prices (0 = none yet). The
    /// card keeps at least this height while it shows only helper text, so
    /// pressing Search never shrinks and regrows the panel (2026-11-19).
    kept_h: Cell<i32>,
    /// Bumped whenever a grow animation starts or the height is set by
    /// hand, so an older animation knows to stop.
    grow_gen: Rc<Cell<u32>>,
}

impl ResultsCard {
    fn new(results: &gtk4::Box, stale: &Label, status: &Label) -> Self {
        let title = Label::new(Some("Price Results"));
        title.set_widget_name("results-bar-title");
        title.set_halign(gtk4::Align::Center);
        title.set_hexpand(true);
        let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        bar.set_hexpand(true);
        bar.set_cursor_from_name(Some("ns-resize"));
        bar.set_tooltip_text(Some("Drag up or down to give the results more or less room"));
        bar.append(&title);
        // The arrow sits ON TOP of the grab bar (like the ✕ on the title
        // row), so clicking it never starts a divider drag.
        let arrow = Button::new();
        arrow.set_icon_name("pan-down-symbolic");
        arrow.set_widget_name("results-arrow");
        arrow.set_halign(gtk4::Align::End);
        arrow.set_valign(gtk4::Align::Center);
        arrow.set_tooltip_text(Some("Hide or show the results"));
        let head = gtk4::Overlay::new();
        head.set_child(Some(&bar));
        head.add_overlay(&arrow);

        let scroll = ScrolledWindow::new();
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(DEFAULT_RESULTS_H);
        scroll.set_widget_name("results-scroll");
        // The helper text sits above the price rows, in the same box.
        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        body.append(status);
        body.append(results);
        scroll.set_child(Some(&body));
        let shade = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        shade.set_widget_name("results-shade");
        shade.set_valign(gtk4::Align::End);
        shade.set_can_target(false); // clicks and scrolling go to the list
        shade.set_opacity(0.0);
        let shaded = gtk4::Overlay::new();
        shaded.set_child(Some(&scroll));
        shaded.add_overlay(&shade);
        let rev = gtk4::Revealer::new();
        rev.set_transition_type(gtk4::RevealerTransitionType::SlideDown);
        rev.set_transition_duration(SLIDE_MS as u32);
        rev.set_reveal_child(true);
        rev.set_child(Some(&shaded));
        {
            let (r, a) = (rev.clone(), arrow.clone());
            arrow.connect_clicked(move |_| {
                let open = !r.reveals_child();
                r.set_reveal_child(open);
                a.set_icon_name(if open { "pan-down-symbolic" } else { "pan-up-symbolic" });
            });
        }
        // Under the title (2026-11-18): the count / floor line and
        // the "you changed a filter" note. Outside the sliding part, so the
        // summary stays readable with the list slid closed.
        let summary = Label::new(None);
        summary.set_widget_name("results-summary");
        summary.set_use_markup(true);
        summary.set_xalign(0.0);
        summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let floor = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        line.append(&summary);
        line.append(&floor);
        // One strip of a fixed height, shared: the count / floor line, or
        // the note once a filter changes. Both float over an empty box, so
        // their text never counts towards the panel's size. They used to:
        // ticking a mod made the panel 38 px taller, and a long count line
        // made it wider (2026-12-21).
        let summary_row = gtk4::Overlay::new();
        let strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        strip.set_size_request(-1, SUMMARY_H);
        summary_row.set_child(Some(&strip));
        for w in [line.upcast_ref::<gtk4::Widget>(), stale.upcast_ref()] {
            w.set_halign(gtk4::Align::Start);
            w.set_valign(gtk4::Align::Center);
            summary_row.add_overlay(w);
        }
        line.set_visible(!stale.get_visible());
        stale.connect_visible_notify(move |s| line.set_visible(!s.get_visible()));
        // The card has no padding of its own (so the list and its bottom
        // shadow reach its edges): each part inside keeps 10 px at the sides.
        for w in [head.upcast_ref::<gtk4::Widget>(), summary_row.upcast_ref(), body.upcast_ref()] {
            w.set_margin_start(10);
            w.set_margin_end(10);
        }
        // The price rows keep 14 px on the right: the strip the scroll bar
        // uses, so even a hovered bar never covers a price.
        body.set_margin_end(14);
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        card.set_widget_name("results-card");
        // Rows that reach the bottom are clipped to the card's rounded corners.
        card.set_overflow(gtk4::Overflow::Hidden);
        card.append(&head);
        card.append(&summary_row);
        card.append(&rev);
        // The list takes any spare height in the card, so it (and its
        // shadow) always reaches the bottom edge. The card itself doesn't
        // stretch: it stops the "take spare room" from reaching the panel.
        scroll.set_vexpand(true);
        card.set_vexpand(false);
        // Shown once there are prices to show.
        card.set_visible(false);
        let me = ResultsCard { card, bar, rev, scroll, summary, floor, height: Cell::new(None), kept_h: Cell::new(0), grow_gen: Rc::new(Cell::new(0)) };
        me.shade_follows_last_row(&shade, results);
        // Keep the arrow honest when the card opens itself (new results).
        {
            let a = arrow.clone();
            me.rev.connect_reveal_child_notify(move |r| {
                a.set_icon_name(if r.reveals_child() { "pan-down-symbolic" } else { "pan-up-symbolic" });
            });
        }
        me
    }

    /// The shadow at the list's bottom: full while the last price is hidden,
    /// fading as it comes into view, gone once it's whole
    /// (2026-12-19). Follows every change: dragging the bar, scrolling, new
    /// prices, the grow animation.
    fn shade_follows_last_row(&self, shade: &gtk4::Box, rows: &gtk4::Box) {
        let adj = self.scroll.vadjustment();
        let follow = {
            let (shade, rows, adj) = (shade.clone(), rows.clone(), adj.clone());
            Rc::new(move || {
                let hidden = adj.upper() - (adj.value() + adj.page_size());
                let last = rows.last_child().map_or(0, |r| r.height());
                shade.set_opacity(shade_strength(hidden, last));
            })
        };
        let f = follow.clone();
        adj.connect_value_changed(move |_| f());
        adj.connect_changed(move |_| follow());
    }

    fn set_height(&self, h: Option<i32>) {
        self.grow_gen.set(self.grow_gen.get().wrapping_add(1)); // stop any grow animation
        self.height.set(h.map(|h| h.clamp(MIN_RESULTS_H, MAX_RESULTS_H)));
        match self.height.get() {
            Some(h) => set_fixed_height(&self.scroll, h),
            None => {
                self.scroll.set_min_content_height(-1);
                self.scroll.set_max_content_height(DEFAULT_RESULTS_H);
            }
        }
    }

    /// New prices arrived: show the card, opened (a deliberate Search
    /// means the user wants to see them, even if they'd hidden the list).
    fn show_open(&self) {
        self.card.set_visible(true);
        self.rev.set_reveal_child(true);
    }

    fn hide(&self) {
        self.card.set_visible(false);
    }

    /// Prices are on show: note the card's height, and hold at least that
    /// height from now on (helper text alone never shrinks it).
    fn keep_size(&self) {
        let h = self.card.height();
        if self.card.is_visible() && h > self.kept_h.get() {
            self.kept_h.set(h);
            self.card.set_size_request(-1, h);
        }
    }

    /// New prices just filled the list: instead of the panel jumping to its
    /// new height in one frame (2026-11-20: "it jerks to its next
    /// size"), the list grows to it over the same eased slide as the other
    /// panels, frame by frame, and the window grows along with it. A height
    /// set by the divider is fixed already, so nothing moves then.
    fn grow_smoothly(&self) {
        if self.height.get().is_some() || !self.scroll.is_mapped() {
            return;
        }
        let Some(body) = self.scroll.child() else { return };
        let from = self.scroll.height();
        let (_, natural, _, _) = body.measure(gtk4::Orientation::Vertical, self.scroll.width().max(1));
        let to = natural.min(DEFAULT_RESULTS_H);
        if to <= from {
            return;
        }
        // Hold the list at its old height before GTK lays out the new rows.
        self.scroll.set_max_content_height(from);
        let gen = self.grow_gen.get().wrapping_add(1);
        self.grow_gen.set(gen);
        let gens = self.grow_gen.clone();
        let start: Cell<Option<i64>> = Cell::new(None);
        self.scroll.add_tick_callback(move |sc, clock| {
            if gens.get() != gen {
                return glib::ControlFlow::Break; // replaced or set by hand
            }
            let now = clock.frame_time();
            let t0 = start.get().unwrap_or(now);
            start.set(Some(t0));
            let t = (now - t0) as f64 / 1000.0 / SLIDE_MS;
            if t >= 1.0 {
                sc.set_max_content_height(DEFAULT_RESULTS_H);
                return glib::ControlFlow::Break;
            }
            let h = from + ((to - from) as f64 * ease_out(t)).round() as i32;
            sc.set_max_content_height(h);
            glib::ControlFlow::Continue
        });
    }

    /// Dragging the divider: the size chosen by hand replaces the
    /// remembered one (the next search remembers the new size).
    fn forget_size(&self) {
        self.kept_h.set(0);
        self.card.set_size_request(-1, -1);
    }

    /// Helper text only: the old count / floor line goes, the card stays.
    fn clear_summary(&self) {
        self.summary.set_markup("");
        clear_box(&self.floor);
    }
}

/// How long the settings slide takes: 250 ms made 5% faster.
const SLIDE_MS: f64 = 238.0;

/// Ease-out: quick start, gentle landing. 0 → 0, 1 → 1.
pub fn ease_out(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Where the settings view's left edge sits, `progress` of the way open:
/// fully off to the left (its whole width) when closed, at 0 when open.
pub fn settings_x(progress: f64, settings_w: f64) -> f64 {
    -(1.0 - progress) * settings_w
}

/// The settings slide, driven by hand, frame by frame.
///
/// History (2026-11-18): GTK's built-in page switch (a Stack with a slide
/// and size animation) worked out how far to slide from the window's
/// CURRENT width. While the window shrank on close, settings travelled only
/// the final narrow width, stopped ~70% across, then vanished in one go —
/// the "flash" seen in testing. Frame captures in a throwaway test proved
/// it, and proved this design: each frame sets the panel's size AND the
/// settings view's place, and settings always travels its own full width.
struct SettingsSlide {
    /// Holds the price view; the settings layer sits on top of it.
    overlay: gtk4::Overlay,
    /// The settings layer: clips the settings view as it slides.
    layer: gtk4::Fixed,
    settings: gtk4::Box,
    main: gtk4::Box,
    open: Cell<bool>,
    /// 0 = closed, 1 = open.
    progress: Cell<f64>,
    /// (price view width, height, settings width, height) for this slide.
    dims: Cell<(f64, f64, f64, f64)>,
    anim: RefCell<Option<gtk4::TickCallbackId>>,
    /// The size the user dragged Settings to (None = the built-in size).
    want: Cell<Option<(i32, i32)>>,
    /// Settings' height right now while open. It slides open as tall as
    /// the price view it covers, then settles to its own height once the
    /// price view is put away (2026-12-19: it was always as tall
    /// as a resized price checker, mostly empty).
    cur_h: Cell<f64>,
    /// (price view's corner grip, Settings' corner grip): both sit on the
    /// panel's corner; only the open view's grip shows.
    /// Settings has one fixed size (2026-12-19: "it just looks
    /// cleaner"), so its grip and the grip drawing stay hidden while it's
    /// open. The third is the drawing.
    grips: RefCell<Option<(gtk4::Box, gtk4::Box, gtk4::Widget)>>,
    /// The Market button: while the Market is open its search box needs the
    /// keyboard, so closing Settings (or a new price check) must not hand
    /// the keys back to the game (bug 2026-12-19: the search box stopped
    /// taking typing after a price check with the Market open).
    market: RefCell<Option<gtk4::ToggleButton>>,
}

impl SettingsSlide {
    fn new(main: &gtk4::Box, settings: &gtk4::Box) -> Self {
        let layer = gtk4::Fixed::new();
        layer.set_overflow(gtk4::Overflow::Hidden);
        layer.put(settings, -(SETTINGS_W as f64), 0.0);
        layer.set_visible(false);
        let overlay = gtk4::Overlay::new();
        overlay.set_child(Some(main));
        overlay.add_overlay(&layer);
        SettingsSlide {
            overlay,
            layer,
            settings: settings.clone(),
            main: main.clone(),
            open: Cell::new(false),
            progress: Cell::new(0.0),
            dims: Cell::new((ASSUMED_W as f64, 300.0, SETTINGS_W as f64, SETTINGS_H as f64)),
            anim: RefCell::new(None),
            want: Cell::new(None),
            cur_h: Cell::new(SETTINGS_H as f64),
            grips: RefCell::new(None),
            market: RefCell::new(None),
        }
    }

    /// The settings view's size now (width, height). The height is the
    /// one on screen, which may be shorter than the price view once
    /// Settings has settled (the corner grip drags from here).
    fn size(&self) -> (i32, i32) {
        (self.dims.get().2 as i32, self.cur_h.get() as i32)
    }

    /// Resize the open settings view (its grip). Never smaller than the
    /// price view under it, so none of that peeks out; never off screen.
    fn resize(&self, w: i32, h: i32, max_h: i32) {
        let (w0, h0, _, _) = self.dims.get();
        let w = w.clamp((w0 as i32).max(MIN_W), MAX_W.max(w0 as i32));
        // The price view is put away while Settings is open, so Settings
        // may be shorter than it (it grows back before sliding shut).
        let shortest = self.min_height();
        let floor = if self.main.is_visible() { (h0 as i32).max(shortest) } else { shortest };
        let h = h.clamp(floor, max_h.max(floor));
        self.want.set(Some((w, h)));
        self.settings.set_size_request(w, h);
        self.cur_h.set(h as f64);
        // The last number is the height Settings slides shut at: at least
        // the price view's, so none of it peeks out during the slide.
        self.dims.set((w0, h0, w as f64, (h as f64).max(h0)));
        if !self.main.is_visible() {
            self.set_height(w, h);
            return;
        }
        if self.open.get() && self.anim.borrow().is_none() {
            self.draw_at(1.0);
        }
    }

    fn is_open(&self) -> bool {
        self.open.get()
    }

    /// The shortest Settings may be: tall enough that the whole section
    /// list shows, down to the last one, About (2026-12-19: it
    /// could be dragged so short that the list was cut off). Measured from
    /// the view itself, without the size it was given, so it follows the
    /// text size and the theme.
    fn min_height(&self) -> i32 {
        let req = self.settings.size_request();
        self.settings.set_size_request(-1, -1);
        let (min, _, _, _) = self.settings.measure(gtk4::Orientation::Vertical, -1);
        self.settings.set_size_request(req.0, req.1);
        min.max(200)
    }

    /// Settings at `h` tall (price view put away), and the window refits.
    fn set_height(&self, w: i32, h: i32) {
        self.cur_h.set(h as f64);
        self.settings.set_size_request(w, h);
        self.overlay.set_size_request(w, h);
        // A layer-shell window grows by itself but never shrinks.
        if let Some(win) = self.overlay.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
            win.set_default_size(-1, -1);
        }
    }

    /// Ease Settings' height from its current value to `to`, then `done`.
    fn ease_height(self: &Rc<Self>, to: f64, done: impl Fn(&Rc<Self>) + 'static) {
        let from = self.cur_h.get();
        let w = self.dims.get().2 as i32;
        if (to - from).abs() < 1.0 {
            self.set_height(w, to.round() as i32);
            done(self);
            return;
        }
        let started = Cell::new(None::<i64>);
        let me = self.clone();
        let id = self.overlay.add_tick_callback(move |_, clock| {
            let now = clock.frame_time();
            let t0 = *started.get().get_or_insert(now);
            started.set(Some(t0));
            let t = ((now - t0) as f64 / (SLIDE_MS * 1000.0)).min(1.0);
            me.set_height(w, (from + (to - from) * ease_out(t)).round() as i32);
            if t < 1.0 {
                return glib::ControlFlow::Continue;
            }
            me.anim.borrow_mut().take();
            done(&me);
            glib::ControlFlow::Break
        });
        *self.anim.borrow_mut() = Some(id);
    }

    /// Size the panel and place the settings view for `p` (0..1).
    fn draw_at(&self, p: f64) {
        let (w0, h0, w1, h1) = self.dims.get();
        self.progress.set(p);
        self.overlay.set_size_request((w0 + (w1 - w0) * p).round() as i32, (h0 + (h1 - h0) * p).round() as i32);
        self.layer.move_(&self.settings, settings_x(p, w1), 0.0);
    }

    fn stop(&self) {
        if let Some(id) = self.anim.borrow_mut().take() {
            id.remove();
        }
    }

    /// Slide open (`true`) or closed, from wherever it is now.
    /// Typing in Settings: the panel may take the keyboard when clicked
    /// (OnDemand) only while Settings is open; otherwise never (None), so
    /// the game keeps its keys.
    fn set_typing(&self, on: bool) {
        let on = self.keys_wanted(on);
        if let Some(w) = self.overlay.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
            if on {
                allow_typing(&w);
            } else {
                keyboard_to_game(&w);
            }
        }
    }

    /// May the panel take typing? While Settings wants it, or while the
    /// Market is open (its search box).
    fn keys_wanted(&self, settings: bool) -> bool {
        settings || self.market.borrow().as_ref().is_some_and(|b| b.is_active())
    }

    fn animate(self: &Rc<Self>, open: bool) {
        self.stop();
        // Closing while Settings sits shorter than the price view: grow
        // back to cover it first, then slide away as before.
        if !open && !self.main.is_visible() && self.progress.get() > 0.0 {
            let cover = self.dims.get().3;
            if self.cur_h.get() < cover - 0.5 {
                self.open.set(false);
                self.ease_height(cover, |me| me.slide(false));
                return;
            }
        }
        self.slide(open);
    }

    fn slide(self: &Rc<Self>, open: bool) {
        self.stop();
        self.open.set(open);
        if let Some((main_grip, settings_grip, drawing)) = &*self.grips.borrow() {
            main_grip.set_visible(!open);
            settings_grip.set_visible(false);
            drawing.set_visible(!open);
        }
        self.set_typing(open);
        if !open {
            // Closing: the price view comes back before the slide uncovers it.
            self.main.set_visible(true);
        }
        if open {
            // Measure the price view as it stands; settings covers at least
            // that much, so none of the price view peeks out around it.
            // (If the price view is already put away, e.g. reopened while
            // growing back, keep the sizes measured when it was showing.)
            let (pw, ph, _, _) = self.dims.get();
            let w0 = if self.main.is_visible() && self.main.width() > 0 { self.main.width() } else if pw > 0.0 { pw as i32 } else { ASSUMED_W };
            let h0 = if self.main.is_visible() { self.main.height().max(1) } else { (ph as i32).max(1) };
            // Settings' own height: exactly the section list, About at the
            // bottom with no empty space below it (2026-12-19).
            let (sw, sh) = self.want.get().unwrap_or((SETTINGS_W, self.min_height()));
            let (w1, h1) = (sw.max(w0), sh.max(h0));
            self.settings.set_size_request(w1, h1);
            self.dims.set((w0 as f64, h0 as f64, w1 as f64, h1 as f64));
            self.cur_h.set(h1 as f64);
            self.layer.set_visible(true);
        }
        let from = self.progress.get();
        let to = if open { 1.0 } else { 0.0 };
        let started = Cell::new(None::<i64>);
        let me = self.clone();
        let id = self.overlay.add_tick_callback(move |_, clock| {
            let now = clock.frame_time();
            let t0 = *started.get().get_or_insert(now);
            started.set(Some(t0));
            let t = (now - t0) as f64 / (SLIDE_MS * 1000.0);
            me.draw_at(from + (to - from) * ease_out(t));
            if t < 1.0 {
                return glib::ControlFlow::Continue;
            }
            if open {
                // Fully open: put the price view away underneath. A search
                // finishing while Settings is open grows the price view
                // (results card), and its bottom — Search / Open on Trade —
                // used to stick out below Settings (2026-11-22).
                me.main.set_visible(false);
                me.anim.borrow_mut().take();
                // Then settle to Settings' own height, if that's shorter.
                let own = me.want.get().map_or(me.min_height(), |(_, h)| h).max(me.min_height()) as f64;
                if own < me.cur_h.get() - 0.5 {
                    me.ease_height(own, |_| {});
                }
                return glib::ControlFlow::Break;
            } else {
                me.finish_closed();
            }
            me.anim.borrow_mut().take();
            glib::ControlFlow::Break
        });
        *self.anim.borrow_mut() = Some(id);
    }

    /// Closed: the settings layer goes away (so it never catches clicks)
    /// and the panel goes back to sizing itself from the price view.
    fn finish_closed(&self) {
        self.progress.set(0.0);
        self.layer.set_visible(false);
        self.overlay.set_size_request(-1, -1);
    }

    /// A new price check while settings is open: back at once, no slide.
    fn close_now(&self) {
        self.main.set_visible(true);
        if self.open.get() || self.progress.get() > 0.0 {
            self.stop();
            self.open.set(false);
            self.finish_closed();
        }
        if let Some((main_grip, settings_grip, drawing)) = &*self.grips.borrow() {
            main_grip.set_visible(true);
            settings_grip.set_visible(false);
            drawing.set_visible(true);
        }
        self.set_typing(false);
    }
}

/// Give a scrolled list a fixed height. GTK refuses a maximum below the
/// current minimum, so the minimum is cleared first. (Setting the maximum
/// first meant a list asked to SHRINK quietly stayed tall: dragging the
/// results divider up grew the window at the bottom instead of the results
/// covering the filters — 2026-11-18.)
fn set_fixed_height(sw: &ScrolledWindow, h: i32) {
    sw.set_min_content_height(-1);
    sw.set_max_content_height(h);
    sw.set_min_content_height(h);
}

fn clear_box(b: &gtk4::Box) {
    while let Some(child) = b.first_child() {
        b.remove(&child);
    }
}

/// A plain error for the panel. A message with a " — " (what happened —
/// what to do) goes on two lines, split there, instead of one long line
/// (2026-11-20, the "no item on the clipboard" notice).
pub fn error_markup(msg: &str) -> String {
    let (what, todo) = match msg.split_once(" — ") {
        Some((a, b)) => (a, Some(b)),
        None => (msg, None),
    };
    let mut out = format!("<span foreground=\"{fg}\">⚠ {}</span>", glib::markup_escape_text(what), fg = crate::theme::hex("danger"));
    if let Some(t) = todo {
        out.push_str(&format!("\n<span foreground=\"{fg}\">{}</span>", glib::markup_escape_text(t), fg = crate::theme::hex("danger")));
    }
    out
}

fn pick_monitor(idx: usize) -> Option<gdk::Monitor> {
    let display = gdk::Display::default()?;
    let monitors = display.monitors();
    let n = monitors.n_items();
    if n == 0 {
        return None;
    }
    let pos = idx.min(n as usize - 1) as u32;
    monitors.item(pos)?.downcast::<gdk::Monitor>().ok()
}

// ------------------------------------------------- league switcher (Ph3) --
// Dropdown population. Model swapped wholesale — the
// league list is small and rotation-rare, so no incremental splicing.
// Label styling rides the existing theme; #league-label is the only new CSS.
impl Panel {
    /// Populate the dropdown with `leagues` and select `current` (index 0
    /// if `current` is absent from the list — never a broken selection).
    pub fn set_leagues(&self, leagues: &[String], current: &str) {
        // Mirror into Shared so the selection guard can suppress the
        // programmatic-notify ripple from set_selected below.
        {
            let mut s = self.state.borrow_mut();
            // No list while the dropdown is being filled: a new list starts
            // on its first entry, which looked like the user picking it, so
            // every start moved everyone to GGG's first league — hardcore
            // and Standard players included (found 2026-12-11).
            s.leagues.clear();
            s.league = current.to_string();
        }
        let strings: Vec<&str> = leagues.iter().map(|s| s.as_str()).collect();
        let list = gtk4::StringList::new(&strings);
        let sel = gtk4::SingleSelection::new(Some(list));
        self.league_dd.set_model(Some(&sel));
        let idx = leagues.iter().position(|l| l == current).unwrap_or(0);
        self.league_dd.set_selected(idx as u32);
        self.state.borrow_mut().leagues = leagues.to_vec();
        let shown = leagues.get(idx).map(|s| s.as_str()).unwrap_or(current);
        self.league_lbl
            .set_markup(&format!("<b>{}</b>", glib::markup_escape_text(shown)));
        self.refresh_history();
    }
}

// ------------------------------------------------- league switcher (Ph4) --
// Display-side resync. The daemon decides (persist +
// cfg + cache); the panel mirrors. One round-trip, one source of truth.
impl Panel {
    /// What the first install guide needs: the leagues, and a way to switch
    /// (through the panel's own league switch, so nothing is duplicated).
    pub fn first_install_hooks(&self) -> crate::first_install::Hooks {
        let st = self.state.clone();
        let dd = self.league_dd.clone();
        crate::first_install::Hooks {
            leagues: Rc::new(move || {
                let s = st.borrow();
                (s.leagues.clone(), s.league.clone())
            }),
            pick_league: Rc::new(move |i| dd.set_selected(i as u32)),
        }
    }

    /// The overlay moved to another league because the old one ended.
    pub fn note_league_change(&self, from: &str, to: &str) {
        let text = crate::trade::league_change_note(from, to);
        self.league_note.set_text(&text);
        self.league_note.set_visible(true);
        crate::ui_state::update(|st| st.league_note = Some(text));
    }

    pub fn apply_league(&self, league: &str) {
        self.state.borrow_mut().league = league.to_string();
        if let Some(pos) = self.state.borrow().leagues.iter().position(|l| l == league) {
            self.league_dd.set_selected(pos as u32);
        }
        self.league_lbl
            .set_markup(&format!("<b>{}</b>", glib::markup_escape_text(league)));
        self.refresh_history();
    }
}

/// Countdown markup shared by the ticker (pure + offline-testable).
/// Orange = "please wait", not red = "you broke it" — a rate limit is a
/// courtesy notice from the server, not an error.
pub fn rate_countdown_markup(remaining_secs: u64) -> String {
    if remaining_secs == 0 {
        format!("<span foreground=\x22{}\x22 weight=\x22bold\x22>rate limit lifted — search re-enabled</span>", crate::theme::hex("limit"))
    } else {
        format!(
            "<span foreground=\x22{}\x22 weight=\x22bold\x22>⏳ rate limited — retry in {remaining_secs}s</span>",
            crate::theme::hex("limit")
        )
    }
}

/// The Search button's own countdown text ("Search in 7s").
pub fn search_button_label(remaining_secs: u64) -> String {
    if remaining_secs == 0 { "Search".to_string() } else { format!("Search in {remaining_secs}s") }
}

/// Countdown markup for the overlay's own pacing — calm, not a warning:
/// nothing went wrong, the overlay is keeping the user out of a lockout.
pub fn cooldown_markup(remaining_secs: u64) -> String {
    // No number here: the live count is on the Search button, and a
    // number written once into the status line would go stale.
    if remaining_secs == 0 {
        "<span size=\x22smaller\x22>search ready</span>".to_string()
    } else {
        format!("<span foreground=\x22{}\x22 weight=\x22bold\x22>search held for a moment</span>", crate::theme::hex("held"))
    }
}

#[cfg(test)]
mod rate_countdown_tests {
    // With the Market open on the panel's left, "Centre" moves the window
    // left by the drawer's width so the price-check panel itself stays
    // centred (the Market reopens before the panel appears, 2026-11-20).
    // Themes (2026-11-21): every colour in the stylesheet is a role the
    // theme knows, and Theme Zero fills them all.
    #[test]
    fn stylesheet_uses_only_known_roles() {
        let css = super::CSS;
        let mut rest = css;
        while let Some(i) = rest.find("{{") {
            let after = &rest[i + 2..];
            let j = after.find("}}").expect("unclosed role");
            let role = after[..j].split('/').next().unwrap().trim();
            assert!(crate::theme::ROLES.iter().any(|(r, _)| *r == role), "unknown role {role}");
            rest = &after[j + 2..];
        }
        let out = crate::theme::theme_zero().render(css);
        assert!(!out.contains("{{"), "a role was left unfilled");
    }

    #[test]
    fn drawers_never_move_the_price_checker_when_there_is_room() {
        use super::{layout, Home, MARKET_W, SIDEBAR_W, SIDE_GAP};
        let (mon, pw) = (2560, 460);
        for home in [Home::Left, Home::Centre] {
            for chosen in [None, Some(900)] {
                let base = layout(home, chosen, mon, pw, 0, 0).panel_x;
                for (m, h) in [(MARKET_W, 0), (0, SIDEBAR_W), (MARKET_W, SIDEBAR_W)] {
                    let l = layout(home, chosen, mon, pw, m, h);
                    if home == Home::Left && chosen.is_none() && m > 0 {
                        // No room left of a top-left panel: it steps right
                        // just enough for the drawer, never off screen.
                        assert_eq!(l.panel_x, MARKET_W, "{home:?} {m} {h}");
                        assert_eq!(l.margin, 0);
                    } else {
                        assert_eq!(l.panel_x, base, "{home:?} {chosen:?} {m} {h}");
                    }
                }
            }
        }
        // Centred: the price checker itself is centred, whatever is open.
        assert_eq!(layout(Home::Centre, None, mon, pw, MARKET_W, SIDEBAR_W).panel_x, (mon - pw) / 2);
        // Top right: held by the right edge; History pushes the panel left.
        let r = layout(Home::Right, None, mon, pw, 0, 0);
        assert!(r.anchor_right);
        assert_eq!(r.panel_x, mon - SIDE_GAP - pw);
        assert_eq!(layout(Home::Right, None, mon, pw, 0, SIDEBAR_W).panel_x, mon - SIDE_GAP - pw - SIDEBAR_W);
        // The Market at top right doesn't move the panel (it grows left).
        assert_eq!(layout(Home::Right, None, mon, pw, MARKET_W, 0).panel_x, r.panel_x);
    }

    #[test]
    fn the_whole_window_stays_on_screen() {
        use super::{layout, Home, MARKET_W, SIDEBAR_W};
        let (mon, pw) = (1920, 460);
        for home in [Home::Left, Home::Centre, Home::Right] {
            for chosen in [None, Some(-300), Some(0), Some(1700), Some(5000)] {
                for (m, h) in [(0, 0), (MARKET_W, 0), (0, SIDEBAR_W), (MARKET_W, SIDEBAR_W)] {
                    let l = layout(home, chosen, mon, pw, m, h);
                    let left = l.panel_x - m;
                    let right = l.panel_x + pw + h;
                    assert!(left >= 0 && right <= mon, "{home:?} {chosen:?} {m} {h}: {left}..{right}");
                }
            }
        }
    }

    use super::{divider_split, MIN_MODS_H, MIN_RESULTS_H};
    use super::highlight_rolls;

    #[test]
    fn rolls_stand_out_in_gold_and_ranges_go_faint() {
        let m = highlight_rolls("83(65-84)% increased Physical Damage");
        assert!(m.starts_with("<span foreground=\"#e6c066\" weight=\"bold\">83</span>"), "{m}");
        assert!(m.contains("<span size=\"smaller\" foreground=\"#8a80b0\">(65-84)</span>%"), "{m}");
        assert!(m.ends_with("increased Physical Damage"));
        // Decimals stay one number; text with markup characters is escaped.
        assert!(highlight_rolls("Reload Time: 0.85").contains(">0.85</span>"));
        assert!(highlight_rolls("Bow & <Arrows>").contains("&amp;"));
        // A parenthesis that isn't a roll range is plain text.
        assert!(highlight_rolls("Grants Skill (Banner)").contains("(Banner)"));
    }
    use super::{amount_text, currency_short_name, folder_title, headline_price, lowest_label, rarity_color, unsearchable_note};

    #[test]
    fn unsearchable_lines_are_explained_plainly() {
        assert_eq!(unsearchable_note(1), "1 line can't be searched on the trade site, so the price leaves it out.");
        assert!(unsearchable_note(3).starts_with("3 lines can't be searched"));
        assert!(!unsearchable_note(2).contains("--"), "never a terminal command");
    }

    #[test]
    fn listing_ages_read_plainly() {
        use super::listed_ago;
        assert_eq!(listed_ago(20), "just now");
        assert_eq!(listed_ago(12 * 60), "12 min ago");
        assert_eq!(listed_ago(3 * 3600 + 5), "3 h ago");
        assert_eq!(listed_ago(5 * 86_400), "5 days ago");
        assert_eq!(listed_ago(-30), "just now", "a clock a little ahead never says 'in the future'");
        // GGG's own timestamps.
        assert_eq!(crate::trade::parse_iso_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(crate::trade::parse_iso_utc("2026-11-11T15:50:43Z"), Some(1_794_412_243));
        assert_eq!(crate::trade::parse_iso_utc("not a time"), None);
    }

    #[test]
    fn saved_prices_say_what_they_are() {
        assert_eq!(lowest_label(5), "5 lowest-priced listings:");
        assert_eq!(lowest_label(1), "Lowest-priced listing:");
    }

    #[test]
    fn currency_names_under_prices_read_short() {
        assert_eq!(currency_short_name("Divine Orb"), "divine");
        assert_eq!(currency_short_name("Exalted Orb"), "exalted");
        assert_eq!(currency_short_name("Chaos Orb"), "chaos");
        assert_eq!(currency_short_name("Orb of Augmentation"), "augmentation");
        assert_eq!(currency_short_name("Mirror of Kalandra"), "mirror of kalandra");
    }

    #[test]
    fn folder_names_include_the_base() {
        assert_eq!(folder_title("Horror Eye", "Gold Ring"), "Horror Eye Gold Ring");
        assert_eq!(folder_title("", "Corsair Coat"), "Corsair Coat", "no name: the base");
        assert_eq!(folder_title("Corsair Coat", "Corsair Coat"), "Corsair Coat", "white item: not doubled");
        assert_eq!(folder_title("Polar Gold Ring of Victory", "Gold Ring"), "Polar Gold Ring of Victory", "magic name already holds the base");
    }

    #[test]
    fn long_errors_split_onto_two_lines() {
        let m = crate::panel::error_markup("clipboard does not contain item text — hover an item in the game first, then price-check");
        assert_eq!(m.lines().count(), 2);
        assert!(m.lines().next().unwrap().contains("⚠ clipboard does not contain item text"));
        assert!(m.lines().nth(1).unwrap().contains("hover an item in the game first"));
        assert_eq!(crate::panel::error_markup("poe.ninja unreachable").lines().count(), 1);
    }

    #[test]
    fn history_cards_read_plainly() {
        use crate::history::{Entry, PriceLine};
        assert_eq!(rarity_color("Rare"), "#ffff77");
        assert_eq!(rarity_color("Magic"), "#8888ff");
        assert_eq!(rarity_color("Unique"), "#af6025");
        assert_eq!(rarity_color("Normal"), "#c8c8c8");
        let p = |amount: f64, currency: &str| PriceLine { amount, currency: currency.into(), divine: None };
        assert_eq!(amount_text(2.0), "2");
        assert_eq!(amount_text(1.5), "1.5");
        let mut e = Entry {
            when_utc: 0, league: "L".into(), name: String::new(), base_type: "Sceptre".into(), rarity: "Rare".into(),
            filters: vec![], exact: true, relaxed_to: None, total: 3, prices: vec![p(2.0, "exalted")],
        };
        assert_eq!(headline_price(&e).map(|p| p.currency.as_str()), Some("exalted"));
        // The user's own filters found nothing: the card says ZERO, even if
        // a loosened search found prices (those show inside).
        e.exact = false;
        e.relaxed_to = Some("bounds relaxed".into());
        assert!(headline_price(&e).is_none(), "ZERO");
    }
    use super::{bounds_text, clamp_on_screen, cooldown_markup, drag_target, ease_out, rate_countdown_markup, settings_sections, settings_sections_names, settings_x, shade_strength};

    #[test]
    fn divider_trades_filter_room_for_result_room() {
        // Filters 340 tall, results 200: drag the bar up 50 px.
        let many = 10_000; // more prices than could ever fit
        assert_eq!(divider_split(340, 200, -50.0, 1000, many), (290, 250), "total stays 540");
        assert_eq!(divider_split(340, 200, 30.0, 1000, many), (370, 170));
        // Never below either minimum, however far the drag goes.
        assert_eq!(divider_split(340, 200, -900.0, 1000, many), (MIN_MODS_H, 200 + 340 - MIN_MODS_H));
        assert_eq!(divider_split(340, 200, 900.0, 1000, many), (340 + 200 - MIN_RESULTS_H, MIN_RESULTS_H));
        // The filter list never grows past what fits on the monitor.
        assert_eq!(divider_split(340, 200, 900.0, 400, many), (400, 140));
    }

    #[test]
    fn pulling_up_stops_at_the_last_price() {
        // Every price fits in 290 px: a long pull stops there.
        assert_eq!(divider_split(340, 200, -300.0, 1000, 290), (250, 290));
        // Already showing all of them: up goes nowhere, down still works.
        assert_eq!(divider_split(340, 290, -50.0, 1000, 290), (340, 290));
        assert_eq!(divider_split(340, 290, 40.0, 1000, 290), (380, 250));
        // A tiny list still keeps the usable minimum.
        assert_eq!(divider_split(340, 200, -10.0, 1000, 30).1, 200, "no growth for a 30 px list");
    }

    #[test]
    fn the_shadow_fades_as_the_last_price_comes_in() {
        // Last price 24 px tall.
        assert_eq!(shade_strength(500.0, 24), 1.0, "it's far below: full shadow");
        assert_eq!(shade_strength(24.0, 24), 1.0, "just hidden: still full");
        assert_eq!(shade_strength(12.0, 24), 0.5, "half shown: half the shadow");
        assert_eq!(shade_strength(0.0, 24), 0.0, "all shown: gone");
        assert_eq!(shade_strength(0.3, 24), 0.0, "rounding noise counts as shown");
        assert_eq!(shade_strength(10.0, 0), 1.0, "no rows measured yet: never divides by zero");
    }

    #[test]
    fn settings_slide_travels_its_full_width() {
        // Closed: entirely off to the left, however narrow the panel gets
        // (the old bug: it travelled only the final narrow width).
        assert_eq!(settings_x(0.0, 760.0), -760.0);
        assert_eq!(settings_x(1.0, 760.0), 0.0);
        assert_eq!(settings_x(0.5, 760.0), -380.0);
        // Easing starts and lands exactly, and never runs backwards.
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0, "past the end stays at the end");
        let steps: Vec<f64> = (0..=10).map(|i| ease_out(i as f64 / 10.0)).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn settings_show_current_values_and_never_the_cookie() {
        let mut cfg = crate::config::Config::default();
        cfg.league = "Forbidden Rites".into();
        cfg.poesessid = Some("abc123secretvalue".into());
        let secs = settings_sections(&cfg, 7);
        let names: Vec<_> = secs.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, settings_sections_names(), "list and pages agree");
        let all: Vec<_> = secs.iter().flat_map(|(_, l)| l.iter()).collect();
        assert!(all.iter().any(|l| l.name == "League" && l.value == "Forbidden Rites"));
        assert!(all.iter().any(|l| l.name == "Saved searches" && l.value == "7 of 100"));
        let cookie = all.iter().find(|l| l.name.starts_with("Session cookie")).unwrap();
        assert!(cookie.value.starts_with("set"), "{}", cookie.value);
        assert!(!all.iter().any(|l| l.value.contains("abc123") || l.note.contains("abc123")), "cookie value never shown");
        // "Remember window size": off unless turned on; opacity is a placeholder.
        assert!(all.iter().any(|l| l.name == "Remember window size" && l.value == "off"));
        assert!(all.iter().any(|l| l.name == "Opacity" && l.value == "100%"));
        // Never below 20%, whatever config.toml says.
        assert_eq!(super::opacity_percent(Some(10)), 20);
        assert_eq!(super::opacity_percent(Some(200)), 100);
        assert_eq!(super::opacity_percent(Some(90)), 90);
        // Window and Market sections (2026-11-20): remembering is on
        // by default; the Market starts on "last used" with 15 rows.
        let window = &secs.iter().find(|(n, _)| *n == "Window").unwrap().1;
        assert!(window.iter().any(|l| l.name == "Remember window size"), "moved from General");
        assert!(window.iter().filter(|l| l.name != "Remember window size").all(|l| l.value == "on"));
        // Declutter (2026-11-22): both buttons shown by default, first in Window.
        assert_eq!(window[0].name, "Show Market button");
        assert_eq!(window[1].name, "Show History button");
        let market = &secs.iter().find(|(n, _)| *n == "Market").unwrap().1;
        assert!(market.iter().any(|l| l.name == "Start on" && l.value == "last"));
        assert!(market.iter().any(|l| l.name == "Rows per list" && l.value == "15"));
        assert_eq!(&settings_sections_names()[..4], &["General", "Window", "Price check", "Market"]);
        cfg.poesessid = None;
        let secs = settings_sections(&cfg, 0);
        assert!(secs.iter().flat_map(|(_, l)| l.iter()).any(|l| l.name.starts_with("Session") && l.value == "not set"));
    }

    #[test]
    fn the_desktop_card_says_what_is_used_and_warns_on_a_wrong_pin() {
        use crate::desktop::{Choice, Desktop};
        let kde = Desktop::Kde;
        assert_eq!(super::desktop_choices(&kde)[0].1, "Automatic (KDE Plasma detected)");
        let gnome = Desktop::Other("GNOME".into());
        assert_eq!(super::desktop_choices(&gnome)[0].1, "Automatic (found GNOME: not supported)");
        let (s, w) = super::desktop_words(Choice::Auto, &kde);
        assert!(s.starts_with("The price-check key works here.") && w.is_none());
        let (s, w) = super::desktop_words(Choice::Auto, &gnome);
        assert!(s.starts_with("Not supported: GNOME.") && w.is_none());
        let (_, w) = super::desktop_words(Choice::Kde, &kde);
        assert!(w.is_none(), "a pin that matches is fine");
        let (s, w) = super::desktop_words(Choice::Niri, &kde);
        assert!(s.starts_with("Pinned to Niri."));
        assert_eq!(w.unwrap(), "You picked Niri, but this session is KDE Plasma. The price-check key may refuse every press.");
    }

    #[test]
    fn moved_panel_always_stays_on_its_monitor() {
        // Acer is 1920 wide; a 460-wide panel can sit 0..=1460 from the left.
        assert_eq!(clamp_on_screen(300, 1920, 460), 300);
        assert_eq!(clamp_on_screen(-50, 1920, 460), 0, "never off the left edge");
        assert_eq!(clamp_on_screen(1800, 1920, 460), 1460, "never off the right edge");
        // Up and down too: a 700-tall panel on a 1080-tall monitor.
        assert_eq!(clamp_on_screen(900, 1080, 700), 380, "never off the bottom");
        // History open near the right edge: the panel steps left to fit.
        assert_eq!(clamp_on_screen(1460, 1920, 460 + 380), 1080);
        // A panel wider than the monitor pins to the left edge.
        assert_eq!(clamp_on_screen(100, 1000, 1400), 0);
    }

    #[test]
    fn drag_moves_one_to_one_with_the_pointer() {
        // Grabbed at (241, 315). Niri reports the total travel since the
        // grab, so each report places the panel from the GRAB point —
        // repeated reports of the same travel never add up (the old bug:
        // a real drag showed ~80 px reported again and again).
        let grabbed = (241, 315);
        assert_eq!(drag_target(grabbed, (-30.4, 80.0)), (211, 395));
        assert_eq!(drag_target(grabbed, (-30.4, 80.0)), (211, 395), "same travel, same place");
        assert_eq!(drag_target(grabbed, (0.0, 0.0)), grabbed);
    }

    #[test]
    fn a_click_is_re_aimed_when_the_window_moved_under_a_still_mouse() {
        use super::real_click_x;
        // The mouse on the Market button at x 30; the drawer opened, the
        // window's left edge moved 450 px left: the button is now at 480.
        assert_eq!(real_click_x(30.0, 1032, 582), Some(480.0));
        // Closing moves it back.
        assert_eq!(real_click_x(480.0, 582, 1032), Some(30.0));
        // Nothing moved (or a rounding pixel): the click is left alone.
        assert_eq!(real_click_x(30.0, 1032, 1032), None);
        assert_eq!(real_click_x(30.0, 1032, 1031), None);
    }

    #[test]
    fn repeated_positions_keep_the_reference() {
        use super::{fresh_report, real_click_x};
        // A real report on the Market button with the window at 1032.
        let r = fresh_report(None, 30.0, 20.0, Some(1032));
        // The drawer slides open; GTK repeats (30, 20) at each step.
        let r = fresh_report(r, 30.0, 20.0, Some(900));
        let r = fresh_report(r, 30.0, 20.0, Some(582));
        assert_eq!(r, Some((30.0, 20.0, 1032)));
        assert_eq!(real_click_x(30.0, r.unwrap().2, 582), Some(480.0), "the whole 450 px");
        // The mouse really moves: a new reference.
        assert_eq!(fresh_report(r, 200.0, 20.0, Some(582)), Some((200.0, 20.0, 582)));
    }

    #[test]
    fn a_drag_follows_the_pointer_on_both_kinds_of_desktop() {
        use super::{drag_step, DragReports::*};
        // The pointer moves 10 px right per redraw from a grab at x 100.
        // Niri reports 10, 20, 30 (since the grab); KDE reports 10 each
        // time (from where the panel is now). Both land the panel at 130.
        let grab = (100, 50);
        let mut at = grab;
        for travel in [10.0, 20.0, 30.0] {
            at = drag_step(SinceGrab, grab, at, (travel, 0.0));
        }
        assert_eq!(at, (130, 50));
        let mut at = grab;
        for _ in 0..3 {
            at = drag_step(FromHere, grab, at, (10.0, 0.0));
        }
        assert_eq!(at, (130, 50));
        // Pointer held still on KDE: the report is 0 and the panel stays.
        assert_eq!(drag_step(FromHere, grab, (130, 50), (0.0, 0.0)), (130, 50));
    }

    #[test]
    fn history_bounds_read_plainly() {
        assert_eq!(bounds_text(None, None), "");
        assert_eq!(bounds_text(Some(90.0), None), " (min 90)");
        assert_eq!(bounds_text(None, Some(2.5)), " (max 2.50)");
        assert_eq!(bounds_text(Some(90.0), Some(120.0)), " (90–120)");
    }

    #[test]
    fn button_counts_down_then_reads_search() {
        assert_eq!(super::search_button_label(7), "Search in 7s");
        assert_eq!(super::search_button_label(0), "Search");
    }

    #[test]
    fn cooldown_markup_is_calm_and_counts() {
        assert!(cooldown_markup(7).contains("held"));
        assert!(!cooldown_markup(7).contains("rate limited"), "pacing is not a refusal");
        assert!(cooldown_markup(0).contains("ready"));
    }

    #[test]
    fn countdown_markup_shows_seconds() {
        let m = rate_countdown_markup(60);
        assert!(m.contains("60"), "seconds must be visible: {m}");
        assert!(m.contains("rate limited"), "cause must be visible: {m}");
    }

    #[test]
    fn countdown_zero_announces_the_lift() {
        let m = rate_countdown_markup(0);
        assert!(m.contains("re-enabled"), "lift message expected: {m}");
    }
}

#[cfg(test)]
mod grip_tests {
    use super::*;

    #[test]
    fn grip_follows_the_pointer_one_to_one() {
        // Grabbed at 460 wide / 340 tall; the pointer has travelled 50 px
        // right and 30 px down in total.
        assert_eq!(grip_target(460, 340, 50.0, 30.0, 1000), (510, 370));
        // The same travel reported again (a redraw, no pointer motion)
        // gives the same size — it never keeps growing on its own.
        assert_eq!(grip_target(460, 340, 50.0, 30.0, 1000), (510, 370));
        assert_eq!(grip_target(460, 340, -20.0, -70.0, 1000), (440, 270));
    }

    #[test]
    fn sizes_stay_within_sane_and_on_screen_limits() {
        assert_eq!(grip_target(460, 340, -500.0, -900.0, 1000), (MIN_W, MIN_MODS_H));
        assert_eq!(grip_target(460, 340, 5000.0, 5000.0, 1000), (MAX_W, 1000));
        // two common monitors: 1080 and 1440 tall.
        assert_eq!(max_mods_height(1080), 672);
        assert_eq!(max_mods_height(1440), 1032);
        // A tiny monitor still gets a usable list.
        assert_eq!(max_mods_height(300), MIN_MODS_H);
    }
}

/// Tests that use real GTK widgets run them here: one thread that starts
/// GTK once and does every such test in turn. GTK may only be used from the
/// thread that started it, and tests run side by side on many threads, so
/// before this they crashed at random. No desktop (a build server): the
/// tests are skipped. A failed check inside still fails its own test.
#[cfg(test)]
pub(crate) fn on_gtk_thread(job: impl FnOnce() + Send + 'static) {
    use std::sync::{mpsc, Mutex, OnceLock};
    type Job = (Box<dyn FnOnce() + Send>, mpsc::Sender<std::thread::Result<()>>);
    static GTK: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    let jobs = GTK.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            let desktop = gtk4::init().is_ok();
            for (job, done) in rx {
                let outcome = if desktop { std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) } else { Ok(()) };
                let _ = done.send(outcome);
            }
        });
        Mutex::new(tx)
    });
    let (done_tx, done_rx) = mpsc::channel();
    jobs.lock().unwrap().send((Box::new(job), done_tx)).unwrap();
    if let Err(why) = done_rx.recv().unwrap() {
        std::panic::resume_unwind(why);
    }
}

#[cfg(test)]
mod sales_words_tests {
    use super::*;
    use crate::trade::SalesBudget;

    #[test]
    fn the_limit_line_is_grey_then_orange_then_red() {
        let b = |left, wait_s, back| SalesBudget { left, wait_s, back_in_s: back };
        assert_eq!(sales_limit_words(&b(Some(12), 0, Some(9000))), ("12 refreshes left (GGG's rate limit)".into(), "limit-plenty", true));
        assert_eq!(
            sales_limit_words(&b(Some(2), 0, Some(24 * 60))),
            ("2 refreshes left (GGG's rate limit) · next one back in 24 min".into(), "limit-low", true)
        );
        assert_eq!(sales_limit_words(&b(Some(1), 0, None)).0, "1 refresh left (GGG's rate limit)");
        assert_eq!(
            sales_limit_words(&b(Some(0), 0, Some(23 * 60 + 41))),
            ("GGG's rate limit reached · refresh again in 23:41".into(), "limit-out", false)
        );
        // A short window says wait, though the 3-hour one has plenty.
        assert_eq!(sales_limit_words(&b(Some(9), 41, None)), ("9 refreshes left · ready again in 0:41".into(), "limit-plenty", false));
        assert!(sales_limit_words(&b(None, 0, None)).2, "before the first check, refresh works");
    }

    #[test]
    fn times_read_plainly() {
        assert_eq!(checked_words(20, 0), "checked just now");
        assert_eq!(checked_words(5 * 60 + 10, 0), "checked 5 min ago");
        assert_eq!(checked_words(3 * 3600, 0), "checked 3 h ago");
        assert_eq!(clock_words(3725), "1:02:05");
        assert_eq!(wait_words(40), "40 s");
        assert_eq!(wait_words(23 * 60 + 1), "24 min");
    }

    #[test]
    fn a_check_without_a_cookie_says_where_to_add_it() {
        assert!(sales_fail_words(&crate::trade::SalesFail::NoCookie).contains("Settings → Trade account"));
        assert!(sales_fail_words(&crate::trade::SalesFail::NotAccepted).contains("fresh one"));
    }
}

#[cfg(test)]
mod stylesheet_tests {
    /// GTK skips any style rule it can't read, without a word on screen.
    /// Every rule in the panel's sheet must be one GTK accepts.
    #[test]
    fn gtk_reads_every_rule_in_the_panel_sheet() {
        // GTK lives on one thread for every test (see `on_gtk_thread`).
        crate::panel::on_gtk_thread(move || {
            let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let provider = gtk4::CssProvider::new();
            let e = errors.clone();
            provider.connect_parsing_error(move |_, section, err| {
                e.borrow_mut().push(format!("{} at {}", err, section.to_str()));
            });
            provider.load_from_string(&crate::theme::theme_zero().render(super::CSS));
            assert!(errors.borrow().is_empty(), "{:#?}", errors.borrow());
        });
    }

    /// A picture of History → Sales (made-up sales, the three limit
    /// lines), drawn the same way as `controls_look_sheet`.
    #[test]
    #[ignore]
    fn sales_look_sheet() {
        let Ok(dir) = std::env::var("LOOK_OUT") else { return };
        crate::panel::on_gtk_thread(move || {
            use gtk4::prelude::*;
            let t = crate::theme::theme_zero();
            let display = gtk4::gdk::Display::default().unwrap();
            let provider = gtk4::CssProvider::new();
            provider.load_from_string(&t.render(super::CSS));
            gtk4::style_context_add_provider_for_display(&display, &provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
            let side = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            side.set_widget_name("history-side");
            side.set_size_request(380, -1);
            let title = gtk4::Label::new(Some("History"));
            title.set_widget_name("price-title");
            title.set_xalign(0.0);
            side.append(&title);
            let tabs = super::glide_tabs(&["Search", "Sales"]);
            tabs.buttons[1].set_active(true);
            side.append(&tabs.bar);
            use crate::trade::SalesBudget;
            for b in [
                SalesBudget { left: Some(12), wait_s: 0, back_in_s: None },
                SalesBudget { left: Some(2), wait_s: 0, back_in_s: Some(24 * 60) },
                SalesBudget { left: Some(0), wait_s: 0, back_in_s: Some(23 * 60 + 41) },
            ] {
                let (text, class, can) = super::sales_limit_words(&b);
                let head = gtk4::Label::new(Some("Conquerors of Wraeclast · checked 5 min ago"));
                head.add_css_class("sales-head");
                head.set_xalign(0.0);
                let lim = gtk4::Label::new(Some(&text));
                lim.add_css_class("sales-limit");
                lim.add_css_class(class);
                lim.set_xalign(0.0);
                let col = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
                col.set_hexpand(true);
                col.append(&head);
                col.append(&lim);
                let r = gtk4::Button::from_icon_name("view-refresh-symbolic");
                r.add_css_class("flat");
                r.set_sensitive(can);
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                row.append(&col);
                row.append(&r);
                side.append(&row);
            }
            let body = crate::sales::parse_reply(
                r#"{"result":[
                  {"time":"2026-12-19T21:57:12+00:00","item_id":"a","item":{"league":"L","name":"Tempest Ward","typeLine":"Clandestine Jacket","baseType":"Clandestine Jacket","rarity":"Rare","ilvl":79,"implicitMods":["+12% to [Resistances|Cold Resistance]"],"explicitMods":["+85 to maximum [Life]","+31% to [Resistances|Fire Resistance]"]},"price":{"amount":1,"currency":"exalted"}},
                  {"time":"2026-12-19T21:10:00+00:00","item_id":"b","item":{"league":"L","name":"","typeLine":"Phoenix Eye Emerald","rarity":"Rare"},"price":{"amount":2,"currency":"divine"}}
                ]}"#,
                0,
            )
            .unwrap();
            let mut st = crate::sales::Store::default();
            st.merge(body.clone(), |a, c| Some(if c == "divine" { a } else { a / 300.0 }));
            let mut t = st.totals["L"].clone();
            t.divine = 4.1;
            t.items = 34;
            t.earned = [("divine".to_string(), 3.0), ("exalted".to_string(), 112.0), ("regal".to_string(), 9.0), ("chaos".to_string(), 4.0)].into_iter().collect();
            side.append(&super::sales_scoreboard(&t, 0.04, 1.6, Some(300.0), std::rc::Rc::new(std::cell::Cell::new(true))));
            let mut fr = t.clone();
            fr.divine = 2140.0;
            fr.items = 412;
            fr.first = 1_757_030_400;
            fr.last = 1_765_238_400;
            fr.mirror_on = Some(1_763_078_400);
            let mut hc = t.clone();
            hc.divine = 6.8;
            let (a, b) = ("Forbidden Rites".to_string(), "HC Forbidden Rites".to_string());
            let open: std::collections::BTreeSet<String> = ["\u{0}past".to_string(), a.clone()].into_iter().collect();
            side.append(&super::past_leagues_card(vec![(&a, &fr), (&b, &hc)], std::rc::Rc::new(std::cell::RefCell::new(open))));
            for s in &body {
                side.append(&super::sale_card(s));
            }
            let win = gtk4::Window::new();
            win.set_decorated(false);
            win.set_child(Some(&side));
            win.present();
            let ctx = gtk4::glib::MainContext::default();
            let until = std::time::Instant::now() + std::time::Duration::from_millis(800);
            while std::time::Instant::now() < until {
                ctx.iteration(false);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let paint = gtk4::WidgetPaintable::new(Some(&side));
            let snap = gtk4::Snapshot::new();
            paint.snapshot(&snap, side.width() as f64, side.height() as f64);
            let r = gtk4::gsk::CairoRenderer::new();
            r.realize(Some(&win.surface().unwrap())).unwrap();
            r.render_texture(&snap.to_node().unwrap(), None).save_to_png(format!("{dir}/sales.png")).unwrap();
            r.unrealize();
            win.destroy();
            gtk4::style_context_remove_provider_for_display(&display, &provider);
        });
    }

    /// A picture of the overlay's controls (buttons, tabs, − / +, ticks,
    /// boxes) in a few themes, for checking a look by eye. Skipped in normal
    /// runs; draw it with GTK's off-screen display so nothing opens on the
    /// desktop:
    ///   gtk4-broadwayd :5 &
    ///   GDK_BACKEND=broadway BROADWAY_DISPLAY=:5 LOOK_OUT=/some/dir \
    ///     cargo test controls_look_sheet -- --ignored
    #[test]
    #[ignore]
    fn controls_look_sheet() {
        let Ok(dir) = std::env::var("LOOK_OUT") else { return };
        crate::panel::on_gtk_thread(move || {
            use gtk4::prelude::*;
            let themes = [
                ("zero", crate::theme::theme_zero()),
                ("wraeclast", crate::theme::content_theme("wraeclast").unwrap()),
                ("light", crate::theme::content_theme("light").unwrap()),
                ("breach", crate::theme::content_theme("breach").unwrap()),
            ];
            let display = gtk4::gdk::Display::default().unwrap();
            for (word, t) in themes {
                let provider = gtk4::CssProvider::new();
                // LOOK_EXTRA: style lines to try on top (a look option).
                let extra = std::env::var("LOOK_EXTRA").unwrap_or_default();
                provider.load_from_string(&format!("{}{}{}", t.render(super::CSS), t.extra_css, extra));
                gtk4::style_context_add_provider_for_display(&display, &provider, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);

                let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
                frame.set_widget_name("price-panel");
                let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
                inner.set_widget_name("panel-main");
                frame.append(&inner);
                // Tabs.
                let tabs = super::glide_tabs(&["Search", "Sales", "Watchlist"]);
                tabs.buttons[1].set_active(true);
                inner.append(&tabs.bar);
                // Two filter lines, as the panel builds them.
                let mods = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                mods.set_widget_name("mods-section");
                let gold = t.hex("gold");
                let r1 = format!("<span foreground=\"{gold}\"><b>+37</b></span>(36-41) to maximum Energy Shield");
                let r2 = format!("<span foreground=\"{gold}\"><b>+5</b></span>(5-8) to Intelligence");
                for (on, text, min) in [(true, r1.as_str(), "33"), (false, r2.as_str(), "4.5")] {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                    row.add_css_class("mod-row");
                    let c = gtk4::CheckButton::new();
                    c.set_active(on);
                    let l = gtk4::Label::new(None);
                    l.set_markup(text);
                    l.set_wrap(true);
                    l.add_css_class("mod-label");
                    l.set_hexpand(true);
                    l.set_xalign(0.0);
                    row.append(&c);
                    row.append(&l);
                    for v in [min, "any"] {
                        let g = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                        g.add_css_class("stepper-group");
                        g.set_valign(gtk4::Align::Center);
                        let bl = super::bound_label();
                        bl.set_text(v);
                        g.append(&super::stepper_button("−"));
                        g.append(&bl);
                        g.append(&super::stepper_button("+"));
                        row.append(&g);
                    }
                    mods.append(&row);
                }
                inner.append(&mods);
                // Settings-style controls.
                let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let spin = gtk4::SpinButton::with_range(0.0, 1000.0, 10.0);
                spin.set_value(100.0);
                let dd = gtk4::DropDown::from_strings(&["Wraeclast", "Light"]);
                let entry = gtk4::PasswordEntry::new();
                entry.set_hexpand(true);
                line.append(&spin);
                line.append(&dd);
                line.append(&entry);
                inner.append(&line);
                // Buttons.
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let flat = gtk4::Button::with_label("Skip all");
                flat.add_css_class("flat");
                let off = gtk4::Button::with_label("Clear");
                off.set_sensitive(false);
                let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                spacer.set_hexpand(true);
                let search = gtk4::Button::with_label("Search");
                search.add_css_class("action");
                search.add_css_class("main-action");
                let trade = gtk4::Button::with_label("Open on Trade ↗");
                trade.add_css_class("action");
                row.append(&flat);
                row.append(&off);
                row.append(&spacer);
                row.append(&search);
                row.append(&trade);
                inner.append(&row);

                let win = gtk4::Window::new();
                win.set_decorated(false);
                win.set_default_size(400, -1);
                win.set_child(Some(&frame));
                win.present();
                let ctx = gtk4::glib::MainContext::default();
                let until = std::time::Instant::now() + std::time::Duration::from_millis(800);
                while std::time::Instant::now() < until {
                    ctx.iteration(false);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let (w, h) = (frame.width() as f64, frame.height() as f64);
                let paint = gtk4::WidgetPaintable::new(Some(&frame));
                let snap = gtk4::Snapshot::new();
                paint.snapshot(&snap, w, h);
                let node = snap.to_node().expect("something was drawn");
                let r = gtk4::gsk::CairoRenderer::new();
                r.realize(Some(&win.surface().unwrap())).unwrap();
                let tex = r.render_texture(&node, None);
                tex.save_to_png(format!("{dir}/controls-{word}.png")).unwrap();
                r.unrealize();
                win.destroy();
                gtk4::style_context_remove_provider_for_display(&display, &provider);
            }
        });
    }
}

#[cfg(test)]
mod remembered_size_tests {
    use super::*;

    /// Found 2026-12-21: change a filter, search again, and
    /// an empty strip sat under the price list (the note about the changed
    /// filter had been counted into the card's remembered height).
    #[test]
    fn a_second_search_leaves_no_strip_under_the_list() {
        crate::panel::on_gtk_thread(move || {
            let (results, status) = (gtk4::Box::new(gtk4::Orientation::Vertical, 2), Label::new(None));
            let note = Label::new(Some("You changed a filter\nPast searches"));
            note.set_visible(false);
            let card = ResultsCard::new(&results, &note, &status);
            card.show_open();
            card.rev.set_transition_type(gtk4::RevealerTransitionType::None);
            for i in 0..10 {
                results.append(&Label::new(Some(&format!("price {i}"))));
            }
            card.set_height(Some(115)); // dragged by hand
            // Lay the card out at the height it asks for; its height then.
            let lay_out = || {
                let h = card.card.measure(gtk4::Orientation::Vertical, 400).1;
                card.card.allocate(400, h, -1, None);
                h
            };
            // Nor does any text in that strip make the panel wider.
            let wide = || card.card.measure(gtk4::Orientation::Horizontal, -1).1;
            let w0 = wide();
            card.summary.set_text(&"10000 instant buyout · relaxed to “bounds relaxed” ".repeat(3));
            assert_eq!(wide(), w0, "a long count line");
            note.set_visible(true);
            assert_eq!(wide(), w0, "the note");
            note.set_visible(false);
            let first = lay_out();
            assert_eq!(card.scroll.height(), 115);
            note.set_visible(true); // a filter was changed
            assert_eq!(lay_out(), first, "the note takes no extra room");
            card.keep_size(); // Search pressed
            note.set_visible(false);
            assert_eq!(lay_out(), first, "back to its height, no strip");
            assert_eq!(card.scroll.height(), 115);
            // Even a card kept too tall: the list fills it to the edge.
            card.card.set_size_request(-1, first + 40);
            lay_out();
            assert_eq!(card.scroll.height(), 155);
            assert!(!card.card.compute_expand(gtk4::Orientation::Vertical), "the card itself doesn't stretch");
        });
    }

    /// Bug 2026-12-19: after a price check with the Market open, its
    /// search box no longer took typing (a new item closes Settings, which
    /// handed the keyboard back to the game).
    #[test]
    fn the_open_market_keeps_the_keyboard() {
        // GTK lives on one thread for every test (see `on_gtk_thread`).
        crate::panel::on_gtk_thread(move || {
            let slide = SettingsSlide::new(&gtk4::Box::new(gtk4::Orientation::Vertical, 0), &gtk4::Box::new(gtk4::Orientation::Vertical, 0));
            let market = gtk4::ToggleButton::new();
            *slide.market.borrow_mut() = Some(market.clone());
            assert!(!slide.keys_wanted(false), "nothing open: keys go to the game");
            assert!(slide.keys_wanted(true), "Settings open: typing allowed");
            market.set_active(true);
            assert!(slide.keys_wanted(false), "Market open: its search box keeps typing");
        });
    }

    /// Found 2026-12-19: Settings could be dragged so short
    /// that the section list was cut off above About. Now it stops where
    /// the whole list shows.
    #[test]
    fn settings_never_hides_the_last_section() {
        // GTK lives on one thread for every test (see `on_gtk_thread`).
        crate::panel::on_gtk_thread(move || {
            let list = gtk4::ListBox::new();
            for name in settings_sections_names() {
                list.append(&Label::new(Some(name)));
            }
            let settings = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            settings.append(&list);
            settings.set_size_request(SETTINGS_W, SETTINGS_H);
            let main = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            let slide = SettingsSlide::new(&main, &settings);
            let window = Window::new();
            window.set_child(Some(&slide.overlay));
            // The price view put away, as it is while Settings is open.
            main.set_visible(false);
            slide.resize(SETTINGS_W, 50, 2000);
            let whole_list = list.measure(gtk4::Orientation::Vertical, -1).0;
            assert!(slide.size().1 >= whole_list, "{} < {}", slide.size().1, whole_list);
            // And the size it was given is kept, not lost to the measuring.
            assert_eq!(settings.size_request().1, slide.size().1);
        });
    }

    /// With a remembered size, the first
    /// price check opened the panel much too tall and the second put it
    /// right. The stand-in for the mod list stayed on beside the list itself
    /// while the window was still hidden.
    #[test]
    fn the_first_open_is_as_tall_as_the_second() {
        // GTK lives on one thread for every test (see `on_gtk_thread`).
        crate::panel::on_gtk_thread(move || {
            let g = GripState::default();
            g.want.set((Some(402), Some(440)));
            let view = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            let mods = ScrolledWindow::new();
            view.append(&mods);
            view.append(&g.filler);
            // A window that is never shown, like the panel before it opens.
            let window = Window::new();
            window.set_child(Some(&view));
            let tall = || view.measure(gtk4::Orientation::Vertical, -1).1;
            // Nothing priced yet: the stand-in holds the height.
            mods.set_visible(false);
            g.apply(&view, &mods);
            assert_eq!(tall(), 440);
            // The first item, window still hidden: the list alone, not both.
            mods.set_visible(true);
            g.apply(&view, &mods);
            assert_eq!(tall(), 440);
            window.destroy();
        });
    }
}

#[cfg(test)]
mod home_spot_tests {
    use super::{Home, SIDE_GAP};

    /// 2026-11-18: the panel opens top left, top centre or top
    /// right. Unset or unknown config = centre.
    #[test]
    fn three_usual_spots_along_the_top() {
        assert_eq!(Home::from_config(None), Home::Centre);
        assert_eq!(Home::from_config(Some("right")), Home::Right);
        assert_eq!(Home::from_config(Some("nonsense")), Home::Centre);
        for h in Home::ALL {
            assert_eq!(Home::from_config(Some(h.word())), h, "round trip");
        }
        assert_eq!(Home::Left.x(2560, 460), SIDE_GAP);
        assert_eq!(Home::Centre.x(2560, 460), 1050);
        assert_eq!(Home::Right.x(2560, 460), 2560 - 460 - SIDE_GAP);
        assert_eq!(Home::Right.x(300, 460), 0, "never off the left edge");
    }
}

#[cfg(test)]
mod monitor_choice_tests {
    use super::monitor_choices;

    /// Brief item 2: auto first, screens by connector name, and a pinned
    /// screen that isn't plugged in stays visible.
    #[test]
    fn auto_first_then_connectors_and_a_missing_pin_stays() {
        let screens = vec![("DP-3".to_string(), "LG 2560×1440".to_string()), ("HDMI-A-1".to_string(), String::new())];
        let c = monitor_choices("auto", &screens);
        assert_eq!(c[0].0, "auto");
        assert_eq!(c[1], ("DP-3".to_string(), "DP-3 — LG 2560×1440".to_string()));
        assert_eq!(c[2].1, "HDMI-A-1");
        assert_eq!(c.len(), 3);
        let c = monitor_choices("DP-1", &screens);
        assert_eq!(c.last().unwrap(), &("DP-1".to_string(), "DP-1 (not connected)".to_string()));
    }
}

#[cfg(test)]
mod small_value_tests {
    use super::small_value;

    /// Cheap items read in exalted, not "0.0" divine.
    #[test]
    fn under_a_tenth_of_a_divine_reads_in_exalted() {
        assert_eq!(small_value(0.0525, Some(16.5)), ("16.5".into(), "exalted"));
        assert_eq!(small_value(0.00318, Some(1.0004)), ("1".into(), "exalted"));
        assert_eq!(small_value(0.1, Some(31.4)), ("0.1".into(), "divine"));
        assert_eq!(small_value(2.5, Some(785.0)), ("2.5".into(), "divine"));
        assert_eq!(small_value(0.05, None), ("0.1".into(), "divine"), "no exalted rate: divines as before");
    }
}

#[cfg(test)]
mod history_width_tests {
    use super::*;

    /// Closed, History has no width: its text must not grow tall then, or
    /// the whole panel does.
    #[test]
    fn closed_history_never_makes_the_panel_taller() {
        on_gtk_thread(|| {
            let l = history_note_label();
            l.set_text("Saved searches · Conquerors of Wraeclast\n28 from other leagues not shown");
            let tall = |w: i32| l.measure(gtk4::Orientation::Vertical, w).1;
            let narrow = l.measure(gtk4::Orientation::Horizontal, -1).0;
            assert_eq!(tall(narrow), tall(SIDEBAR_W));
            assert_eq!(tall(-1), tall(SIDEBAR_W));
        });
    }

    /// A search's new card must fit the sidebar whatever it says: it used
    /// to widen the whole window (found 2026-12-21).
    #[test]
    fn every_folder_fits_the_sidebar() {
        on_gtk_thread(|| {
            for (amount, currency) in [(1.0, "exalted"), (12345.5, "greater-jewellers-orb"), (0.5, "divine")] {
                let e = history::Entry {
                    when_utc: 1_797_800_000,
                    league: "L".into(),
                    name: "Bramble Weaver".into(),
                    base_type: "Advanced Expert Forlorn Crossbow".into(),
                    rarity: "Rare".into(),
                    filters: vec![history::FilterLine { text: "29(25-34)% increased Elemental Damage with Attacks".into(), enabled: true, min: Some(26.1), max: None, group: "Prefixes".into() }],
                    exact: true,
                    relaxed_to: None,
                    total: 10000,
                    prices: vec![history::PriceLine { amount, currency: currency.into(), divine: None }; 5],
                };
                let folder = history::Folder { key: "k".into(), entries: vec![&e; 100] };
                let open = Rc::new(RefCell::new(HistoryOpen::default()));
                open.borrow_mut().folders.insert("k".into());
                let least = folder_card(&folder, &open).measure(gtk4::Orientation::Horizontal, -1).0;
                // 24 px sidebar padding, 14 px kept for the scroll bar.
                assert!(least <= SIDEBAR_W - 38, "{amount} {currency}: needs {least} px");
            }
        });
    }
}

#[cfg(test)]
mod update_mark_tests {
    use super::*;

    // The "!" on the Updates entry: the section exists under that name (so
    // the notice opens it), and the mark is gold markup after the name.
    #[test]
    fn the_updates_entry_carries_the_mark() {
        assert!(settings_sections_names().contains(&UPDATES_SECTION));
        assert_eq!(updates_with_mark("Updates", "#e6c066"), "Updates <span foreground=\"#e6c066\"><b>!</b></span>");
    }
}

#[cfg(test)]
mod experimental_tag_tests {
    /// 2026-12-30: Sales notices and the loot-filter theme say
    /// "Experimental" in Settings, like the README.
    #[test]
    fn sales_notices_and_loot_filter_are_marked() {
        assert_eq!(super::EXPERIMENTAL, &["Sales notices", "Loot filter"]);
        crate::panel::on_gtk_thread(|| {
            assert_eq!(super::experimental_tag().text(), "Experimental");
        });
    }
}
