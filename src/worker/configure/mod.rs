//! The configure screens: an instance's `zdesk.toml` edited in the TUI.
//!
//! `e` opens them. A file the worker's strict check refuses opens a screen that
//! says why and hands the file to the editor, since nothing here can know what a
//! broken file meant; `f` hands any file to the editor. Otherwise the file is one
//! list of what it holds, each section with a form that shows only the keys its
//! kind takes, checks each value as it is kept, and saves through a review of the
//! exact lines the file gets. See [`document`] for how a change is made and
//! written.

mod diff;
mod document;
mod fields;

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use crossterm::style::Color;

use self::diff::Change;
use self::document::{Candidate, Document, Opened, TargetDraft, WriteError};
use self::fields::{Field, Kind, TARGET_FIELDS};
use super::manager::{Master, VERSION, describe_offers, key_bar, line, spans};
use crate::config::{DEFAULT_BRANDING, DEFAULT_SIZE};

/// What the control plane does after a key the screens took.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Stay,
    /// Back to the instance list, with what to say there, if anything.
    Leave(String),
    /// Hand the file to the editor, then call [`Configure::edited`].
    EditFile,
    /// Restart the instance onto the saved file, then call [`Configure::say`].
    Restart,
}

/// The configure screens for one instance.
pub(super) struct Configure {
    name: String,
    dir: PathBuf,
    editor: String,
    document: Option<Box<Document>>,
    decoder: Decoder,
    screen: Screen,
    /// What the status line says in place of the screen's own sentence, and
    /// whether it is a refusal; the next key clears it.
    message: Option<(String, bool)>,
    /// Whether the file was written or edited since the control plane last asked.
    written: bool,
}

/// Whether the software HEVC decoder an instance would load is there.
enum Decoder {
    Found,
    Missing,
    Refused(String),
}

enum Screen {
    Invalid {
        error: String,
    },
    Overview {
        selected: usize,
    },
    /// The list of kinds, for a new target or for the form it was opened from.
    Kinds {
        selected: usize,
        form: Option<Box<Form>>,
    },
    Form(Box<Form>),
    Passwords {
        selected: usize,
        panel: Option<Panel>,
    },
    Review(Box<Review>),
}

struct Form {
    draft: Draft,
    focus: usize,
    /// The focused text row's value as it is typed.
    editing: Option<String>,
    /// Why the value typed was not kept, under its row.
    error: Option<String>,
    panel: Option<Panel>,
    dirty: bool,
    /// Asking whether to discard the changes.
    asking: bool,
}

enum Draft {
    Target(Box<TargetDraft>),
    Branding {
        text: String,
        logo: String,
    },
    Meter {
        enabled: bool,
        database: String,
        records: String,
    },
    Archive {
        archive: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Target(Field),
    BrandingText,
    BrandingLogo,
    MeterEnabled,
    MeterDatabase,
    MeterRecords,
    Archive,
}

/// What a row's value is and how it changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    Text,
    Switch,
    Count,
    Kind,
    Secret,
    Fixed,
}

/// A password's panel, under its row or the password list.
enum Panel {
    Choose {
        field: Field,
        choices: Vec<Choice>,
        selected: usize,
    },
    Type(Typing),
    Rename {
        from: String,
        to: String,
        error: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Keep(String),
    Change(String),
    New,
    Use(String),
    Clear,
}

/// A password typed twice, masked, under a name.
struct Typing {
    /// The form row it is for, or `None` on the password list.
    field: Option<Field>,
    name: String,
    /// A value changed under its own name rather than a new one named here.
    fixed: bool,
    password: String,
    again: String,
    focus: usize,
    error: Option<String>,
}

struct Review {
    title: String,
    /// What the status line says once it is written.
    done: String,
    /// The row Configure selects once it is written.
    select: usize,
    candidate: Candidate,
    offset: usize,
    back: Screen,
    /// The file was saved elsewhere since it was read.
    changed: bool,
}

/// The rows of Configure above the targets.
const INSTANCE_ROWS: usize = 4;
const PASSWORDS_ROW: usize = 3;

impl Configure {
    pub(super) fn open(name: &str, dir: &Path, editor: String) -> Self {
        let mut configure = Self {
            name: name.to_owned(),
            dir: dir.to_owned(),
            editor,
            document: None,
            decoder: Decoder::Missing,
            screen: Screen::Overview { selected: 0 },
            message: None,
            written: false,
        };
        configure.load(INSTANCE_ROWS);
        configure
    }

    pub(super) fn instance(&self) -> &str {
        &self.name
    }

    pub(super) fn path(&self) -> PathBuf {
        super::Instance::new(&self.dir).config_path()
    }

    /// Say `text` on the status line, as a refusal if `error`.
    pub(super) fn say(&mut self, text: String, error: bool) {
        self.message = Some((text, error));
    }

    /// Whether the file changed since the last call, for the list to check it again.
    pub(super) fn take_written(&mut self) -> bool {
        std::mem::take(&mut self.written)
    }

    /// The editor closed: read the file again, and open whichever screen it
    /// now calls for.
    pub(super) fn edited(&mut self, edited: anyhow::Result<()>) {
        self.written = true;
        self.load(INSTANCE_ROWS);
        let name = &self.name;
        self.message = Some(match (edited, &self.screen) {
            (Err(error), _) => (format!("{error:#}"), true),
            (Ok(()), Screen::Invalid { .. }) => (format!("{name} config is still refused"), true),
            (Ok(()), _) => (format!("{name} config is valid"), false),
        });
    }

    /// Read the file, opening Configure on row `selected`, or the invalid
    /// screen.
    fn load(&mut self, selected: usize) {
        match document::open(&self.path()) {
            Opened::Valid(document) => {
                self.decoder = decoder(&document, &self.dir);
                let rows = INSTANCE_ROWS + document.file.targets.len() + 1;
                self.document = Some(document);
                self.screen = Screen::Overview {
                    selected: selected.min(rows - 1),
                };
            }
            Opened::Invalid(error) => {
                self.document = None;
                self.screen = Screen::Invalid { error };
            }
        }
    }

    fn document(&self) -> &Document {
        self.document
            .as_deref()
            .expect("only the invalid screen has no document")
    }

    pub(super) fn key(&mut self, key: KeyEvent, master: &mut Master, running: bool) -> Outcome {
        // A letter held with Ctrl or Alt is a shortcut the screens do not have,
        // not a letter to type or a key to act on.
        if matches!(key.code, KeyCode::Char(_))
            && key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Outcome::Stay;
        }
        self.message = None;
        // A placeholder no screen ever is: a key that reads the file again puts the
        // screen it calls for in its place, and what the handler returns is then
        // dropped.
        let screen = std::mem::replace(
            &mut self.screen,
            Screen::Overview {
                selected: usize::MAX,
            },
        );
        let (screen, outcome) = match screen {
            Screen::Invalid { error } => match key.code {
                KeyCode::Enter => (Screen::Invalid { error }, Outcome::EditFile),
                KeyCode::Esc | KeyCode::Char('q') => {
                    (Screen::Invalid { error }, Outcome::Leave(String::new()))
                }
                _ => (Screen::Invalid { error }, Outcome::Stay),
            },
            Screen::Overview { selected } => self.on_overview(selected, key, running),
            Screen::Kinds { selected, form } => (self.on_kinds(selected, form, key), Outcome::Stay),
            Screen::Form(form) => (self.on_form(form, key, master), Outcome::Stay),
            Screen::Passwords { selected, panel } => (
                self.on_passwords(selected, panel, key, master),
                Outcome::Stay,
            ),
            Screen::Review(review) => self.on_review(review, key, running),
        };
        if matches!(
            self.screen,
            Screen::Overview {
                selected: usize::MAX
            }
        ) {
            self.screen = screen;
        }
        outcome
    }

