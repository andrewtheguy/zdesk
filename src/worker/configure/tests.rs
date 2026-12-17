//! The configure screens, driven key by key and read off the frame they draw.

use crossterm::event::{KeyCode, KeyEvent};

use super::*;
use crate::config::ConfigFile;

const TARGETS: &str = "\
# my machines
[[targets]]
name = \"office\"
protocol = \"rdp\"
host = \"192.168.1.20\"
username = \"andrew\"
password_ref = \"shared\"

[[targets]]
name = \"mac\"
protocol = \"vnc\"
subtype = \"ard\"
host = \"192.168.1.30\"
username = \"andrew\"
password_ref = \"shared\"

[[targets]]
name = \"pi\"
protocol = \"vnc\"
host = \"fdb8::40\"
vnc_password_ref = \"pi\"
";

struct Rig {
    _dir: tempfile::TempDir,
    configure: Configure,
    master: Master,
}

impl Rig {
    fn new(text: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // As deep as a Windows profile's temporary directory, which an error
        // that opens with the path has to make room for on every platform.
        let instance = dir
            .path()
            .join("as-long-as-a-windows-profile-temporary-directory")
            .join("work");
        std::fs::create_dir_all(&instance).unwrap();
        std::fs::write(instance.join("zdesk.toml"), text).unwrap();
        let configure = Configure::open("work", &instance, "vi".to_owned());
        Self {
            _dir: dir,
            configure,
            master: Master::default(),
        }
    }

    /// Select row `row` of Configure, which opens on its first target.
    fn select(&mut self, row: usize) {
        for _ in 0..INSTANCE_ROWS + 8 {
            self.press(KeyCode::Up);
        }
        for _ in 0..row {
            self.press(KeyCode::Down);
        }
    }

    fn press(&mut self, code: KeyCode) -> Outcome {
        self.configure
            .key(KeyEvent::from(code), &mut self.master, false)
    }

    fn keys(&mut self, codes: &[KeyCode]) {
        for code in codes {
            assert_eq!(self.press(*code), Outcome::Stay, "{code:?}");
        }
    }

    fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            self.press(KeyCode::Char(character));
        }
    }

    /// Enter on the focused text row, `text`, and Enter to keep it.
    fn fill(&mut self, text: &str) {
        self.press(KeyCode::Enter);
        self.type_text(text);
        self.press(KeyCode::Enter);
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.configure.path()).unwrap()
    }

    /// The frame at 80 by 24, one line per row, colours and cursor moves dropped.
    fn screen(&self) -> String {
        let mut frame = Vec::new();
        self.configure.render(&mut frame, 80, 24, false).unwrap();
        let text = String::from_utf8(frame).unwrap();
        let mut out = String::new();
        let mut chars = text.chars().peekable();
        while let Some(character) = chars.next() {
            if character != '\x1b' {
                out.push(character);
                continue;
            }
            chars.next();
            let mut command = String::new();
            for next in chars.by_ref() {
                command.push(next);
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
            if command.ends_with('H') {
                out.push('\n');
            }
        }
        for line in out.lines() {
            assert!(
                line.chars().count() <= 80,
                "{line:?} is wider than 80 columns"
            );
        }
        out
    }
}

fn rdp_rows() -> usize {
    // kind, name, host, port, username, domain, password, size, egfx, displays
    10
}

