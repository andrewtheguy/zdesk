//! The browser's own keyboard layout, for a `wlshare` target.
//!
//! RFB sends characters, not keys: a keysym names what was typed, and the server
//! finds a key on its own keymap that types it. Every other VNC target is sent
//! the keysym a US keyboard gives the DOM `code` ([`keymap::keysym`]), which is
//! right only for someone whose layout is US. A `wlshare` target is sent the
//! character the browser's layout typed instead, which the page reports as
//! `KeyboardEvent.key` on every key event, so a QWERTZ keyboard's Z types `z` and
//! its `ě` types `ě`.
//!
//! Four things are decided here around that character:
//!
//! - **The layout's own level key.** AltGr, and Option on a Mac (which the page
//!   reports as `AltGraph` too), picks a character rather than making a chord, so
//!   its press is withheld and the characters typed under it go out bare: wlshare
//!   picks the level that types each one, and the remote never sees an Alt it would
//!   read as a shortcut. A key typed under it that is not a character — an arrow,
//!   the Option chords a Mac's page sends no character for — and a pointer button
//!   send the withheld key first, as the Alt it is on the remote.
//! - **Windows' Control.** Windows reports AltGr as Control and Alt, and its
//!   Control press arrives first; AltGr's own press lets it go again, and its
//!   release is then not sent. Only the right-hand level key does so, AltGr's
//!   place: a Mac's left Option held with Control leaves Control held, while its
//!   right Option takes a Control held before it for Windows' and lets it go.
//! - **Dead keys.** A dead key types nothing of its own: its press is dropped,
//!   and the key after it reports the character the two make.
//! - **Shortcuts.** With Control, Alt or Super held, a letter or other ASCII
//!   character goes out as the layout gave it, cased by Shift alone, so Control+Z
//!   is the key labelled Z and Caps Lock does not turn it into Control+Shift+Z. A
//!   non-ASCII character there, a Cyrillic layout's `я`, goes out as the key's US
//!   letter, as a Linux desktop matches a shortcut on such a layout.
//!
//! A key with no character — Enter, an arrow, a modifier, one the page sent
//! without one — and every key of the numeric keypad keep the US table.
//!
//! A level key sent as Alt stays Alt until it is let go of: a character typed
//! under it after an arrow goes out with Alt held, as a shortcut would.

use std::collections::HashMap;

use crate::keymap;

/// The keysym stored for a key whose press was not sent: a dead key, a level key
/// not yet sent, and Windows' Control once AltGr let it go.
pub const WITHHELD: u32 = 0;

/// The keysyms of the modifiers a shortcut is made with: Control, Alt, Super.
const SHORTCUT_MODIFIERS: [u32; 6] = [0xFFE3, 0xFFE4, 0xFFE9, 0xFFEA, 0xFFEB, 0xFFEC];

/// The DOM codes of the keys that are modifiers rather than a chord's key.
const MODIFIER_CODES: [&str; 9] = [
    "ShiftLeft",
    "ShiftRight",
    "ControlLeft",
    "ControlRight",
    "AltLeft",
    "AltRight",
    "MetaLeft",
    "MetaRight",
    "CapsLock",
];

/// The key events, `(down, keysym)` in order, that a key press sends.
///
/// `positional` is the keysym the US table gives the press, cased by Shift and
/// Caps Lock; `shift` is whether Shift is held. `held` is the engine's record of
/// the keysym sent for each held code, which this keeps.
pub fn press(
    code: String,
    key: &str,
    shift: bool,
    positional: Option<u32>,
    held: &mut HashMap<String, u32>,
) -> Vec<(bool, u32)> {
    let mut out = Vec::new();
    if key == "AltGraph" && is_alt(&code) {
        if code == "AltRight"
            && let Some(control) = held.get_mut("ControlLeft")
            && *control != WITHHELD
        {
            out.push((false, *control));
            *control = WITHHELD;
        }
        // A repeat keeps what the first press made of it: an Alt already sent
        // is still the one to let go of.
        held.entry(code).or_insert(WITHHELD);
        return out;
    }
    if key == "Dead" {
        out.extend(replaced(&code, WITHHELD, held));
        held.insert(code, WITHHELD);
        return out;
    }
    let character = if code.starts_with("Numpad") {
        None
    } else {
        single_character(key)
    };
    let sym = match character {
        Some(c) if level_withheld(held) => Some(keysym_of(c)),
        Some(c) if shortcut_held(held) => {
            if c.is_ascii_graphic() {
                let cased = if !c.is_ascii_alphabetic() {
                    c
                } else if shift {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                };
                Some(keysym_of(cased))
            } else {
                // Cased by Shift alone, like a letter: Caps Lock must not make
                // Control+Z Control+Shift+Z.
                keymap::keysym(&code, shift)
            }
        }
        Some(c) => Some(keysym_of(c)),
        None => {
            if !MODIFIER_CODES.contains(&code.as_str()) {
                out.extend(release_level(held));
            }
            positional
        }
    };
    if let Some(sym) = sym {
        out.extend(replaced(&code, sym, held));
        held.insert(code, sym);
        out.push((true, sym));
    }
    out
}