    fn on_overview(&mut self, selected: usize, key: KeyEvent, running: bool) -> (Screen, Outcome) {
        let targets = self.document().file.targets.len();
        let rows = INSTANCE_ROWS + targets + 1;
        let target = selected
            .checked_sub(INSTANCE_ROWS)
            .filter(|index| *index < targets);
        let stay = |selected| (Screen::Overview { selected }, Outcome::Stay);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => stay(selected.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => stay((selected + 1).min(rows - 1)),
            KeyCode::Esc | KeyCode::Char('q') => {
                (Screen::Overview { selected }, Outcome::Leave(String::new()))
            }
            KeyCode::Char('f') => (Screen::Overview { selected }, Outcome::EditFile),
            KeyCode::Char('r') => {
                if running {
                    (Screen::Overview { selected }, Outcome::Restart)
                } else {
                    self.say(
                        format!("{} is not running; s on the list starts it", self.name),
                        false,
                    );
                    stay(selected)
                }
            }
            KeyCode::Char('a') => (
                Screen::Kinds {
                    selected: 0,
                    form: None,
                },
                Outcome::Stay,
            ),
            KeyCode::Enter => (self.open_row(selected), Outcome::Stay),
            KeyCode::Char('D') => {
                let Some(index) = target else {
                    self.say("D deletes the selected target".to_owned(), false);
                    return stay(selected);
                };
                let name = self.document().file.targets[index].name.clone();
                let candidate = self
                    .document()
                    .candidate(|doc| document::delete_target(doc, index).map(|_| ()));
                match candidate {
                    Ok(candidate) => (
                        Screen::Review(Box::new(Review {
                            title: format!("delete {name}"),
                            done: format!("deleted {name}"),
                            select: selected.min(rows - 2),
                            candidate,
                            offset: 0,
                            back: Screen::Overview { selected },
                            changed: false,
                        })),
                        Outcome::Stay,
                    ),
                    Err(error) => {
                        self.say(format!("{error:#}"), true);
                        stay(selected)
                    }
                }
            }
            KeyCode::Char(code @ ('K' | 'J')) => {
                let Some(index) = target else {
                    return stay(selected);
                };
                let up = code == 'K';
                let name = self.document().file.targets[index].name.clone();
                let candidate = self.document().candidate(|doc| {
                    anyhow::ensure!(
                        document::move_target(doc, index, up)?,
                        "{name} is already {}",
                        if up { "first" } else { "last" }
                    );
                    Ok(())
                });
                let moved = if up { selected - 1 } else { selected + 1 };
                match candidate.map(|candidate| self.document().write(&candidate)) {
                    Ok(Ok(())) => {
                        self.written = true;
                        self.load(moved);
                        self.say(format!("moved {name}"), false);
                    }
                    Ok(Err(WriteError::Changed)) => self.say(CHANGED.to_owned(), true),
                    Ok(Err(WriteError::Failed(error))) | Err(error) => {
                        self.say(format!("{error:#}"), true);
                    }
                }
                stay(selected)
            }
            _ => stay(selected),
        }
    }

    fn open_row(&mut self, selected: usize) -> Screen {
        let document = self
            .document
            .as_deref()
            .expect("only the invalid screen has no document");
        let form = |draft, focus| Screen::Form(Box::new(Form::new(draft, focus)));
        match selected {
            0 => form(
                Draft::Branding {
                    text: document.section_str("branding", "text"),
                    logo: document.section_str("branding", "logo"),
                },
                0,
            ),
            1 => form(
                Draft::Meter {
                    enabled: document.meter_enabled(),
                    database: document.section_str("meter", "database"),
                    records: document.section_str("meter", "max_records"),
                },
                0,
            ),
            2 => form(
                Draft::Archive {
                    archive: document.section_str("hevc_wasm", "archive"),
                },
                0,
            ),
            PASSWORDS_ROW => Screen::Passwords {
                selected: 0,
                panel: None,
            },
            row if row - INSTANCE_ROWS < document.file.targets.len() => {
                match TargetDraft::read(document, row - INSTANCE_ROWS) {
                    Some(draft) => form(Draft::Target(Box::new(draft)), 1),
                    None => {
                        self.say(
                            "the targets are not written as [[targets]] tables here; f edits the \
                             file"
                                .to_owned(),
                            true,
                        );
                        Screen::Overview { selected }
                    }
                }
            }
            _ => Screen::Kinds {
                selected: 0,
                form: None,
            },
        }
    }