#[test]
fn a_refused_file_says_why_and_hands_it_to_the_editor() {
    let mut rig = Rig::new("[[targets]]\nname = \"pi\"\nprotocol = \"vcn\"\nhost = \"h\"\n");
    let screen = rig.screen();
    assert!(screen.contains("┌ invalid config"), "{screen}");
    assert!(screen.contains("unknown variant `vcn`"), "{screen}");
    assert!(screen.contains("Press Enter to edit it in vi."), "{screen}");
    assert_eq!(rig.press(KeyCode::Enter), Outcome::EditFile);

    // Still broken after the editor: the same screen, the new error.
    std::fs::write(rig.configure.path(), "[[targets]]\nname = \"pi\"\n").unwrap();
    rig.configure.edited(Ok(()));
    let screen = rig.screen();
    assert!(screen.contains("work config is still refused"), "{screen}");
    assert!(screen.contains("missing field"), "{screen}");

    // Fixed: Configure, saying so.
    std::fs::write(rig.configure.path(), crate::config::vaulted(TARGETS)).unwrap();
    rig.configure.edited(Ok(()));
    let screen = rig.screen();
    assert!(screen.contains("work config is valid"), "{screen}");
    assert!(
        screen.contains("Windows Remote Desktop           192.168.1.20:3389"),
        "{screen}"
    );
    assert!(rig.configure.take_written());
    assert_eq!(rig.press(KeyCode::Esc), Outcome::Leave(String::new()));
}

#[test]
fn configure_lists_every_section_and_the_targets() {
    let rig = Rig::new(&crate::config::vaulted(TARGETS));
    let screen = rig.screen();
    for row in [
        "branding          zDesk",
        "throughput meter  off",
        "HEVC decoder      the release archive",
        "passwords         2",
        "office           Windows Remote Desktop",
        "mac              Mac Screen Sharing · Standard",
        "pi               VNC server                       [fdb8::40]:5900",
        "+ add a target",
    ] {
        assert!(screen.contains(row), "{row}: {screen}");
    }
    assert!(!screen.contains("$ZD"), "{screen}");
}

