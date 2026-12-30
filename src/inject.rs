// In-game key injection via a kernel-level uinput virtual keyboard.
//
// Why not wtype? Empirically (2026-11-10): PoE2-under-Proton treats EVERY
// synthetic keypress from a Wayland virtual keyboard as "close UI" — a bare
// `z` slammed the stash shut. The Wayland virtual-keyboard protocol is a
// dead end in-game. Kernel-level uinput was proven working earlier; it presents a real input device, which Proton accepts.
//
// Design note: the device is created fresh for each injection and destroyed
// immediately after. The design's old "warm persistent instance" carried a
// game-launch wedge scare; an ephemeral device never exists at game launch.

use anyhow::{Context, Result};
use std::time::Duration;

// Raw kernel key codes (linux/input-event-codes.h)
const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTALT: u16 = 56;
const KEY_C: u16 = 46;

/// The copy keys, pressed into the game through one throwaway uinput
/// keyboard: Ctrl+Alt+C first, and plain Ctrl+C when that brings nothing.
///
/// Ctrl+Alt+C, not Ctrl+C (2026-11-18): it is the game's ADVANCED
/// copy, the only one that labels each mod Prefix / Suffix / Implicit and
/// shows its tier and roll range. Before, the advanced copy arrived only by
/// luck (Alt still held from Ctrl+Alt+D); with any other key bind the
/// panel's Prefixes / Suffixes groups would collapse into "Mods".
///
/// Plain Ctrl+C as the fallback (found and proven 2026-12-19): in the
/// inventory the game ignores Ctrl+Alt+C on some currency (abyss bones,
/// Artificer's Orb) but copies it with Ctrl+C.
pub struct CopyKeys {
    device: evdev::uinput::VirtualDevice,
}

impl CopyKeys {
    /// Wait `delay_ms` (lets the trigger keybind's physical keys fully
    /// release), then make the keyboard.
    pub fn new(delay_ms: u64) -> Result<Self> {
        // Fingers-off period: physical modifier release before we inject.
        std::thread::sleep(Duration::from_millis(delay_ms));
        let keys = evdev::AttributeSet::from_iter([evdev::Key::KEY_LEFTCTRL, evdev::Key::KEY_LEFTALT, evdev::Key::KEY_C]);
        let device = evdev::uinput::VirtualDeviceBuilder::new()?
            .name("exiled-overlay-vk")
            .with_keys(&keys)?
            .build()
            .context("creating uinput device — is /dev/uinput writable (user in 'input' group)?")?;
        // Give the compositor a beat to enumerate the fresh device.
        std::thread::sleep(Duration::from_millis(120));
        Ok(CopyKeys { device })
    }

    /// Ctrl+Alt+C: the advanced copy.
    pub fn advanced_copy(&mut self) -> Result<()> {
        self.chord(&[KEY_LEFTCTRL, KEY_LEFTALT])
    }

    /// Ctrl+C: the plain copy.
    pub fn plain_copy(&mut self) -> Result<()> {
        self.chord(&[KEY_LEFTCTRL])
    }

    /// Hold the modifiers, tap C, let go of everything.
    fn chord(&mut self, mods: &[u16]) -> Result<()> {
        let press = |code: u16| evdev::InputEvent::new(evdev::EventType::KEY, code, 1);
        let release = |code: u16| evdev::InputEvent::new(evdev::EventType::KEY, code, 0);
        for (i, m) in mods.iter().enumerate() {
            self.device.emit(&[press(*m)])?;
            std::thread::sleep(Duration::from_millis(if i == 0 { 20 } else { 40 }));
        }
        if mods.len() == 1 {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.device.emit(&[press(KEY_C)])?;
        std::thread::sleep(Duration::from_millis(60));
        let mut up = vec![release(KEY_C)];
        up.extend(mods.iter().rev().map(|m| release(*m)));
        self.device.emit(&up)?;
        // Small tail so the release reaches consumers before anything else.
        std::thread::sleep(Duration::from_millis(60));
        Ok(())
    }
}