    fn on_kinds(&mut self, selected: usize, form: Option<Box<Form>>, key: KeyEvent) -> Screen {
        let kinds = Kind::all();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => Screen::Kinds {
                selected: selected.saturating_sub(1),
                form,
            },
            KeyCode::Down | KeyCode::Char('j') => Screen::Kinds {
                selected: (selected + 1).min(kinds.len() - 1),
                form,
            },
            KeyCode::Esc => match form {
                Some(form) => Screen::Form(form),
                None => self.overview_at_add(),
            },
            KeyCode::Enter => {
                let kind = kinds[selected];
                match form {
                    Some(mut form) => {
                        if let Draft::Target(draft) = &mut form.draft
                            && draft.kind != kind
                        {
                            draft.kind = kind;
                            draft.virtual_displays =
                                draft.virtual_displays.min(draft.max_displays());
                            form.dirty = true;
                        }
                        Screen::Form(form)
                    }
                    None => Screen::Form(Box::new(Form::new(
                        Draft::Target(Box::new(TargetDraft::new(kind))),
                        1,
                    ))),
                }
            }
            _ => Screen::Kinds { selected, form },
        }
    }

    fn overview_at_add(&self) -> Screen {
        Screen::Overview {
            selected: INSTANCE_ROWS + self.document().file.targets.len(),
        }
    }

    /// Configure, on the row a form was opened from.
    fn overview_for(&self, draft: &Draft) -> Screen {
        let selected = match draft {
            Draft::Branding { .. } => 0,
            Draft::Meter { .. } => 1,
            Draft::Archive { .. } => 2,
            Draft::Target(draft) => match draft.index {
                Some(index) => INSTANCE_ROWS + index,
                None => INSTANCE_ROWS + self.document().file.targets.len(),
            },
        };
        Screen::Overview { selected }
    }

    fn on_form(&mut self, mut form: Box<Form>, key: KeyEvent, master: &mut Master) -> Screen {
        if form.asking {
            return match key.code {
                KeyCode::Char('y') => self.overview_for(&form.draft),
                _ => {
                    form.asking = false;
                    Screen::Form(form)
                }
            };
        }
        if form.panel.is_some() {
            self.on_form_panel(&mut form, key);
            return Screen::Form(form);
        }
        let rows = form.draft.rows();
        let row = rows[form.focus.min(rows.len() - 1)];
        if let Some(typed) = &mut form.editing {
            match key.code {
                KeyCode::Char(character) => typed.push(character),
                KeyCode::Backspace => {
                    typed.pop();
                }
                KeyCode::Esc => {
                    form.editing = None;
                    form.error = None;
                }
                KeyCode::Enter => {
                    let typed = typed.clone();
                    match self.check(&form.draft, row, typed.trim()) {
                        Ok(()) => {
                            if form.draft.text(row) != typed {
                                form.draft.set_text(row, typed);
                                form.dirty = true;
                            }
                            form.editing = None;
                            form.error = None;
                        }
                        Err(error) => form.error = Some(format!("{error:#}")),
                    }
                }
                _ => {}
            }
            return Screen::Form(form);
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                form.focus = form.focus.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                form.focus = (form.focus + 1).min(rows.len() - 1);
            }
            KeyCode::Esc => {
                if !form.dirty {
                    return self.overview_for(&form.draft);
                }
                form.asking = true;
            }
            KeyCode::Char(' ') if row.input() == Input::Switch => form.switch(row),
            KeyCode::Left if row.input() == Input::Count => form.step(row, false),
            KeyCode::Right if row.input() == Input::Count => form.step(row, true),
            KeyCode::Enter => match row.input() {
                Input::Text => form.editing = Some(form.draft.text(row)),
                Input::Switch => form.switch(row),
                Input::Count => form.step(row, true),
                Input::Kind => {
                    let Draft::Target(draft) = &form.draft else {
                        return Screen::Form(form);
                    };
                    let selected = Kind::all()
                        .iter()
                        .position(|kind| *kind == draft.kind)
                        .unwrap_or(0);
                    return Screen::Kinds {
                        selected,
                        form: Some(form),
                    };
                }
                Input::Secret => {
                    if let (Row::Target(field), Draft::Target(draft)) = (row, &form.draft) {
                        let choices = self.choices(draft, field);
                        form.panel = Some(Panel::Choose {
                            field,
                            choices,
                            selected: 0,
                        });
                    }
                }
                Input::Fixed => self.say("relay is set in the file; f edits it".to_owned(), false),
            },
            KeyCode::Char('s') => return self.save_form(form, master),
            _ => {}
        }
        // Rows come and go with others; keep the focus on one that is there.
        form.focus = form.focus.min(form.draft.rows().len() - 1);
        Screen::Form(form)
    }

    /// The form's changes as a review of the lines they write, or why not.
    fn save_form(&mut self, form: Box<Form>, master: &mut Master) -> Screen {
        match self.form_candidate(&form.draft, master) {
            Ok((title, done, select, candidate)) => Screen::Review(Box::new(Review {
                title,
                done,
                select,
                candidate,
                offset: 0,
                back: Screen::Form(form),
                changed: false,
            })),
            Err(error) => {
                self.say(format!("{error:#}"), true);
                Screen::Form(form)
            }
        }
    }

    /// The review's title, what is said once it is written, the row Configure
    /// opens on, and the file with the form's changes made.
    fn form_candidate(
        &self,
        draft: &Draft,
        master: &mut Master,
    ) -> anyhow::Result<(String, String, usize, Candidate)> {
        let document = self.document();
        Ok(match draft {
            Draft::Target(draft) => {
                if let Some(missing) = TARGET_FIELDS.iter().find(|spec| {
                    draft.shows(spec.field)
                        && fields::required(spec.field, draft.kind)
                        && draft.is_empty(spec.field)
                }) {
                    anyhow::bail!(
                        "{} is required for a {}",
                        missing.label,
                        draft.kind.choice()
                    );
                }
                // Only for a password the save writes, not one left on a hidden row.
                let master = if draft.secrets_to_write().is_empty() {
                    None
                } else {
                    Some(master.get()?.clone())
                };
                let name = draft.name.trim().to_owned();
                let select = INSTANCE_ROWS + draft.index.unwrap_or(document.file.targets.len());
                let candidate = document.candidate(|doc| {
                    document::save_target(doc, document, draft, master.as_ref())
                })?;
                let title = if draft.index.is_some() {
                    name.clone()
                } else {
                    format!("new target {name}")
                };
                (title, format!("saved {name}"), select, candidate)
            }
            Draft::Branding { text, logo } => (
                "branding".to_owned(),
                "saved the branding".to_owned(),
                0,
                document.candidate(|doc| document::save_branding(doc, text, logo))?,
            ),
            Draft::Meter {
                enabled,
                database,
                records,
            } => (
                "throughput meter".to_owned(),
                "saved the throughput meter".to_owned(),
                1,
                document.candidate(|doc| document::save_meter(doc, *enabled, database, records))?,
            ),
            Draft::Archive { archive } => (
                {
                    // Checked again: the file may have gone since it was typed.
                    self.check(draft, Row::Archive, archive.trim())?;
                    "HEVC decoder".to_owned()
                },
                "saved the HEVC decoder".to_owned(),
                2,
                document.candidate(|doc| document::save_archive(doc, archive))?,
            ),
        })
    }

    /// The password ref row's list: keep or change the one named, a new one, any
    /// other the file has, or none where the kind needs none.
    fn choices(&self, draft: &TargetDraft, field: Field) -> Vec<Choice> {
        let current = draft.reference(field).map(str::to_owned);
        let mut choices = Vec::new();
        if let Some(current) = &current {
            choices.push(Choice::Keep(current.clone()));
            choices.push(Choice::Change(current.clone()));
        }
        choices.push(Choice::New);
        let mut names: Vec<_> = self.document().file.passwords.keys().cloned().collect();
        names.extend(draft.secrets.keys().cloned());
        names.sort_unstable();
        names.dedup();
        for name in names {
            if Some(&name) != current.as_ref() {
                choices.push(Choice::Use(name));
            }
        }
        if current.is_some() && !fields::required(field, draft.kind) {
            choices.push(Choice::Clear);
        }
        choices
    }

    /// The targets other than `draft` naming password `name`.
    fn others(&self, draft: &TargetDraft, name: &str) -> Vec<String> {
        let own = draft
            .index
            .and_then(|index| self.document().file.targets.get(index))
            .map(|target| target.name.as_str());
        let mut others: Vec<_> = self
            .document()
            .users(name)
            .into_iter()
            .map(|(target, _)| target)
            .filter(|target| Some(*target) != own)
            .map(str::to_owned)
            .collect();
        others.dedup();
        others
    }

    fn on_form_panel(&mut self, form: &mut Form, key: KeyEvent) {
        let Draft::Target(draft) = &mut form.draft else {
            return;
        };
        match form.panel.take() {
            Some(Panel::Choose {
                field,
                choices,
                selected,
            }) => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    form.panel = Some(Panel::Choose {
                        field,
                        choices,
                        selected: selected.saturating_sub(1),
                    });
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let last = choices.len() - 1;
                    form.panel = Some(Panel::Choose {
                        field,
                        choices,
                        selected: (selected + 1).min(last),
                    });
                }
                KeyCode::Enter => match choices[selected].clone() {
                    Choice::Keep(_) => {}
                    Choice::Change(name) => {
                        form.panel = Some(Panel::Type(Typing::new(Some(field), name, true)));
                    }
                    Choice::New => {
                        let name = default_password_name(&draft.name, field);
                        form.panel = Some(Panel::Type(Typing::new(Some(field), name, false)));
                    }
                    Choice::Use(name) => {
                        draft.set_reference(field, Some(name));
                        form.dirty = true;
                    }
                    Choice::Clear => {
                        draft.set_reference(field, None);
                        form.dirty = true;
                    }
                },
                KeyCode::Esc => {}
                _ => {
                    form.panel = Some(Panel::Choose {
                        field,
                        choices,
                        selected,
                    });
                }
            },
            Some(Panel::Type(mut typing)) => {
                if let Some(done) = typing.key(key) {
                    if done {
                        match self.typed(&typing, draft) {
                            Ok(()) => {
                                let field = typing.field.unwrap_or(Field::Password);
                                draft.secrets.insert(
                                    typing.name.clone(),
                                    std::mem::take(&mut typing.password),
                                );
                                draft.set_reference(field, Some(typing.name));
                                form.dirty = true;
                                return;
                            }
                            Err(error) => typing.error = Some(format!("{error:#}")),
                        }
                    } else {
                        return;
                    }
                }
                form.panel = Some(Panel::Type(typing));
            }
            other => form.panel = other,
        }
    }

    /// Whether a typed password can be kept under its name.
    fn typed(&self, typing: &Typing, draft: &TargetDraft) -> anyhow::Result<()> {
        crate::vault::valid_name(&typing.name)?;
        if !typing.fixed {
            anyhow::ensure!(
                !self.document().file.passwords.contains_key(&typing.name),
                "[passwords] already has {}; choose it from the list, or another name",
                typing.name
            );
            anyhow::ensure!(
                !draft.secrets.contains_key(&typing.name)
                    || draft.reference(typing.field.unwrap_or(Field::Password))
                        == Some(typing.name.as_str()),
                "{} is already typed for another row",
                typing.name
            );
        }
        anyhow::ensure!(!typing.password.is_empty(), "the password is empty");
        anyhow::ensure!(typing.password == typing.again, "the two do not match");
        Ok(())
    }

    fn on_passwords(
        &mut self,
        selected: usize,
        panel: Option<Panel>,
        key: KeyEvent,
        master: &mut Master,
    ) -> Screen {
        let names: Vec<String> = self.document().file.passwords.keys().cloned().collect();
        let stay = |panel| Screen::Passwords { selected, panel };
        let back = Screen::Passwords {
            selected,
            panel: None,
        };
        match panel {
            Some(Panel::Type(mut typing)) => match typing.key(key) {
                Some(true) => {
                    if let Err(error) = crate::vault::valid_name(&typing.name).and_then(|()| {
                        anyhow::ensure!(!typing.password.is_empty(), "the password is empty");
                        anyhow::ensure!(typing.password == typing.again, "the two do not match");
                        Ok(())
                    }) {
                        typing.error = Some(format!("{error:#}"));
                        return stay(Some(Panel::Type(typing)));
                    }
                    let master = match master.get() {
                        Ok(master) => master.clone(),
                        Err(error) => {
                            self.say(format!("{error:#}"), true);
                            return stay(Some(Panel::Type(typing)));
                        }
                    };
                    let secrets = [(typing.name.clone(), typing.password.clone())].into();
                    let document = self.document();
                    match document
                        .candidate(|doc| document::put_secrets(doc, document, &secrets, &master))
                    {
                        Ok(candidate) => self.review(
                            Ok(candidate),
                            format!("password {}", typing.name),
                            format!("changed {}", typing.name),
                            PASSWORDS_ROW,
                            back,
                        ),
                        Err(error) => {
                            typing.error = Some(format!("{error:#}"));
                            stay(Some(Panel::Type(typing)))
                        }
                    }
                }
                Some(false) => back,
                None => stay(Some(Panel::Type(typing))),
            },
            Some(Panel::Rename {
                from,
                mut to,
                mut error,
            }) => match key.code {
                KeyCode::Char(character) => {
                    to.push(character);
                    stay(Some(Panel::Rename { from, to, error }))
                }
                KeyCode::Backspace => {
                    to.pop();
                    stay(Some(Panel::Rename { from, to, error }))
                }
                KeyCode::Esc => back,
                KeyCode::Enter => {
                    let candidate = self
                        .document()
                        .candidate(|doc| document::rename_password(doc, &from, to.trim()));
                    match candidate {
                        Ok(candidate) => self.review(
                            Ok(candidate),
                            format!("rename {from}"),
                            format!("renamed {from} to {}", to.trim()),
                            PASSWORDS_ROW,
                            back,
                        ),
                        Err(refused) => {
                            error = Some(format!("{refused:#}"));
                            stay(Some(Panel::Rename { from, to, error }))
                        }
                    }
                }
                _ => stay(Some(Panel::Rename { from, to, error })),
            },
            _ => {
                let Some(name) = names.get(selected).cloned() else {
                    return match key.code {
                        KeyCode::Esc | KeyCode::Char('q') => Screen::Overview {
                            selected: PASSWORDS_ROW,
                        },
                        _ => back,
                    };
                };
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => Screen::Passwords {
                        selected: selected.saturating_sub(1),
                        panel: None,
                    },
                    KeyCode::Down | KeyCode::Char('j') => Screen::Passwords {
                        selected: (selected + 1).min(names.len() - 1),
                        panel: None,
                    },
                    KeyCode::Esc | KeyCode::Char('q') => Screen::Overview {
                        selected: PASSWORDS_ROW,
                    },
                    KeyCode::Enter => stay(Some(Panel::Type(Typing::new(None, name, true)))),
                    KeyCode::Char('n') => stay(Some(Panel::Rename {
                        from: name,
                        to: String::new(),
                        error: None,
                    })),
                    KeyCode::Char('D') => {
                        let users: Vec<_> = self
                            .document()
                            .users(&name)
                            .into_iter()
                            .map(|(target, _)| target.to_owned())
                            .collect();
                        if !users.is_empty() {
                            self.say(
                                format!(
                                    "{name} is used by {}; give them another password first",
                                    users.join(", ")
                                ),
                                true,
                            );
                            return back;
                        }
                        let candidate = self
                            .document()
                            .candidate(|doc| document::delete_password(doc, &name));
                        self.review(
                            candidate,
                            format!("delete {name}"),
                            format!("deleted {name}"),
                            PASSWORDS_ROW,
                            Screen::Passwords {
                                selected: selected.saturating_sub(1),
                                panel: None,
                            },
                        )
                    }
                    _ => back,
                }
            }
        }
    }

    fn review(
        &mut self,
        candidate: anyhow::Result<Candidate>,
        title: String,
        done: String,
        select: usize,
        back: Screen,
    ) -> Screen {
        match candidate {
            Ok(candidate) => Screen::Review(Box::new(Review {
                title,
                done,
                select,
                candidate,
                offset: 0,
                back,
                changed: false,
            })),
            Err(error) => {
                self.say(format!("{error:#}"), true);
                back
            }
        }
    }

    fn on_review(
        &mut self,
        mut review: Box<Review>,
        key: KeyEvent,
        running: bool,
    ) -> (Screen, Outcome) {
        if review.changed {
            return match key.code {
                KeyCode::Char('f') => (Screen::Review(review), Outcome::EditFile),
                KeyCode::Char('R') => {
                    self.load(review.select);
                    self.say(
                        "read zdesk.toml again; the changes made here are gone".to_owned(),
                        false,
                    );
                    (Screen::Overview { selected: 0 }, Outcome::Stay)
                }
                KeyCode::Esc => (review.back, Outcome::Stay),
                _ => (Screen::Review(review), Outcome::Stay),
            };
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => review.offset = review.offset.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                let last = diff::hunks(&review.candidate.lines, 1)
                    .len()
                    .saturating_sub(1);
                review.offset = (review.offset + 1).min(last);
            }
            KeyCode::Esc => return (review.back, Outcome::Stay),
            KeyCode::Enter => match self.document().write(&review.candidate) {
                Ok(()) => {
                    self.written = true;
                    self.load(review.select);
                    let mut done = review.done.clone();
                    if running {
                        done.push_str(&format!("; r restarts {} onto it", self.name));
                    }
                    self.say(done, false);
                    return (Screen::Overview { selected: 0 }, Outcome::Stay);
                }
                Err(WriteError::Changed) => review.changed = true,
                Err(WriteError::Failed(error)) => self.say(format!("{error:#}"), true),
            },
            _ => {}
        }
        (Screen::Review(review), Outcome::Stay)
    }

    /// Whether `value`, as typed for `row`, can be kept: each checked the way the
    /// parse checks it, so a refusal is said under the row rather than on save.
    fn check(&self, draft: &Draft, row: Row, value: &str) -> anyhow::Result<()> {
        match row {
            Row::Target(Field::Name) => {
                anyhow::ensure!(!value.is_empty(), "the name is required");
                let Draft::Target(draft) = draft else {
                    return Ok(());
                };
                let taken = self
                    .document()
                    .file
                    .targets
                    .iter()
                    .enumerate()
                    .any(|(index, target)| target.name == value && Some(index) != draft.index);
                anyhow::ensure!(!taken, "another target is already called {value}");
            }
            Row::Target(Field::Host) => {
                anyhow::ensure!(!value.is_empty(), "the host is required");
                anyhow::ensure!(
                    !value.contains(char::is_whitespace),
                    "a host has no spaces in it"
                );
            }
            Row::Target(Field::Port) if !value.is_empty() => {
                let port: u16 = value
                    .parse()
                    .map_err(|_| anyhow::anyhow!("a port is 1 to 65535"))?;
                anyhow::ensure!(port != 0, "a port is 1 to 65535");
            }
            Row::Target(Field::Size) if !value.is_empty() => {
                let (w, h) = crate::config::parse_size(value)?;
                anyhow::ensure!(w > 0 && h > 0, "a width and a height both above zero");
            }
            Row::BrandingLogo if !value.is_empty() => crate::config::check_logo(value)?,
            Row::MeterRecords if !value.is_empty() => {
                // An integer as TOML writes one, which is what the save writes.
                let records: i64 = value
                    .parse()
                    .map_err(|_| anyhow::anyhow!("a number of records, as in 10080"))?;
                anyhow::ensure!(records >= 1, "at least one record");
            }
            Row::Archive if !value.is_empty() => {
                let path = crate::config::data_dir(&self.dir).join(value);
                anyhow::ensure!(path.is_file(), "no file at {}", path.display());
                crate::hevc_wasm::HevcDecoder::load(&path)?;
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn render(
        &self,
        frame: &mut Vec<u8>,
        width: u16,
        height: u16,
        running: bool,
    ) -> std::io::Result<()> {
        let view = self.view(width as usize, running);
        let title = format!("zDesk {VERSION} · {} › configure{}", self.name, view.title);
        line(frame, 0, width, &title, Some(Color::Cyan), true)?;
        let second = view
            .second
            .unwrap_or_else(|| self.path().display().to_string());
        line(frame, 1, width, &second, Some(Color::DarkGrey), false)?;
        let available = (height as usize).saturating_sub(7);
        let start = (view.focus + 1)
            .saturating_sub(available)
            .min(view.body.len().saturating_sub(available));
        for (row, runs) in view.body.iter().skip(start).take(available).enumerate() {
            emit(frame, 3 + row as u16, width, runs)?;
        }
        let rule = height.saturating_sub(3);
        line(
            frame,
            rule,
            width,
            &"─".repeat(width as usize),
            Some(Color::DarkGrey),
            false,
        )?;
        let (status, color) = match &self.message {
            Some((text, true)) => (text.clone(), Some(Color::Red)),
            Some((text, false)) => (text.clone(), None),
            None => view.status,
        };
        line(
            frame,
            rule + 1,
            width,
            &status,
            color,
            color == Some(Color::Yellow),
        )?;
        let keys: Vec<_> = view
            .keys
            .iter()
            .map(|(key, label)| ((*key).to_owned(), *label))
            .collect();
        key_bar(frame, rule + 2, width, &keys)
    }

    fn view(&self, width: usize, running: bool) -> View {
        match &self.screen {
            Screen::Invalid { error } => self.invalid_view(error, width, running),
            Screen::Overview { selected } => self.overview_view(*selected, running),
            Screen::Kinds { selected, form } => kinds_view(*selected, form.is_some(), width),
            Screen::Form(form) => self.form_view(form, width),
            Screen::Passwords { selected, panel } => {
                self.passwords_view(*selected, panel.as_ref(), width)
            }
            Screen::Review(review) => self.review_view(review, running),
        }
    }

    fn invalid_view(&self, error: &str, width: usize, running: bool) -> View {
        let inner = width.saturating_sub(4).max(20);
        let rows = wrap(error, inner)
            .into_iter()
            .map(|text| vec![plain(text)])
            .collect();
        let mut body = boxed("invalid config", rows, width, 0, Color::Red);
        body.push(Vec::new());
        body.push(vec![plain(
            "  These screens only open a config zDesk can read, so this one has to be",
        )]);
        body.push(vec![plain(
            "  fixed in the file first. Nothing has been changed.",
        )]);
        body.push(Vec::new());
        body.push(vec![(
            format!("  Press Enter to edit it in {}.", self.editor),
            Some(Color::Yellow),
            true,
        )]);
        let status = if running {
            format!("{} keeps running on the config it started with", self.name)
        } else {
            format!("{} cannot start until the file is fixed", self.name)
        };
        View {
            title: String::new(),
            second: None,
            body,
            focus: 0,
            status: (status, None),
            keys: vec![("Enter", "edit the file"), ("Esc", "back")],
        }
    }

    fn overview_view(&self, selected: usize, running: bool) -> View {
        let document = self.document();
        let file = &document.file;
        let mut body = vec![vec![dim("  instance")]];
        let branding = file
            .branding
            .as_ref()
            .and_then(|branding| branding.text.as_deref())
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let logo = file
            .branding
            .as_ref()
            .and_then(|branding| branding.logo.as_ref())
            .is_some();
        let logo = if logo { "with a logo" } else { "no logo" };
        let (meter, meter_hint) = if document.meter_enabled() {
            let database = document.section_str("meter", "database");
            let database = if database.is_empty() {
                "meter.sqlite3".to_owned()
            } else {
                database
            };
            ("on".to_owned(), format!("into {database}"))
        } else {
            ("off".to_owned(), String::new())
        };
        let archive = document.section_str("hevc_wasm", "archive");
        let archive = if archive.is_empty() {
            "the release archive".to_owned()
        } else {
            archive
        };
        let decoder = match &self.decoder {
            Decoder::Found => "found, the pinned release".to_owned(),
            Decoder::Missing => "not found: Mac H.264 only".to_owned(),
            Decoder::Refused(_) => "refused: Enter says why".to_owned(),
        };
        let unnamed = file
            .passwords
            .keys()
            .filter(|name| document.users(name).is_empty())
            .count();
        let passwords = if file.passwords.is_empty() {
            "none".to_owned()
        } else {
            file.passwords.len().to_string()
        };
        let unnamed = match unnamed {
            0 => String::new(),
            1 => "1 named by no target".to_owned(),
            n => format!("{n} named by no target"),
        };
        let instance_rows = [
            (
                "branding",
                branding.unwrap_or(DEFAULT_BRANDING).to_owned(),
                branding.is_none(),
                if branding.is_none() {
                    format!("the default, {logo}")
                } else {
                    logo.to_owned()
                },
            ),
            ("throughput meter", meter, false, meter_hint),
            ("HEVC decoder", archive, false, decoder),
            ("passwords", passwords, false, unnamed),
        ];
        for (index, (label, value, faint, hint)) in instance_rows.into_iter().enumerate() {
            body.push(form_row(index == selected, label, &value, faint, &hint));
        }
        body.push(Vec::new());
        body.push(vec![dim(
            "  target           kind                             address",
        )]);
        let mut focus = selected + 1;
        for (index, target) in file.targets.iter().enumerate() {
            let chosen = INSTANCE_ROWS + index == selected;
            let port = if target.port == 0 {
                Kind::of(target.protocol, target.subtype).default_port()
            } else {
                target.port
            };
            let text = format!(
                "{} {:<16} {:<32} {}",
                if chosen { '›' } else { ' ' },
                target.name,
                Kind::of(target.protocol, target.subtype).label(),
                crate::engine::host_port(&target.host, port)
            );
            body.push(vec![if chosen {
                (text, Some(Color::Yellow), true)
            } else {
                plain(text)
            }]);
        }
        let add = INSTANCE_ROWS + file.targets.len() == selected;
        body.push(vec![if add {
            ("› + add a target".to_owned(), Some(Color::Yellow), true)
        } else {
            dim("  + add a target")
        }]);
        if selected >= INSTANCE_ROWS {
            focus = selected + 3;
        }
        let status = match (&self.decoder, selected) {
            (Decoder::Refused(why), 2) => (why.clone(), Some(Color::Red)),
            _ if running => (
                format!(
                    "{} runs the config it started with; r restarts it onto this one",
                    self.name
                ),
                None,
            ),
            _ => (
                format!("{} reads this file when it starts", self.name),
                None,
            ),
        };
        let mut keys = vec![("Enter", if add { "add" } else { "edit" }), ("a", "add")];
        if selected >= INSTANCE_ROWS && !add {
            keys.extend([("D", "delete"), ("K J", "move")]);
        }
        keys.extend([("f", "edit file"), ("Esc", "back")]);
        View {
            title: String::new(),
            second: None,
            body,
            focus,
            status,
            keys,
        }
    }

    fn form_view(&self, form: &Form, width: usize) -> View {
        let rows = form.draft.rows();
        let focus = form.focus.min(rows.len() - 1);
        let mut body = Vec::new();
        let mut focus_line = 0;
        for (index, row) in rows.iter().enumerate() {
            let chosen = index == focus;
            if chosen {
                focus_line = body.len();
            }
            if chosen && let Some(typed) = &form.editing {
                let mut runs = form_row(true, row.label(), "", false, "");
                runs.push(plain(format!("{typed}_")));
                body.push(runs);
            } else {
                let (value, faint, hint) = self.value(&form.draft, *row);
                body.push(form_row(chosen, row.label(), &value, faint, &hint));
            }
            if chosen && let Some(error) = &form.error {
                body.push(vec![
                    plain(" ".repeat(20)),
                    (format!("✗ {error}"), Some(Color::Red), false),
                ]);
                focus_line = body.len() - 1;
            }
            if chosen && let Some(panel) = &form.panel {
                let lines = self.panel_lines(panel, &form.draft, width);
                let top = body.len();
                let count = lines.len();
                body.extend(lines);
                focus_line = match panel {
                    // The selected choice, under the box's top border when it has one.
                    Panel::Choose {
                        choices, selected, ..
                    } => top + selected + usize::from(count > choices.len()),
                    _ => body.len() - 1,
                };
            }
        }
        if let Draft::Target(draft) = &form.draft
            && form.panel.is_none()
            && let Some(target) = draft.preview()
        {
            let offers = describe_offers(&target);
            let offers = offers.strip_prefix("offers ").unwrap_or(&offers);
            body.push(Vec::new());
            body.push(vec![dim("  chosen in the browser's picker, not here:")]);
            for line in wrap(offers, width.saturating_sub(4).max(20)) {
                body.push(vec![dim(format!("  {line}"))]);
            }
        }
        let (title, second) = match &form.draft {
            Draft::Target(draft) => (
                if draft.index.is_some() {
                    format!(
                        " › {}",
                        self.document().file.targets[draft.index.unwrap_or(0)].name
                    )
                } else {
                    " › new target".to_owned()
                },
                Some(draft.kind.heading()),
            ),
            Draft::Branding { .. } => (" › branding".to_owned(), None),
            Draft::Meter { .. } => (" › throughput meter".to_owned(), None),
            Draft::Archive { .. } => (" › HEVC decoder".to_owned(), None),
        };
        let row = rows[focus];
        let (status, keys) = if form.asking {
            (
                (
                    format!("discard the changes to{}?", title.trim_start_matches(" ›")),
                    Some(Color::Yellow),
                ),
                vec![("y", "discard"), ("Esc", "keep editing")],
            )
        } else if form.editing.is_some() {
            (
                (form.draft.help(row).to_owned(), None),
                vec![("Enter", "keep"), ("Esc", "undo")],
            )
        } else {
            match &form.panel {
                Some(Panel::Choose { .. }) => (
                    (
                        "reuse a password another target already names, or type a new one"
                            .to_owned(),
                        None,
                    ),
                    vec![("Enter", "choose"), ("↑↓", "select"), ("Esc", "cancel")],
                ),
                Some(Panel::Type(_)) => (
                    ("typed twice, since neither can be seen".to_owned(), None),
                    vec![("Enter", "next"), ("Tab", "field"), ("Esc", "cancel")],
                ),
                _ => (
                    (form.draft.help(row).to_owned(), None),
                    match row.input() {
                        Input::Switch => vec![
                            ("Space", "switch"),
                            ("↑↓", "field"),
                            ("s", "save"),
                            ("Esc", "back"),
                        ],
                        Input::Count => vec![
                            ("← →", "change"),
                            ("↑↓", "field"),
                            ("s", "save"),
                            ("Esc", "back"),
                        ],
                        _ => vec![
                            ("Enter", "edit"),
                            ("↑↓", "field"),
                            ("s", "save"),
                            ("Esc", "back"),
                        ],
                    },
                ),
            }
        };
        View {
            title,
            second,
            body,
            focus: focus_line,
            status,
            keys,
        }
    }

    /// A row's value as the form shows it, whether it is a default, and the
    /// hint beside it.
    fn value(&self, draft: &Draft, row: Row) -> (String, bool, String) {
        let given = |value: &str, default: &str, hint: &str| -> (String, bool, String) {
            if value.is_empty() {
                (default.to_owned(), true, hint.to_owned())
            } else {
                (value.to_owned(), false, String::new())
            }
        };
        let switch = |on: bool| {
            (
                (if on { "on" } else { "off" }).to_owned(),
                false,
                "Space switches it".to_owned(),
            )
        };
        match (draft, row) {
            (Draft::Target(draft), Row::Target(field)) => match field {
                Field::Kind => (
                    draft.kind.label().to_owned(),
                    false,
                    "Enter changes it".to_owned(),
                ),
                Field::Name | Field::Host => given(field_text(draft, field), "not set", "required"),
                Field::Port => given(
                    &draft.port,
                    &draft.kind.default_port().to_string(),
                    "the default",
                ),
                Field::Username => given(
                    &draft.username,
                    "not set",
                    if fields::required(field, draft.kind) {
                        "required"
                    } else {
                        "optional, with a password"
                    },
                ),
                Field::Domain => given(&draft.domain, "not set", "optional"),
                Field::Password | Field::VncPassword => match draft.reference(field) {
                    None => (
                        "not set".to_owned(),
                        true,
                        if fields::required(field, draft.kind) {
                            "required; Enter sets it"
                        } else {
                            "Enter sets it"
                        }
                        .to_owned(),
                    ),
                    Some(name) => {
                        let hint = if draft.secrets.contains_key(name) {
                            "typed; written on save".to_owned()
                        } else {
                            let others = self.others(draft, name);
                            if others.is_empty() {
                                String::new()
                            } else {
                                format!("also {}", others.join(", "))
                            }
                        };
                        (name.to_owned(), false, hint)
                    }
                },
                Field::VirtualDisplay => {
                    let (value, faint, _) = switch(draft.virtual_display);
                    (value, faint, "unofficial; Space switches it".to_owned())
                }
                Field::Size => {
                    let (w, h) = DEFAULT_SIZE;
                    given(&draft.size, &format!("{w}x{h}"), "the default")
                }
                Field::Egfx => switch(draft.egfx),
                Field::VirtualDisplays => (
                    draft.virtual_displays.to_string(),
                    false,
                    if draft.max_displays() == 1 {
                        "needs the pipeline".to_owned()
                    } else {
                        format!("← → 1 to {}", draft.max_displays())
                    },
                ),
                Field::Relay => (
                    draft.relay.clone().unwrap_or_default(),
                    true,
                    "QA, set in the file".to_owned(),
                ),
            },
            (Draft::Branding { text, .. }, Row::BrandingText) => {
                given(text, DEFAULT_BRANDING, "the default")
            }
            (Draft::Branding { logo, .. }, Row::BrandingLogo) => {
                given(logo, "none", "a path to an image, or a data: URL")
            }
            (Draft::Meter { enabled, .. }, Row::MeterEnabled) => switch(*enabled),
            (Draft::Meter { database, .. }, Row::MeterDatabase) => {
                given(database, "meter.sqlite3", "in the instance directory")
            }
            (Draft::Meter { records, .. }, Row::MeterRecords) => {
                given(records, "10080", "a week of minutes")
            }
            (Draft::Archive { archive }, Row::Archive) => given(
                archive,
                &crate::hevc_wasm::archive_name(),
                "in the instance's data directory",
            ),
            _ => (String::new(), false, String::new()),
        }
    }

    fn panel_lines(&self, panel: &Panel, draft: &Draft, width: usize) -> Vec<Vec<Run>> {
        let target = match draft {
            Draft::Target(draft) => Some(draft),
            _ => None,
        };
        match panel {
            Panel::Choose {
                field,
                choices,
                selected,
            } => {
                let Some(draft) = target else {
                    return Vec::new();
                };
                let rows = choices
                    .iter()
                    .enumerate()
                    .map(|(index, choice)| {
                        let text = match choice {
                            Choice::Keep(name) => format!("keep {name}"),
                            Choice::Change(name) => {
                                let all = self.others(draft, name).len() + 1;
                                if all > 1 {
                                    format!("change {name}, for all {all} targets")
                                } else {
                                    format!("change {name}")
                                }
                            }
                            Choice::New => match draft.reference(*field) {
                                Some(name) if !self.others(draft, name).is_empty() => {
                                    format!("a new one, for {} alone", display_name(draft))
                                }
                                _ => "a new one".to_owned(),
                            },
                            Choice::Use(name) => {
                                let users: Vec<_> = self
                                    .document()
                                    .users(name)
                                    .into_iter()
                                    .map(|(target, _)| target)
                                    .collect();
                                let users = if users.is_empty() {
                                    "named by no target".to_owned()
                                } else {
                                    format!("used by {}", users.join(", "))
                                };
                                format!("{name:<16} {users}")
                            }
                            Choice::Clear => "none".to_owned(),
                        };
                        selectable(index == *selected, &text)
                    })
                    .collect();
                let title = format!("{} for {}", fields::label(*field), display_name(draft));
                boxed(&title, rows, width, 2, Color::DarkGrey)
            }
            Panel::Type(typing) => typing_lines(typing, width),
            Panel::Rename { from, to, error } => {
                let mut rows = vec![vec![plain(format!("new name   {to}_"))]];
                if let Some(error) = error {
                    rows.extend(error_rows(error, width));
                }
                rows.push(vec![dim("every target naming it is renamed with it")]);
                boxed(&format!("rename {from}"), rows, width, 2, Color::DarkGrey)
            }
        }
    }

    fn passwords_view(&self, selected: usize, panel: Option<&Panel>, width: usize) -> View {
        let document = self.document();
        let mut body = vec![vec![dim("  name             used by")]];
        let mut focus = 0;
        let mut status = (String::new(), None);
        for (index, name) in document.file.passwords.keys().enumerate() {
            let users = document.users(name);
            let named: Vec<_> = users
                .iter()
                .map(|(target, vnc)| {
                    if *vnc {
                        format!("{target} (vnc password)")
                    } else {
                        (*target).to_owned()
                    }
                })
                .collect();
            let value = &document.file.passwords[name];
            let used = if value.is_empty() {
                "placeholder, empty".to_owned()
            } else if named.is_empty() {
                "no target".to_owned()
            } else {
                named.join(", ")
            };
            let chosen = index == selected;
            let mut runs = vec![if chosen {
                (format!("› {name:<16} "), Some(Color::Yellow), true)
            } else {
                plain(format!("  {name:<16} "))
            }];
            runs.push(if named.is_empty() {
                dim(used)
            } else {
                plain(used)
            });
            body.push(runs);
            if chosen {
                focus = body.len() - 1;
                status = (
                    match users.len() {
                        0 => format!("{name} is named by no target; D deletes it"),
                        1 => format!("used by {}", users[0].0),
                        n => format!("used by {n} targets; changing it changes it for all of them"),
                    },
                    None,
                );
                if let Some(panel) = panel {
                    body.extend(match panel {
                        Panel::Type(typing) => typing_lines(typing, width),
                        other => self.panel_lines(
                            other,
                            &Draft::Archive {
                                archive: String::new(),
                            },
                            width,
                        ),
                    });
                    focus = body.len() - 1;
                }
            }
        }
        if document.file.passwords.is_empty() {
            body.push(vec![dim(
                "  none yet; a target's password ref row adds one",
            )]);
        }
        body.push(Vec::new());
        body.push(vec![dim(
            "  each kept encrypted under the master password in this machine's keychain",
        )]);
        let keys = match panel {
            Some(Panel::Type(_)) => vec![("Enter", "next"), ("Tab", "field"), ("Esc", "cancel")],
            Some(_) => vec![("Enter", "rename"), ("Esc", "cancel")],
            None if document.file.passwords.is_empty() => vec![("Esc", "back")],
            None => vec![
                ("Enter", "change"),
                ("n", "rename"),
                ("D", "delete"),
                ("Esc", "back"),
            ],
        };
        View {
            title: " › passwords".to_owned(),
            second: None,
            body,
            focus,
            status,
            keys,
        }
    }

    fn review_view(&self, review: &Review, running: bool) -> View {
        let mut body = vec![
            vec![plain(
                "  Changes these lines. Every other line and comment stays as it is.",
            )],
            Vec::new(),
        ];
        let hunks = diff::hunks(&review.candidate.lines, 1);
        let offset = review.offset.min(hunks.len().saturating_sub(1));
        for line in hunks.into_iter().skip(offset) {
            body.push(vec![match line {
                None => dim("    …"),
                Some(line) => match line.change {
                    Change::Added => (format!("  + {}", line.text), Some(Color::Green), false),
                    Change::Removed => (format!("  - {}", line.text), Some(Color::Red), false),
                    Change::Same => dim(format!("    {}", line.text)),
                },
            }]);
        }
        // On the status line rather than under the lines, where a long change
        // would scroll it away.
        let (status, keys) = if review.changed {
            (
                (CHANGED.to_owned(), Some(Color::Red)),
                vec![
                    ("f", "edit file"),
                    ("R", "reload, losing these edits"),
                    ("Esc", "back"),
                ],
            )
        } else if running {
            (
                (
                    format!(
                        "✓ zDesk reads the result; saving does not restart {}, r then does",
                        self.name
                    ),
                    Some(Color::Green),
                ),
                vec![("Enter", "save"), ("↑↓", "scroll"), ("Esc", "keep editing")],
            )
        } else {
            (
                ("✓ zDesk reads the result".to_owned(), Some(Color::Green)),
                vec![("Enter", "save"), ("↑↓", "scroll"), ("Esc", "keep editing")],
            )
        };
        View {
            title: format!(" › {}", review.title),
            second: None,
            body,
            focus: 0,
            status,
            keys,
        }
    }
}

const CHANGED: &str = "zdesk.toml changed on disk since it was opened; nothing was written";

/// What one screen shows: everything between the header and the status line,
/// the line to keep in view, and the bottom two rows.
struct View {
    /// After `› configure` in the title.
    title: String,
    /// The second row, the file's path unless given.
    second: Option<String>,
    body: Vec<Vec<Run>>,
    focus: usize,
    status: (String, Option<Color>),
    keys: Vec<(&'static str, &'static str)>,
}

type Run = (String, Option<Color>, bool);

fn plain(text: impl Into<String>) -> Run {
    (text.into(), None, false)
}

fn dim(text: impl Into<String>) -> Run {
    (text.into(), Some(Color::DarkGrey), false)
}

fn selectable(chosen: bool, text: &str) -> Vec<Run> {
    if chosen {
        vec![(format!("› {text}"), Some(Color::Yellow), true)]
    } else {
        vec![plain(format!("  {text}"))]
    }
}

/// One `label  value  hint` row of a form: the label in 18 columns, the value
/// in 29, a default's value dim.
fn form_row(chosen: bool, label: &str, value: &str, faint: bool, hint: &str) -> Vec<Run> {
    let lead = format!("{} {label:<18}", if chosen { '›' } else { ' ' });
    let mut runs = vec![if chosen {
        (lead, Some(Color::Yellow), true)
    } else {
        plain(lead)
    }];
    if !value.is_empty() {
        runs.push(if faint { dim(value) } else { plain(value) });
    }
    if !hint.is_empty() {
        let pad = 29usize.saturating_sub(value.chars().count()).max(2);
        runs.push(plain(" ".repeat(pad)));
        runs.push(dim(hint));
    }
    runs
}

fn emit(frame: &mut Vec<u8>, row: u16, width: u16, runs: &[Run]) -> std::io::Result<()> {
    let runs: Vec<_> = runs
        .iter()
        .map(|(text, color, bold)| (text.as_str(), *color, *bold))
        .collect();
    spans(frame, row, width, &runs)
}

/// `rows` in a box `width` wide less `indent`, its title in the top border, each
/// row cut to fit.
fn boxed(
    title: &str,
    rows: Vec<Vec<Run>>,
    width: usize,
    indent: usize,
    color: Color,
) -> Vec<Vec<Run>> {
    let total = width.saturating_sub(indent);
    let inner = total.saturating_sub(4);
    let pad = " ".repeat(indent);
    let title_width = title.chars().count();
    if inner == 0 || title_width + 5 > total {
        return rows;
    }
    let edge = |text: String| (text, Some(color), false);
    let mut out = vec![vec![edge(format!(
        "{pad}┌ {title} {}┐",
        "─".repeat(total - 4 - title_width)
    ))]];
    for row in rows {
        let mut left = inner;
        let mut runs = vec![edge(format!("{pad}│ "))];
        for (text, color, bold) in row {
            let cut: String = text.chars().take(left).collect();
            left -= cut.chars().count();
            runs.push((cut, color, bold));
        }
        runs.push(plain(" ".repeat(left)));
        runs.push(edge(" │".to_owned()));
        out.push(runs);
    }
    out.push(vec![edge(format!("{pad}└{}┘", "─".repeat(total - 2)))]);
    out
}

/// `error` as rows of a panel [`boxed`] at indent 2 on a screen `width` wide,
/// wrapped to the box rather than cut by it: an error that opens with a long
/// path would otherwise lose the reason after it.
fn error_rows(error: &str, width: usize) -> impl Iterator<Item = Vec<Run>> {
    let inner = width.saturating_sub(2 + 4);
    wrap(&format!("✗ {error}"), inner)
        .into_iter()
        .map(|line| vec![(line, Some(Color::Red), false)])
}

/// `text` in lines of at most `width` columns, broken at spaces where it can be.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for source in text.lines() {
        let mut rest = source.trim_end();
        if rest.is_empty() {
            lines.push(String::new());
            continue;
        }
        while rest.chars().count() > width {
            let cut = rest
                .char_indices()
                .nth(width)
                .map_or(rest.len(), |(at, _)| at);
            let at = rest[..cut].rfind(' ').filter(|at| *at > 0).unwrap_or(cut);
            lines.push(rest[..at].trim_end().to_owned());
            rest = rest[at..].trim_start();
        }
        lines.push(rest.to_owned());
    }
    lines
}