/// A new target is asked for kind first, then only the rows its kind takes, and
/// the password typed for it is written encrypted in the same save.
#[test]
fn a_target_added_on_the_screens_is_written_with_its_password() {
    let _store = crate::keychain::empty_test_store();
    let mut rig = Rig::new(crate::worker::manager::INSTANCE_TEMPLATE);
    rig.keys(&[KeyCode::Char('a')]);
    let screen = rig.screen();
    assert!(screen.contains("What is it?"), "{screen}");
    assert!(
        screen.contains("› Windows Remote Desktop           rdp"),
        "{screen}"
    );
    assert!(screen.contains("┌ Windows Remote Desktop"), "{screen}");

    rig.keys(&[KeyCode::Enter]);
    let screen = rig.screen();
    assert!(
        screen.contains("Windows Remote Desktop · protocol = \"rdp\""),
        "{screen}"
    );
    assert!(screen.contains("graphics pipeline on"), "{screen}");
    assert!(!screen.contains("vnc password"), "{screen}");
    assert!(
        screen.contains("chosen in the browser's picker, not here:"),
        "{screen}"
    );

    // name, host, then the size row refusing a value the parse would.
    rig.fill("office");
    rig.press(KeyCode::Down);
    rig.fill("office.lan");
    rig.keys(&[KeyCode::Down, KeyCode::Down]);
    rig.fill("andrew");
    rig.keys(&[KeyCode::Down, KeyCode::Down, KeyCode::Down]);
    rig.press(KeyCode::Enter);
    rig.type_text("2560×1440");
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(
        screen.contains("✗ size \"2560×1440\" is not a width by a height"),
        "{screen}"
    );
    for _ in 0.."2560×1440".chars().count() {
        rig.press(KeyCode::Backspace);
    }
    rig.type_text("2560x1440");
    rig.press(KeyCode::Enter);

    // Saving without the password says it is needed.
    rig.press(KeyCode::Char('s'));
    assert!(
        rig.screen().contains("password ref is required"),
        "{}",
        rig.screen()
    );

    // The password ref row: a new one, typed twice.
    rig.keys(&[KeyCode::Up]);
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(screen.contains("› a new one"), "{screen}");
    rig.press(KeyCode::Enter);
    rig.configure.key(
        KeyEvent::new(KeyCode::Char('u'), crossterm::event::KeyModifiers::CONTROL),
        &mut rig.master,
        false,
    );
    let screen = rig.screen();
    assert!(
        screen.contains("kept as    office_"),
        "Ctrl+U types nothing: {screen}"
    );
    rig.press(KeyCode::Enter);
    rig.type_text("hunter2");
    rig.press(KeyCode::Enter);
    rig.type_text("hunter3");
    rig.press(KeyCode::Enter);
    assert!(
        rig.screen().contains("the two do not match"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Backspace);
    rig.type_text("2");
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(screen.contains("password ref      office"), "{screen}");
    assert!(!screen.contains("hunter"), "{screen}");

    rig.press(KeyCode::Char('s'));
    let screen = rig.screen();
    assert!(
        screen.contains("work › configure › new target office"),
        "{screen}"
    );
    assert!(screen.contains("+ name = \"office\""), "{screen}");
    assert!(screen.contains("+ size = \"2560x1440\""), "{screen}");
    assert!(screen.contains("✓ zDesk reads the result"), "{screen}");
    assert!(
        !screen.contains("port"),
        "a default is not written: {screen}"
    );
    // The first password gives the file its [master]; scrolled down, the
    // password's line, its value hidden.
    rig.keys(&[KeyCode::Down; 6]);
    let screen = rig.screen();
    assert!(screen.contains("+ [master]"), "{screen}");
    assert!(screen.contains("+ office = \"…\""), "{screen}");

    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(screen.contains("saved office"), "{screen}");
    assert!(screen.contains("› office"), "{screen}");
    let file = rig.file();
    assert!(file.starts_with("# A zdesk local instance."), "{file}");
    assert!(!file.contains("hunter"), "{file}");
    let parsed = ConfigFile::parse_with(&file, crate::config::Audience::Worker).unwrap();
    let key = parsed.key(rig.master.get().unwrap()).unwrap();
    assert_eq!(
        key.decrypt("office", &parsed.passwords["office"]).unwrap(),
        "hunter2"
    );
    assert!(rig.configure.take_written());
}

/// The password ref row offers the passwords the file already has, with who uses
/// them, and choosing one writes only the name.
#[test]
fn a_password_another_target_names_is_reused_not_typed() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    // Configure → pi → its password ref row.
    rig.select(INSTANCE_ROWS + 2);
    rig.keys(&[KeyCode::Enter]);
    let screen = rig.screen();
    assert!(screen.contains("work › configure › pi"), "{screen}");
    assert!(screen.contains("vnc password ref  pi"), "{screen}");
    // name, host, port, username, password
    rig.keys(&[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Down]);
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(
        screen.contains("shared           used by office, mac"),
        "{screen}"
    );
    rig.keys(&[KeyCode::Down, KeyCode::Down]);
    rig.press(KeyCode::Enter);
    assert!(
        rig.screen().contains("password ref      shared"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Char('s'));
    let screen = rig.screen();
    assert!(screen.contains("+ password_ref = \"shared\""), "{screen}");
    assert!(
        !screen.contains("[passwords]"),
        "nothing typed, nothing encrypted: {screen}"
    );
}

#[test]
fn a_shared_password_says_who_else_a_change_reaches() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(INSTANCE_ROWS);
    rig.keys(&[KeyCode::Enter]);
    assert!(
        rig.screen().contains("password ref      shared"),
        "{}",
        rig.screen()
    );
    assert!(rig.screen().contains("also mac"), "{}", rig.screen());
    for _ in 0..5 {
        rig.press(KeyCode::Down);
    }
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(screen.contains("› keep shared"), "{screen}");
    assert!(
        screen.contains("change shared, for all 2 targets"),
        "{screen}"
    );
    assert!(screen.contains("a new one, for office alone"), "{screen}");
}