/// The release of what a held key sent, when a repeat of it sends something
/// else -- AltGr let go of while Q repeats, or Shift while a dead key's `°`
/// does -- or that stays down on the remote.
fn replaced(code: &str, sym: u32, held: &HashMap<String, u32>) -> Option<(bool, u32)> {
    held.get(code)
        .filter(|&&before| before != WITHHELD && before != sym)
        .map(|&before| (false, before))
}

/// The key event a key release sends, if any.
///
/// `fallback` is the US table's unshifted keysym, for a release whose press was
/// never seen.
pub fn release(code: &str, fallback: Option<u32>, held: &mut HashMap<String, u32>) -> Option<u32> {
    match held.remove(code) {
        Some(WITHHELD) => None,
        Some(sym) => Some(sym),
        None => fallback,
    }
}

/// Send a withheld level key as the Alt it is on the remote: the key typed under
/// it makes a chord rather than a character, or a pointer button was pressed.
pub fn release_level(held: &mut HashMap<String, u32>) -> Vec<(bool, u32)> {
    let mut out = Vec::new();
    for (code, sym) in held.iter_mut() {
        if *sym == WITHHELD
            && is_alt(code)
            && let Some(alt) = keymap::keysym(code, false)
        {
            *sym = alt;
            out.push((true, alt));
        }
    }
    out
}

fn is_alt(code: &str) -> bool {
    matches!(code, "AltLeft" | "AltRight")
}

fn level_withheld(held: &HashMap<String, u32>) -> bool {
    held.iter()
        .any(|(code, sym)| *sym == WITHHELD && is_alt(code))
}

fn shortcut_held(held: &HashMap<String, u32>) -> bool {
    held.values().any(|sym| SHORTCUT_MODIFIERS.contains(sym))
}

/// The one character a `KeyboardEvent.key` names, if it names one: `"z"`, `"ě"`,
/// `" "`, but not `"Enter"`, `"Dead"` or a control character.
fn single_character(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let c = chars.next()?;
    (chars.next().is_none() && !c.is_control()).then_some(c)
}