fn kinds_view(selected: usize, changing: bool, width: usize) -> View {
    let kinds = Kind::all();
    let mut body = vec![vec![plain("  What is it?")], Vec::new()];
    for (index, kind) in kinds.iter().enumerate() {
        let name = format!("{:<32} ", kind.choice());
        body.push(if index == selected {
            vec![(
                format!("› {name}{}", kind.written()),
                Some(Color::Yellow),
                true,
            )]
        } else {
            vec![plain(format!("  {name}")), dim(kind.written())]
        });
    }
    body.push(Vec::new());
    let kind = kinds[selected];
    let about = wrap(kind.about(), width.saturating_sub(4).max(20))
        .into_iter()
        .map(|text| vec![plain(text)])
        .collect();
    body.extend(boxed(kind.choice(), about, width, 0, Color::DarkGrey));
    View {
        title: if changing {
            " › kind"
        } else {
            " › new target"
        }
        .to_owned(),
        second: None,
        body,
        focus: selected + 2,
        status: (
            if changing {
                "the form keeps what it can; keys the new kind refuses go on save"
            } else {
                "the kind decides what the form asks for; it can be changed later"
            }
            .to_owned(),
            None,
        ),
        keys: vec![("Enter", "choose"), ("↑↓", "select"), ("Esc", "cancel")],
    }
}