/// A config left by another account's master password, its `[master]` removed and
/// each named password emptied, is still read, and a password set from a form
/// starts a new `[master]` for it.
#[test]
fn passwords_emptied_without_their_master_are_set_again_from_the_forms() {
    let _store = crate::keychain::empty_test_store();
    let text = format!("{TARGETS}\n[passwords]\nshared = \"\"\npi = \"\"\n");
    let mut rig = Rig::new(&text);
    rig.select(INSTANCE_ROWS + 2);
    rig.keys(&[KeyCode::Enter]);
    // name, host, port, username, password, vnc password
    for _ in 0..5 {
        rig.press(KeyCode::Down);
    }
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(screen.contains("change pi"), "{screen}");
    rig.keys(&[KeyCode::Down, KeyCode::Enter]);
    rig.type_text("raspberry");
    rig.press(KeyCode::Enter);
    rig.type_text("raspberry");
    rig.press(KeyCode::Enter);
    rig.press(KeyCode::Char('s'));
    assert!(rig.screen().contains("+ [master]"), "{}", rig.screen());
    rig.press(KeyCode::Enter);
    let file = rig.file();
    assert!(file.contains("[master]"), "{file}");
    assert!(file.contains("pi = \"$ZD;"), "{file}");
    assert!(file.contains("shared = \"\""), "{file}");
    crate::worker::check(&file).unwrap();
}

/// The rows follow the kind and the switches others depend on.
#[test]
fn the_rows_follow_the_kind_and_the_switches() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(INSTANCE_ROWS + 1);
    rig.keys(&[KeyCode::Enter]);
    let screen = rig.screen();
    assert!(
        screen.contains("Mac Screen Sharing · Standard · protocol = \"vnc\", subtype = \"ard\""),
        "{screen}"
    );
    assert!(!screen.contains("  size "), "{screen}");
    assert!(
        screen.contains("one screen at a time") || screen.contains("passed through"),
        "{screen}"
    );
    // name, host, port, username, password, virtual display
    for _ in 0..5 {
        rig.press(KeyCode::Down);
    }
    rig.press(KeyCode::Char(' '));
    let screen = rig.screen();
    assert!(screen.contains("virtual display   on"), "{screen}");
    assert!(screen.contains("  size              1440x900"), "{screen}");
    assert!(
        screen.contains("resize"),
        "the picker now offers a size: {screen}"
    );

    // Kind changed to Windows: its rows, its heading.
    rig.keys(&[KeyCode::Up; 6]);
    rig.keys(&[KeyCode::Enter]);
    assert!(
        rig.screen().contains("the form keeps what it can"),
        "{}",
        rig.screen()
    );
    rig.keys(&[KeyCode::Up, KeyCode::Enter]);
    let screen = rig.screen();
    assert!(
        screen.contains("Windows Remote Desktop · protocol = \"rdp\""),
        "{screen}"
    );
    assert!(screen.contains("domain"), "{screen}");
    assert!(!screen.contains("virtual display "), "{screen}");
    rig.press(KeyCode::Char('s'));
    let screen = rig.screen();
    assert!(screen.contains("- subtype = \"ard\""), "{screen}");
    assert!(
        screen.contains("+ protocol = \"rdp\"") || screen.contains("- protocol = \"vnc\""),
        "{screen}"
    );

    // Back, then away with unsaved changes: asked first.
    rig.press(KeyCode::Esc);
    rig.press(KeyCode::Esc);
    assert!(
        rig.screen().contains("discard the changes to mac?"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Char('y'));
    assert!(rig.screen().contains("› mac"), "{}", rig.screen());
    assert!(rig.file().contains("subtype = \"ard\""));
}

/// wlshare's picker choices run past a line, and are wrapped rather than cut.
#[cfg(feature = "wlshare")]
#[test]
fn the_picker_choices_wrap_to_the_screen() {
    let mut rig = Rig::new(crate::worker::manager::INSTANCE_TEMPLATE);
    rig.keys(&[
        KeyCode::Char('a'),
        KeyCode::Down,
        KeyCode::Down,
        KeyCode::Down,
    ]);
    rig.keys(&[KeyCode::Enter]);
    let screen = rig.screen();
    assert!(
        screen.contains("wlshare · protocol = \"vnc\", subtype = \"wlshare\""),
        "{screen}"
    );
    // The last choice comes through whole, wherever the lines break.
    let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        words.contains("wlshare's lossless tiles passed through"),
        "{screen}"
    );
}