fn keysym_of(c: char) -> u32 {
    xkeysym::Keysym::from_char(c).raw()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{WITHHELD, press, release, release_level};
    use crate::keymap::keysym;

    /// A press as the engine makes it: the US keysym cased by Shift alone.
    fn down(code: &str, key: &str, held: &mut HashMap<String, u32>) -> Vec<(bool, u32)> {
        let shift = held.contains_key("ShiftLeft");
        press(code.into(), key, shift, keysym(code, shift), held)
    }

    fn up(code: &str, held: &mut HashMap<String, u32>) -> Option<u32> {
        release(code, keysym(code, false), held)
    }

    #[test]
    fn types_the_character_the_layout_gives() {
        let mut held = HashMap::new();
        // A QWERTZ keyboard's Z is where a US keyboard has Y.
        assert_eq!(down("KeyY", "z", &mut held), [(true, u32::from('z'))]);
        assert_eq!(up("KeyY", &mut held), Some(u32::from('z')));
        // Czech `ě` is on the US 2 key, and has a legacy keysym.
        assert_eq!(down("Digit2", "ě", &mut held), [(true, 0x01EC)]);
        assert_eq!(up("Digit2", &mut held), Some(0x01EC));
        // A character with no legacy keysym is sent as its Unicode one.
        assert_eq!(down("KeyQ", "ŵ", &mut held), [(true, 0x0100_0175)]);
    }

    #[test]
    fn a_key_with_no_character_keeps_the_us_table() {
        let mut held = HashMap::new();
        assert_eq!(down("Enter", "Enter", &mut held), [(true, 0xFF0D)]);
        assert_eq!(down("KeyA", "", &mut held), [(true, u32::from('a'))]);
        // The keypad is told apart from the row above the letters.
        assert_eq!(down("Numpad1", "1", &mut held), [(true, 0xFFB1)]);
    }

    #[test]
    fn a_dead_key_sends_nothing_and_the_next_key_the_character_they_make() {
        let mut held = HashMap::new();
        assert!(down("Equal", "Dead", &mut held).is_empty());
        assert_eq!(up("Equal", &mut held), None);
        assert_eq!(down("KeyE", "é", &mut held), [(true, 0x00E9)]);
    }

    #[test]
    fn a_shortcut_is_made_with_the_layouts_letter_cased_by_shift_alone() {
        let mut held = HashMap::new();
        down("ControlLeft", "Control", &mut held);
        // Caps Lock on: the browser says `Z`, the remote is sent Control+z.
        assert_eq!(down("KeyY", "Z", &mut held), [(true, u32::from('z'))]);
        up("KeyY", &mut held);
        down("ShiftLeft", "Shift", &mut held);
        assert_eq!(down("KeyY", "z", &mut held), [(true, u32::from('Z'))]);
    }

    #[test]
    fn a_shortcut_on_a_non_latin_layout_takes_the_us_letter() {
        let mut held = HashMap::new();
        down("ControlLeft", "Control", &mut held);
        assert_eq!(down("KeyZ", "я", &mut held), [(true, u32::from('z'))]);
    }

    #[test]
    fn windows_altgr_lets_its_control_go_and_types_bare() {
        let mut held = HashMap::new();
        assert_eq!(down("ControlLeft", "Control", &mut held), [(true, 0xFFE3)]);
        assert_eq!(down("AltRight", "AltGraph", &mut held), [(false, 0xFFE3)]);
        // Czech AltGr+E.
        assert_eq!(down("KeyE", "€", &mut held), [(true, 0x20AC)]);
        assert_eq!(up("KeyE", &mut held), Some(0x20AC));
        assert_eq!(up("ControlLeft", &mut held), None);
        assert_eq!(up("AltRight", &mut held), None);
        assert!(held.is_empty());
    }

    #[test]
    fn a_level_key_typed_with_something_else_is_sent_as_alt() {
        let mut held = HashMap::new();
        assert!(down("AltLeft", "AltGraph", &mut held).is_empty());
        // Shift does not end it: the level key's characters take Shift too.
        assert_eq!(down("ShiftLeft", "Shift", &mut held), [(true, 0xFFE1)]);
        assert_eq!(
            down("ArrowLeft", "ArrowLeft", &mut held),
            [(true, 0xFFE9), (true, 0xFF51)]
        );
        assert_eq!(up("AltLeft", &mut held), Some(0xFFE9));
    }

    #[test]
    fn a_pointer_button_sends_the_level_key_as_alt() {
        let mut held = HashMap::new();
        down("AltLeft", "AltGraph", &mut held);
        assert_eq!(release_level(&mut held), [(true, 0xFFE9)]);
        assert!(release_level(&mut held).is_empty());
        assert_eq!(held.get("AltLeft"), Some(&0xFFE9));
    }

    #[test]
    fn a_repeat_that_types_something_else_lets_go_of_what_it_typed() {
        let mut held = HashMap::new();
        down("ControlLeft", "Control", &mut held);
        down("AltRight", "AltGraph", &mut held);
        // German AltGr+Q, then AltGr let go of while Q repeats.
        assert_eq!(down("KeyQ", "@", &mut held), [(true, u32::from('@'))]);
        up("AltRight", &mut held);
        up("ControlLeft", &mut held);
        assert_eq!(
            down("KeyQ", "q", &mut held),
            [(false, u32::from('@')), (true, u32::from('q'))]
        );
        assert_eq!(up("KeyQ", &mut held), Some(u32::from('q')));
    }

    #[test]
    fn a_repeat_that_turns_dead_lets_go_of_what_it_typed() {
        let mut held = HashMap::new();
        down("ShiftLeft", "Shift", &mut held);
        // German Shift+^ is °; Shift let go of while it repeats, it is dead.
        assert_eq!(down("Backquote", "°", &mut held), [(true, 0x00B0)]);
        up("ShiftLeft", &mut held);
        assert_eq!(down("Backquote", "Dead", &mut held), [(false, 0x00B0)]);
        assert_eq!(up("Backquote", &mut held), None);
    }

    #[test]
    fn a_level_key_sent_as_alt_stays_alt_through_its_repeats() {
        let mut held = HashMap::new();
        down("AltLeft", "AltGraph", &mut held);
        down("ArrowLeft", "ArrowLeft", &mut held);
        assert!(down("AltLeft", "AltGraph", &mut held).is_empty());
        assert_eq!(up("AltLeft", &mut held), Some(0xFFE9));
    }

    #[test]
    fn a_macs_left_option_leaves_control_held() {
        let mut held = HashMap::new();
        down("ControlLeft", "Control", &mut held);
        assert!(down("AltLeft", "AltGraph", &mut held).is_empty());
        assert_eq!(held.get("ControlLeft"), Some(&0xFFE3));
    }

    #[test]
    fn caps_lock_leaves_a_non_latin_shortcut_unshifted() {
        let mut held = HashMap::new();
        down("ControlLeft", "Control", &mut held);
        // Caps Lock on: the engine's positional keysym is Z, the shortcut z.
        assert_eq!(
            press("KeyZ".into(), "Я", false, keysym("KeyZ", true), &mut held),
            [(true, u32::from('z'))]
        );
    }

    #[test]
    fn a_level_key_tapped_alone_sends_nothing() {
        let mut held = HashMap::new();
        down("AltRight", "AltGraph", &mut held);
        assert_eq!(held.get("AltRight"), Some(&WITHHELD));
        assert_eq!(up("AltRight", &mut held), None);
    }
}