fn typing_lines(typing: &Typing, width: usize) -> Vec<Vec<Run>> {
    let cursor = |focus: usize| if typing.focus == focus { "_" } else { "" };
    let masked = |text: &str| "•".repeat(text.chars().count());
    let mut rows = Vec::new();
    if !typing.fixed {
        rows.push(vec![plain(format!(
            "kept as    {}{}",
            typing.name,
            cursor(0)
        ))]);
    }
    rows.push(vec![plain(format!(
        "password   {}{}",
        masked(&typing.password),
        cursor(1)
    ))]);
    rows.push(vec![plain(format!(
        "again      {}{}",
        masked(&typing.again),
        cursor(2)
    ))]);
    if let Some(error) = &typing.error {
        rows.extend(error_rows(error, width));
    }
    rows.push(vec![dim(format!(
        "kept encrypted in [passwords] as {}, under the master password",
        typing.name
    ))]);
    rows.push(vec![dim(if typing.field.is_some() {
        "in this machine's keychain; written when the target is saved"
    } else {
        "in this machine's keychain; written when the next screen saves"
    })]);
    let title = if typing.fixed {
        format!("change {}", typing.name)
    } else {
        "a new password".to_owned()
    };
    boxed(&title, rows, width, 2, Color::DarkGrey)
}