#[test]
fn the_pipeline_off_holds_one_display() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(INSTANCE_ROWS);
    rig.keys(&[KeyCode::Enter]);
    rig.keys(&[KeyCode::Down; 9]);
    rig.press(KeyCode::Right);
    assert!(
        rig.screen().contains("virtual displays  2"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Up);
    rig.press(KeyCode::Char(' '));
    let screen = rig.screen();
    assert!(screen.contains("graphics pipeline off"), "{screen}");
    assert!(screen.contains("virtual displays  1"), "{screen}");
    assert!(screen.contains("needs the pipeline"), "{screen}");
    assert_eq!(rdp_rows(), 10);
}

/// A file saved elsewhere while the review was open is not written over.
#[test]
fn a_file_changed_on_disk_is_not_written_over() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(0);
    rig.keys(&[KeyCode::Enter]);
    rig.fill("Home");
    rig.press(KeyCode::Char('s'));
    assert!(
        rig.screen().contains("+ text = \"Home\""),
        "{}",
        rig.screen()
    );
    let by_hand = format!("{}\n# by hand\n", rig.file());
    std::fs::write(rig.configure.path(), &by_hand).unwrap();
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(
        screen.contains("changed on disk since it was opened; nothing was written"),
        "{screen}"
    );
    assert!(screen.contains("R reload, losing these edits"), "{screen}");
    assert_eq!(rig.file(), by_hand);
    rig.press(KeyCode::Char('R'));
    assert!(
        rig.screen().contains("branding          zDesk"),
        "{}",
        rig.screen()
    );
}

#[test]
fn targets_move_at_once_and_delete_through_the_review() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(INSTANCE_ROWS + 1);
    rig.press(KeyCode::Char('K'));
    let screen = rig.screen();
    assert!(screen.contains("moved mac"), "{screen}");
    assert!(screen.contains("› mac"), "{screen}");
    let file = rig.file();
    assert!(
        file.find("name = \"mac\"") < file.find("name = \"office\""),
        "{file}"
    );

    rig.keys(&[KeyCode::Down, KeyCode::Down]);
    rig.press(KeyCode::Char('D'));
    let screen = rig.screen();
    assert!(screen.contains("› delete pi"), "{screen}");
    assert!(screen.contains("- name = \"pi\""), "{screen}");
    assert!(
        screen.contains("- pi = \"…\""),
        "its unused password goes too: {screen}"
    );
    rig.press(KeyCode::Enter);
    assert!(rig.screen().contains("deleted pi"), "{}", rig.screen());
    assert!(!rig.file().contains("pi"));
}

#[test]
fn a_password_in_use_is_not_deleted_and_a_rename_follows_it() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(PASSWORDS_ROW);
    rig.keys(&[KeyCode::Enter]);
    let screen = rig.screen();
    assert!(
        screen.contains("pi               pi (vnc password)"),
        "{screen}"
    );
    assert!(screen.contains("shared           office, mac"), "{screen}");
    rig.press(KeyCode::Down);
    rig.press(KeyCode::Char('D'));
    assert!(
        rig.screen()
            .contains("shared is used by office, mac; give them another password first"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Char('n'));
    rig.type_text("account");
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(screen.contains("+ password_ref = \"account\""), "{screen}");
    rig.press(KeyCode::Enter);
    assert_eq!(rig.file().matches("password_ref = \"account\"").count(), 2);
}