/// A target's name for a sentence, before it has one.
fn display_name(draft: &TargetDraft) -> String {
    match draft.name.trim() {
        "" => "this target".to_owned(),
        name => name.to_owned(),
    }
}

/// The name a new password is offered under: the target's, made a valid
/// `[passwords]` name, with `-vnc` for a VNC server's own.
fn default_password_name(target: &str, field: Field) -> String {
    let base: String = target
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base = if base.is_empty() {
        "password".to_owned()
    } else {
        base
    };
    if field == Field::VncPassword {
        format!("{base}-vnc")
    } else {
        base
    }
}

fn field_text(draft: &TargetDraft, field: Field) -> &str {
    match field {
        Field::Name => &draft.name,
        Field::Host => &draft.host,
        Field::Port => &draft.port,
        Field::Username => &draft.username,
        Field::Domain => &draft.domain,
        Field::Size => &draft.size,
        _ => "",
    }
}

fn decoder(document: &Document, dir: &Path) -> Decoder {
    match document.file.hevc_archive(&crate::config::data_dir(dir)) {
        None => Decoder::Missing,
        // Only a named archive resolves to a path that is not there, and the
        // worker refuses to start on one.
        Some(path) if !path.is_file() => Decoder::Refused(format!("no file at {}", path.display())),
        Some(path) => match crate::hevc_wasm::HevcDecoder::load(&path) {
            Ok(_) => Decoder::Found,
            Err(error) => Decoder::Refused(format!("{error:#}")),
        },
    }
}