/// The password list adds one no target names yet: to a file with none, where it
/// writes the `[master]` too, and beside others, whose names it does not take.
#[test]
fn a_password_is_added_from_the_password_list() {
    let _store = crate::keychain::empty_test_store();
    let mut rig = Rig::new("");
    rig.select(PASSWORDS_ROW);
    rig.keys(&[KeyCode::Enter]);
    assert!(rig.screen().contains("none yet; a adds one"));

    rig.keys(&[KeyCode::Char('a')]);
    let screen = rig.screen();
    assert!(screen.contains("a new password"), "{screen}");
    assert!(!screen.contains("none yet"), "{screen}");
    let add = |rig: &mut Rig, name: &str, secret: &str| {
        for text in [name, secret, secret] {
            rig.type_text(text);
            rig.press(KeyCode::Enter);
        }
    };
    add(&mut rig, "common", "hunter2");
    let screen = rig.screen();
    assert!(screen.contains("new password common"), "{screen}");
    assert!(!rig.file().contains("common"), "written before the review");
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(screen.contains("saved common"), "{screen}");

    let file = rig.file();
    assert!(!file.contains("hunter2"), "{file}");
    let parse = |text: &str| ConfigFile::parse_with(text, crate::config::Audience::Worker).unwrap();
    let parsed = parse(&file);
    let key = parsed.key(rig.master.get().unwrap()).unwrap();
    assert_eq!(
        key.decrypt("common", &parsed.passwords["common"]).unwrap(),
        "hunter2"
    );

    // Its name again is refused, and the one there is left as it was.
    rig.select(PASSWORDS_ROW);
    rig.keys(&[KeyCode::Enter, KeyCode::Char('a')]);
    add(&mut rig, "common", "other");
    let screen = rig.screen();
    assert!(
        screen.contains("[passwords] already has common"),
        "{screen}"
    );
    assert_eq!(rig.file(), file);
    rig.keys(&[KeyCode::Esc]);
    assert!(rig.screen().contains("no target"), "{}", rig.screen());

    rig.keys(&[KeyCode::Char('a')]);
    add(&mut rig, "lab", "other");
    rig.press(KeyCode::Enter);
    assert_eq!(parse(&rig.file()).passwords.len(), 2);
}