impl Typing {
    fn new(field: Option<Field>, name: String, fixed: bool) -> Self {
        Self {
            field,
            name,
            fixed,
            password: String::new(),
            again: String::new(),
            focus: if fixed { 1 } else { 0 },
            error: None,
        }
    }

    /// Take `key`: `None` to keep typing, `Some(true)` when the last row is
    /// entered, `Some(false)` when it is cancelled.
    fn key(&mut self, key: KeyEvent) -> Option<bool> {
        let first = usize::from(self.fixed);
        let field = match self.focus {
            0 => &mut self.name,
            1 => &mut self.password,
            _ => &mut self.again,
        };
        match key.code {
            KeyCode::Esc => return Some(false),
            KeyCode::Char(character) => field.push(character),
            KeyCode::Backspace => {
                field.pop();
            }
            KeyCode::Up | KeyCode::BackTab => self.focus = self.focus.saturating_sub(1).max(first),
            KeyCode::Down | KeyCode::Tab => self.focus = (self.focus + 1).min(2),
            KeyCode::Enter if self.focus == 2 => return Some(true),
            KeyCode::Enter => self.focus += 1,
            _ => {}
        }
        self.error = None;
        None
    }
}

impl Form {
    fn new(draft: Draft, focus: usize) -> Self {
        Self {
            draft,
            focus,
            editing: None,
            error: None,
            panel: None,
            dirty: false,
            asking: false,
        }
    }

    fn switch(&mut self, row: Row) {
        match (&mut self.draft, row) {
            (Draft::Target(draft), Row::Target(Field::VirtualDisplay)) => {
                draft.virtual_display = !draft.virtual_display;
            }
            (Draft::Target(draft), Row::Target(Field::Egfx)) => {
                draft.egfx = !draft.egfx;
                draft.virtual_displays = draft.virtual_displays.min(draft.max_displays());
            }
            (Draft::Meter { enabled, .. }, Row::MeterEnabled) => *enabled = !*enabled,
            _ => return,
        }
        self.dirty = true;
    }

    fn step(&mut self, row: Row, up: bool) {
        if let (Draft::Target(draft), Row::Target(Field::VirtualDisplays)) = (&mut self.draft, row)
        {
            let max = draft.max_displays();
            let next = if up {
                if draft.virtual_displays >= max {
                    1
                } else {
                    draft.virtual_displays + 1
                }
            } else {
                draft.virtual_displays.saturating_sub(1).max(1)
            };
            if next != draft.virtual_displays {
                draft.virtual_displays = next;
                self.dirty = true;
            }
        }
    }
}

impl Draft {
    fn rows(&self) -> Vec<Row> {
        match self {
            Self::Target(draft) => TARGET_FIELDS
                .iter()
                .map(|spec| spec.field)
                .filter(|field| draft.shows(*field))
                .map(Row::Target)
                .collect(),
            Self::Branding { .. } => vec![Row::BrandingText, Row::BrandingLogo],
            Self::Meter { .. } => vec![Row::MeterEnabled, Row::MeterDatabase, Row::MeterRecords],
            Self::Archive { .. } => vec![Row::Archive],
        }
    }

    fn text(&self, row: Row) -> String {
        match (self, row) {
            (Self::Target(draft), Row::Target(field)) => field_text(draft, field).to_owned(),
            (Self::Branding { text, .. }, Row::BrandingText) => text.clone(),
            (Self::Branding { logo, .. }, Row::BrandingLogo) => logo.clone(),
            (Self::Meter { database, .. }, Row::MeterDatabase) => database.clone(),
            (Self::Meter { records, .. }, Row::MeterRecords) => records.clone(),
            (Self::Archive { archive }, Row::Archive) => archive.clone(),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, row: Row, value: String) {
        let value = value.trim().to_owned();
        let slot = match (self, row) {
            (Self::Target(draft), Row::Target(field)) => match field {
                Field::Name => &mut draft.name,
                Field::Host => &mut draft.host,
                Field::Port => &mut draft.port,
                Field::Username => &mut draft.username,
                Field::Domain => &mut draft.domain,
                Field::Size => &mut draft.size,
                _ => return,
            },
            (Self::Branding { text, .. }, Row::BrandingText) => text,
            (Self::Branding { logo, .. }, Row::BrandingLogo) => logo,
            (Self::Meter { database, .. }, Row::MeterDatabase) => database,
            (Self::Meter { records, .. }, Row::MeterRecords) => records,
            (Self::Archive { archive }, Row::Archive) => archive,
            _ => return,
        };
        *slot = value;
    }

    fn help(&self, row: Row) -> &'static str {
        match (self, row) {
            (Self::Target(draft), Row::Target(field)) => fields::help(field, draft.kind),
            (_, Row::BrandingText) => {
                "the name the login page, the tab and the target picker show; empty is zDesk"
            }
            (_, Row::BrandingLogo) => "the tab's icon: a path to an image file, or a data: URL",
            (_, Row::MeterEnabled) => "records each browser socket's throughput in a SQLite file",
            (_, Row::MeterDatabase) => {
                "the SQLite file; a relative path is the instance directory's"
            }
            (_, Row::MeterRecords) => "records kept per target and socket; the oldest go first",
            (_, Row::Archive) => {
                "the page's software HEVC decoder, for High Performance Macs in Chrome or Safari"
            }
            _ => "",
        }
    }
}

impl Row {
    fn label(self) -> &'static str {
        match self {
            Self::Target(field) => fields::label(field),
            Self::BrandingText => "shown as",
            Self::BrandingLogo => "logo",
            Self::MeterEnabled => "recording",
            Self::MeterDatabase => "database",
            Self::MeterRecords => "records kept",
            Self::Archive => "archive",
        }
    }

    fn input(self) -> Input {
        match self {
            Self::Target(Field::Kind) => Input::Kind,
            Self::Target(Field::Password | Field::VncPassword) => Input::Secret,
            Self::Target(Field::VirtualDisplay | Field::Egfx) | Self::MeterEnabled => Input::Switch,
            Self::Target(Field::VirtualDisplays) => Input::Count,
            Self::Target(Field::Relay) => Input::Fixed,
            _ => Input::Text,
        }
    }
}

impl TargetDraft {
    fn reference(&self, field: Field) -> Option<&str> {
        match field {
            Field::Password => self.password.as_deref(),
            Field::VncPassword => self.vnc_password.as_deref(),
            _ => None,
        }
    }

    /// Point `field` at `name`. A password typed for a name neither row now
    /// names is dropped with it, so a change to a shared password is not saved
    /// for the targets that keep it once this one has moved to another.
    fn set_reference(&mut self, field: Field, name: Option<String>) {
        match field {
            Field::Password => self.password = name,
            Field::VncPassword => self.vnc_password = name,
            _ => {}
        }
        let (password, vnc) = (self.password.clone(), self.vnc_password.clone());
        self.secrets
            .retain(|typed, _| password.as_ref() == Some(typed) || vnc.as_ref() == Some(typed));
    }

    fn is_empty(&self, field: Field) -> bool {
        match field {
            Field::Password | Field::VncPassword => self.reference(field).is_none(),
            other => field_text(self, other).trim().is_empty(),
        }
    }
}

#[cfg(test)]
mod tests;