#[test]
fn the_instance_sections_save_through_their_forms() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(1);
    rig.keys(&[KeyCode::Enter]);
    let screen = rig.screen();
    assert!(
        screen.contains("work › configure › throughput meter"),
        "{screen}"
    );
    assert!(screen.contains("recording         off"), "{screen}");
    rig.press(KeyCode::Char(' '));
    rig.keys(&[KeyCode::Down, KeyCode::Down]);
    rig.press(KeyCode::Enter);
    rig.type_text("0");
    rig.press(KeyCode::Enter);
    assert!(
        rig.screen().contains("✗ at least one record"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Esc);
    rig.press(KeyCode::Char('s'));
    assert!(
        rig.screen().contains("+ enabled = true"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Enter);
    assert!(
        rig.file().contains("[meter]\nenabled = true\n"),
        "{}",
        rig.file()
    );
    assert!(
        rig.screen().contains("throughput meter  on"),
        "{}",
        rig.screen()
    );

    rig.keys(&[KeyCode::Down, KeyCode::Enter, KeyCode::Enter]);
    rig.type_text("missing.tar.gz");
    rig.press(KeyCode::Enter);
    assert!(rig.screen().contains("✗ no file at"), "{}", rig.screen());
}

/// A shared password changed and then left for another is not changed for the
/// targets that keep it.
#[test]
fn a_change_left_for_another_password_is_dropped() {
    let _store = crate::keychain::empty_test_store();
    let text = format!(
        "{TARGETS}\n[[targets]]\nname = \"lab\"\nprotocol = \"rdp\"\nhost = \"lab\"\nusername = \"u\"\npassword_ref = \"lab\"\n"
    );
    let mut rig = Rig::new(&crate::config::vaulted(&text));
    let before = rig.file();
    rig.select(INSTANCE_ROWS);
    rig.keys(&[KeyCode::Enter]);
    // name, host, port, username, domain, password
    for _ in 0..5 {
        rig.press(KeyCode::Down);
    }
    rig.keys(&[KeyCode::Enter, KeyCode::Down, KeyCode::Enter]);
    assert!(rig.screen().contains("change shared"), "{}", rig.screen());
    rig.type_text("rotated");
    rig.press(KeyCode::Enter);
    rig.type_text("rotated");
    rig.press(KeyCode::Enter);
    assert!(
        rig.screen().contains("typed; written on save"),
        "{}",
        rig.screen()
    );
    // Then lab's password instead: keep, change, new, lab.
    rig.press(KeyCode::Enter);
    rig.keys(&[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    assert!(
        rig.screen().contains("password ref      lab"),
        "{}",
        rig.screen()
    );
    rig.press(KeyCode::Char('s'));
    let screen = rig.screen();
    assert!(screen.contains("+ password_ref = \"lab\""), "{screen}");
    assert!(
        !screen.contains("shared = "),
        "the shared password is left as it was: {screen}"
    );
    rig.press(KeyCode::Enter);
    let shared = |text: &str| {
        text.lines()
            .find(|line| line.starts_with("shared = "))
            .map(str::to_owned)
    };
    assert_eq!(shared(&rig.file()), shared(&before));
}

/// A password left on a row the target's kind no longer shows is not written,
/// so the save does not ask the keychain for the master password either.
#[test]
fn a_password_left_on_a_hidden_row_needs_no_master() {
    let _store = crate::keychain::empty_test_store();
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    let mut draft = TargetDraft::read(rig.configure.document(), 2).unwrap();
    draft.secrets.insert("pi".to_owned(), "rotated".to_owned());
    draft.kind = Kind::Rdp;
    draft.username = "me".to_owned();
    draft.password = Some("shared".to_owned());
    let draft = Draft::Target(Box::new(draft));
    let (.., candidate) = rig
        .configure
        .form_candidate(&draft, &mut rig.master)
        .unwrap();
    assert!(
        !candidate.text.contains("vnc_password_ref"),
        "{}",
        candidate.text
    );
    assert!(crate::keychain::load().unwrap().is_none());
}

/// Values are refused as they are typed where the save would refuse them, and
/// a target the screens cannot read is left to the file.
#[test]
fn values_the_save_refuses_are_refused_as_typed() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(INSTANCE_ROWS);
    rig.keys(&[KeyCode::Enter]);
    // name, host, port, username, domain, password, size
    for _ in 0..6 {
        rig.press(KeyCode::Down);
    }
    rig.press(KeyCode::Enter);
    rig.type_text("1920x0");
    rig.press(KeyCode::Enter);
    assert!(
        rig.screen().contains("✗ a width and a height"),
        "{}",
        rig.screen()
    );

    let mut rig = Rig::new(crate::worker::manager::INSTANCE_TEMPLATE);
    rig.select(1);
    rig.keys(&[KeyCode::Enter, KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
    rig.type_text("10000000000000000000");
    rig.press(KeyCode::Enter);
    assert!(
        rig.screen().contains("✗ a number of records"),
        "{}",
        rig.screen()
    );

    let mut rig = Rig::new("targets = [{ name = \"v\", protocol = \"vnc\", host = \"h\" }]\n");
    rig.select(INSTANCE_ROWS);
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    assert!(
        screen.contains("not written as [[targets]] tables"),
        "{screen}"
    );
    assert!(!screen.contains("What is it?"), "{screen}");
}

/// An archive `[hevc_wasm]` names that is not there is said to be refused,
/// since the worker will not start on it.
#[test]
fn a_named_archive_that_is_missing_is_refused() {
    let rig = Rig::new("[hevc_wasm]\narchive = \"gone.tar.gz\"\n");
    assert!(
        rig.screen().contains("refused: Enter says why"),
        "{}",
        rig.screen()
    );
}

/// The review stops scrolling at its last line, so one Up moves it back.
#[test]
fn the_review_scroll_stops_at_the_end() {
    let mut rig = Rig::new(&crate::config::vaulted(TARGETS));
    rig.select(INSTANCE_ROWS + 2);
    rig.press(KeyCode::Char('D'));
    let first = rig.screen();
    for _ in 0..50 {
        rig.press(KeyCode::Down);
    }
    let end = rig.screen();
    rig.press(KeyCode::Up);
    assert_ne!(rig.screen(), end);
    assert_ne!(first, end);
}

/// A password change the file refuses is said in its panel, which keeps what
/// was typed.
#[test]
fn a_refused_password_change_keeps_its_panel() {
    let _store = crate::keychain::empty_test_store();
    let foreign = crate::vault::MasterPassword::new("another account's".to_owned()).unwrap();
    let (section, key) = crate::vault::Key::create(&foreign).unwrap();
    let text = format!(
        "{TARGETS}\n[master]\nsalt = \"{}\"\ncheck = \"{}\"\n\n[passwords]\npi = \"{}\"\nshared = \"{}\"\n",
        section.salt,
        section.check,
        key.encrypt("one").unwrap(),
        key.encrypt("two").unwrap()
    );
    let mut rig = Rig::new(&text);
    rig.select(PASSWORDS_ROW);
    rig.keys(&[KeyCode::Enter, KeyCode::Enter]);
    rig.type_text("three");
    rig.press(KeyCode::Enter);
    rig.type_text("three");
    rig.press(KeyCode::Enter);
    let screen = rig.screen();
    // The reason comes through whole, wherever the panel's rows break.
    let words = screen
        .split_whitespace()
        .filter(|word| *word != "│")
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        words.contains("was encrypted under another account's master password"),
        "{screen}"
    );
    assert!(screen.contains("change pi"), "{screen}");
    assert!(screen.contains("•••••"), "{screen}");
}

/// Chinese has no spaces to break at, and each character takes two columns: a
/// line breaks between characters by the columns they take, never inside one.
#[test]
fn chinese_wraps_by_the_columns_it_takes() {
    let text = t!(
        "configure.kind.about.ard_high_performance",
        locale = "zh-CN"
    );
    let lines = wrap(&text, 20);
    assert!(lines.len() > 1, "{lines:?}");
    for line in &lines {
        assert!(columns(line) <= 20, "{line:?} takes {}", columns(line));
    }
    assert_eq!(
        lines.concat().replace(' ', ""),
        text.replace(' ', ""),
        "nothing is lost"
    );
    // English still breaks at its spaces.
    assert_eq!(wrap("one two three", 8), ["one two", "three"]);
    // A run of Chinese after English breaks inside the run, not at the space
    // before it, so the line is used.
    assert_eq!(wrap("on 一二三四五", 8), ["on 一二", "三四五"]);
    // A character wider than the line is a line of its own, and the wrap
    // moves on past it.
    assert_eq!(wrap("a ⸻ b", 2), ["a", "⸻", "b"]);
}

/// A form's values line up under each other in every language: a Chinese label,
/// two columns a character, is padded to the same column as an English one.
#[test]
fn a_chinese_label_takes_the_columns_of_an_english_one() {
    let value = |label: &str| {
        let lead: String = form_row(false, label, "x", false, "")
            .iter()
            .map(|(text, ..)| text.as_str())
            .collect();
        columns(&lead[..lead.rfind('x').unwrap()])
    };
    let english = value(&t!("configure.field.password", locale = "en"));
    for language in ["zh-CN", "zh-TW"] {
        let label = t!("configure.field.password", locale = language);
        assert_ne!(label.len(), columns(&label), "{label} is wide");
        assert_eq!(value(&label), english, "{language}");
    }
    // One wider than its columns keeps a space after it.
    let long = "很长很长很长很长很长的标签";
    assert!(columns(long) > 18);
    assert_eq!(value(long), 2 + columns(long) + 1);
}
