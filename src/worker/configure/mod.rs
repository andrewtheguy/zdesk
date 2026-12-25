//! The configure screens: an instance's `zdesk.toml` edited in the TUI.
//!
//! Enter on an instance opens them. A file the worker's strict check refuses
//! opens a screen that says why and hands the file to the editor, since nothing
//! here can know what a broken file meant; `E` hands any file to the editor.
//! Otherwise the file is one list of what it holds, each section with a form
//! that shows only the keys its kind takes, takes typing on the row the cursor
//! is on, checks each value as the row is left, and saves through a review of
//! the exact lines the file gets. See [`document`] for how a change is made and
//! written.
//!
//! The keys are the instance list's: Enter opens the selected row, Esc goes
//! back a level, `n` adds, `m` renames, `D` deletes, `K` and `J` move, `E`
//! opens the file and `r` restarts. Letters are keys only where nothing is
//! typed, so a form saves with Ctrl+S or its last row.

mod diff;
mod document;
mod fields;

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use crossterm::style::Color;
use rust_i18n::t;

use self::diff::Change;
use self::document::{Candidate, Document, Opened, TargetDraft, WriteError};
use self::fields::{Field, Kind, TARGET_FIELDS};
use super::line_input::LineInput;
use super::manager::{Master, VERSION, clip, columns, key_bar, line, listed, offered, pad, spans};
use crate::config::{DEFAULT_BRANDING, DEFAULT_SIZE, TARGET_NAME_MAX, TargetNameError};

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
    /// The focused row: one of the draft's, or the save row after them.
    focus: usize,
    /// The focused text row's value as it is typed, kept when the row is left.
    input: Option<LineInput>,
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
        to: LineInput,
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
    name: LineInput,
    /// A value changed under its own name rather than a new one named here.
    fixed: bool,
    password: LineInput,
    again: LineInput,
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
            (Ok(()), Screen::Invalid { .. }) => (
                t!("configure.edited.refused", name = name).into_owned(),
                true,
            ),
            (Ok(()), _) => (
                t!("configure.edited.valid", name = name).into_owned(),
                false,
            ),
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
        // A letter held with Ctrl or Alt is not a letter to type or a key to act
        // on. The screens have two such shortcuts, both where text is typed:
        // Ctrl+S saves a form, and Ctrl+U empties the line the cursor is in.
        if matches!(key.code, KeyCode::Char(_))
            && key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            let typing = matches!(
                self.screen,
                Screen::Form(_) | Screen::Passwords { panel: Some(_), .. }
            );
            let shortcut = matches!(key.code, KeyCode::Char('s' | 'u'))
                && key.modifiers == KeyModifiers::CONTROL;
            if !(typing && shortcut) {
                return Outcome::Stay;
            }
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
                KeyCode::Enter | KeyCode::Char('E') => {
                    (Screen::Invalid { error }, Outcome::EditFile)
                }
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
            KeyCode::Char('E') => (Screen::Overview { selected }, Outcome::EditFile),
            KeyCode::Char('r') => {
                if running {
                    (Screen::Overview { selected }, Outcome::Restart)
                } else {
                    self.say(
                        t!("configure.not_running", name = self.name).into_owned(),
                        false,
                    );
                    stay(selected)
                }
            }
            KeyCode::Char('n') => (
                Screen::Kinds {
                    selected: 0,
                    form: None,
                },
                Outcome::Stay,
            ),
            KeyCode::Enter => (self.open_row(selected), Outcome::Stay),
            KeyCode::Char('D') => {
                let Some(index) = target else {
                    self.say(t!("configure.delete_hint").into_owned(), false);
                    return stay(selected);
                };
                let name = self.document().file.targets[index].name.clone();
                let candidate = self
                    .document()
                    .candidate(|doc| document::delete_target(doc, index).map(|_| ()));
                match candidate {
                    Ok(candidate) => (
                        Screen::Review(Box::new(Review {
                            title: t!("configure.review.delete", name = name).into_owned(),
                            done: t!("configure.done.deleted", name = name).into_owned(),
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
                        "{}",
                        if up {
                            t!("configure.already_first", name = name)
                        } else {
                            t!("configure.already_last", name = name)
                        }
                    );
                    Ok(())
                });
                let moved = if up { selected - 1 } else { selected + 1 };
                match candidate.map(|candidate| self.document().write(&candidate)) {
                    Ok(Ok(())) => {
                        self.written = true;
                        self.load(moved);
                        self.say(t!("configure.moved", name = name).into_owned(), false);
                    }
                    Ok(Err(WriteError::Changed)) => self.say(changed(), true),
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
                            t!("configure.document.targets_not_tables").into_owned(),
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
            KeyCode::Esc | KeyCode::Char('q') => match form {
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
                        // On from the kind's row, whose rows it has just set.
                        form.go(1);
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
        let row = form.row();
        let input = row.map(Row::input);
        if key.code == KeyCode::Char('s') && key.modifiers == KeyModifiers::CONTROL {
            return if self.keep(&mut form) {
                self.save_form(form, master)
            } else {
                Screen::Form(form)
            };
        }
        match key.code {
            KeyCode::Up | KeyCode::BackTab => {
                if self.keep(&mut form) {
                    form.go(form.focus.saturating_sub(1));
                }
            }
            KeyCode::Down | KeyCode::Tab => {
                if self.keep(&mut form) {
                    form.go(form.focus + 1);
                }
            }
            KeyCode::Esc => {
                // First back to the value the row had, then out of the form.
                if form.edited() {
                    form.go(form.focus);
                } else if form.dirty {
                    form.asking = true;
                } else {
                    return self.overview_for(&form.draft);
                }
            }
            KeyCode::Enter => match (row, input) {
                (None, _) => return self.save_form(form, master),
                (_, Some(Input::Kind)) => {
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
                (Some(Row::Target(field)), Some(Input::Secret)) => {
                    if let Draft::Target(draft) = &form.draft {
                        let choices = self.choices(draft, field);
                        form.panel = Some(Panel::Choose {
                            field,
                            choices,
                            selected: 0,
                        });
                    }
                }
                // Enter alone walks a form down to its save row.
                _ => {
                    if self.keep(&mut form) {
                        form.go(form.focus + 1);
                    }
                }
            },
            KeyCode::Char(' ') if input == Some(Input::Switch) => {
                if let Some(row) = row {
                    form.switch(row);
                }
            }
            KeyCode::Left | KeyCode::Right if input == Some(Input::Count) => {
                if let Some(row) = row {
                    form.step(row, key.code == KeyCode::Right);
                }
            }
            KeyCode::Char(_) if input == Some(Input::Fixed) => {
                self.say(t!("configure.form.relay_fixed").into_owned(), false);
            }
            _ => {
                if let Some(line) = &mut form.input
                    && line.key(key)
                {
                    form.error = None;
                }
            }
        }
        // Rows come and go with others; keep the focus on one that is there.
        form.focus = form.focus.min(form.draft.rows().len());
        Screen::Form(form)
    }

    /// Keep what the focused text row holds, or say under it why not. A value
    /// left as it was is not checked again: a new target's rows start empty,
    /// and what a save needs of them it says at the save.
    fn keep(&self, form: &mut Form) -> bool {
        let (Some(row), Some(input)) = (form.row(), &form.input) else {
            return true;
        };
        let typed = input.text().trim().to_owned();
        if typed == form.draft.text(row).trim() {
            form.error = None;
            return true;
        }
        match self.check(&form.draft, row, &typed) {
            Ok(()) => {
                form.draft.set_text(row, typed);
                form.dirty = true;
                form.error = None;
                true
            }
            Err(error) => {
                form.error = Some(format!("{error:#}"));
                false
            }
        }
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
                        "{}",
                        t!(
                            "configure.form.required",
                            field = fields::label(missing.field),
                            kind = draft.kind.choice()
                        )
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
                    t!("configure.review.new_target", name = name).into_owned()
                };
                let done = t!("configure.done.saved", name = name).into_owned();
                (title, done, select, candidate)
            }
            Draft::Branding { text, logo } => (
                t!("configure.section.branding").into_owned(),
                t!("configure.done.branding").into_owned(),
                0,
                document.candidate(|doc| document::save_branding(doc, text, logo))?,
            ),
            Draft::Meter {
                enabled,
                database,
                records,
            } => (
                t!("configure.section.meter").into_owned(),
                t!("configure.done.meter").into_owned(),
                1,
                document.candidate(|doc| document::save_meter(doc, *enabled, database, records))?,
            ),
            Draft::Archive { archive } => (
                {
                    // Checked again: the file may have gone since it was typed.
                    self.check(draft, Row::Archive, archive.trim())?;
                    t!("configure.section.archive").into_owned()
                },
                t!("configure.done.archive").into_owned(),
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
        // The row a choice was made on, to move on from as Enter does elsewhere.
        let mut chosen = None;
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
                    Choice::Keep(_) => chosen = Some(field),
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
                        chosen = Some(field);
                    }
                    Choice::Clear => {
                        draft.set_reference(field, None);
                        form.dirty = true;
                        chosen = Some(field);
                    }
                },
                KeyCode::Esc | KeyCode::Char('q') => {}
                _ => {
                    form.panel = Some(Panel::Choose {
                        field,
                        choices,
                        selected,
                    });
                }
            },
            Some(Panel::Type(mut typing)) => match typing.key(key) {
                Some(true) => match self.typed(&typing, draft) {
                    Ok(()) => {
                        let field = typing.field.unwrap_or(Field::Password);
                        let name = typing.name.take();
                        draft.secrets.insert(name.clone(), typing.password.take());
                        draft.set_reference(field, Some(name));
                        form.dirty = true;
                        chosen = Some(field);
                    }
                    Err(error) => {
                        typing.error = Some(format!("{error:#}"));
                        form.panel = Some(Panel::Type(typing));
                    }
                },
                Some(false) => {}
                None => form.panel = Some(Panel::Type(typing)),
            },
            other => form.panel = other,
        }
        if let Some(field) = chosen {
            let next = form
                .draft
                .rows()
                .iter()
                .position(|row| *row == Row::Target(field))
                .map_or(form.focus, |at| at + 1);
            form.go(next);
        }
    }

    /// Whether a typed password can be kept under its name.
    fn typed(&self, typing: &Typing, draft: &TargetDraft) -> anyhow::Result<()> {
        let name = typing.name.text();
        crate::vault::valid_name(name)?;
        if !typing.fixed {
            anyhow::ensure!(
                !self.document().file.passwords.contains_key(name),
                "{}",
                t!("configure.password.exists", name = name)
            );
            anyhow::ensure!(
                !draft.secrets.contains_key(name)
                    || draft.reference(typing.field.unwrap_or(Field::Password)) == Some(name),
                "{}",
                t!("configure.password.typed_elsewhere", name = name)
            );
        }
        typed_twice(typing)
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
                    let name = typing.name.text().to_owned();
                    let refused = crate::vault::valid_name(&name)
                        .and_then(|()| {
                            anyhow::ensure!(
                                typing.fixed || !names.contains(&name),
                                "{}",
                                t!("configure.document.passwords_has", name = name)
                            );
                            Ok(())
                        })
                        .and_then(|()| typed_twice(&typing));
                    if let Err(error) = refused {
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
                    let secrets = [(name.clone(), typing.password.text().to_owned())].into();
                    let document = self.document();
                    let (title, done) = if typing.fixed {
                        (
                            t!("configure.review.password", name = name),
                            t!("configure.done.changed", name = name),
                        )
                    } else {
                        (
                            t!("configure.review.new_password", name = name),
                            t!("configure.done.saved", name = name),
                        )
                    };
                    match document
                        .candidate(|doc| document::put_secrets(doc, document, &secrets, &master))
                    {
                        Ok(candidate) => self.review(
                            Ok(candidate),
                            title.into_owned(),
                            done.into_owned(),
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
                KeyCode::Esc => back,
                KeyCode::Enter => {
                    let named = to.text().trim().to_owned();
                    let candidate = self
                        .document()
                        .candidate(|doc| document::rename_password(doc, &from, &named));
                    match candidate {
                        Ok(candidate) => self.review(
                            Ok(candidate),
                            t!("configure.review.rename", name = from).into_owned(),
                            t!("configure.done.renamed", from = from, to = named).into_owned(),
                            PASSWORDS_ROW,
                            back,
                        ),
                        Err(refused) => {
                            error = Some(format!("{refused:#}"));
                            stay(Some(Panel::Rename { from, to, error }))
                        }
                    }
                }
                _ => {
                    if to.key(key) {
                        error = None;
                    }
                    stay(Some(Panel::Rename { from, to, error }))
                }
            },
            _ => {
                if key.code == KeyCode::Char('n') {
                    return stay(Some(Panel::Type(Typing::new(None, String::new(), false))));
                }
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
                    // From the name it changes, which is often most of the new one.
                    KeyCode::Char('m') => stay(Some(Panel::Rename {
                        to: LineInput::new(name.clone()),
                        from: name,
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
                                t!(
                                    "configure.password.in_use",
                                    name = name,
                                    users = listed(&users)
                                )
                                .into_owned(),
                                true,
                            );
                            return back;
                        }
                        let candidate = self
                            .document()
                            .candidate(|doc| document::delete_password(doc, &name));
                        self.review(
                            candidate,
                            t!("configure.review.delete", name = name).into_owned(),
                            t!("configure.done.deleted", name = name).into_owned(),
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
                KeyCode::Char('E') => (Screen::Review(review), Outcome::EditFile),
                KeyCode::Char('R') => {
                    self.load(review.select);
                    self.say(t!("configure.review.reloaded").into_owned(), false);
                    (Screen::Overview { selected: 0 }, Outcome::Stay)
                }
                KeyCode::Esc | KeyCode::Char('q') => (review.back, Outcome::Stay),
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
            KeyCode::Esc | KeyCode::Char('q') => return (review.back, Outcome::Stay),
            KeyCode::Enter => match self.document().write(&review.candidate) {
                Ok(()) => {
                    self.written = true;
                    self.load(review.select);
                    let mut done = review.done.clone();
                    if running {
                        done.push_str(&t!("configure.done.restart_hint", name = self.name));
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
                anyhow::ensure!(!value.is_empty(), "{}", t!("configure.check.name_required"));
                match crate::config::check_target_name(value) {
                    Ok(()) => {}
                    Err(TargetNameError::TooLong) => {
                        anyhow::bail!("{}", t!("configure.check.name_long", max = TARGET_NAME_MAX))
                    }
                    Err(TargetNameError::Character(refused)) => anyhow::bail!(
                        "{}",
                        t!(
                            "configure.check.name_character",
                            character = format!("{refused:?}")
                        )
                    ),
                }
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
                anyhow::ensure!(!taken, "{}", t!("configure.check.name_taken", name = value));
            }
            Row::Target(Field::Host) => {
                anyhow::ensure!(!value.is_empty(), "{}", t!("configure.check.host_required"));
                anyhow::ensure!(
                    !value.contains(char::is_whitespace),
                    "{}",
                    t!("configure.check.host_spaces")
                );
            }
            Row::Target(Field::Port) if !value.is_empty() => {
                let port: u16 = value
                    .parse()
                    .map_err(|_| anyhow::anyhow!("{}", t!("configure.check.port")))?;
                anyhow::ensure!(port != 0, "{}", t!("configure.check.port"));
            }
            Row::Target(Field::Size) if !value.is_empty() => {
                let (w, h) = crate::config::parse_size(value)?;
                anyhow::ensure!(w > 0 && h > 0, "{}", t!("configure.check.size"));
            }
            Row::BrandingLogo if !value.is_empty() => crate::config::check_logo(value)?,
            Row::MeterRecords if !value.is_empty() => {
                // An integer as TOML writes one, which is what the save writes.
                let records: i64 = value
                    .parse()
                    .map_err(|_| anyhow::anyhow!("{}", t!("configure.check.records")))?;
                anyhow::ensure!(records >= 1, "{}", t!("configure.check.records_min"));
            }
            Row::Archive if !value.is_empty() => {
                let path = crate::config::data_dir(&self.dir).join(value);
                anyhow::ensure!(
                    path.is_file(),
                    "{}",
                    t!("configure.check.no_file", path = path.display())
                );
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
    ) -> std::io::Result<Option<(u16, u16)>> {
        let view = self.view(width as usize, running);
        let title = t!(
            "configure.title",
            version = VERSION,
            name = self.name,
            view = view.title
        );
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
        // Where text is typed, if the row it is typed on is in view.
        let cursor = view.cursor.and_then(|(line, column)| {
            let row = line.checked_sub(start).filter(|row| *row < available)?;
            let column = column.min((width as usize).saturating_sub(1));
            Some((column as u16, 3 + row as u16))
        });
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
            .map(|(key, label)| (*key, t!(*label)))
            .collect();
        key_bar(frame, rule + 2, width, &keys)?;
        Ok(cursor)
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
        let mut body = boxed(&t!("configure.invalid.title"), rows, width, 0, Color::Red);
        body.push(Vec::new());
        for text in wrap(&t!("configure.invalid.explain"), inner) {
            body.push(vec![plain(format!("  {text}"))]);
        }
        body.push(Vec::new());
        body.push(vec![(
            format!(
                "  {}",
                t!("configure.invalid.press_enter", editor = self.editor)
            ),
            Some(Color::Yellow),
            true,
        )]);
        let status = if running {
            t!("configure.invalid.running", name = self.name)
        } else {
            t!("configure.invalid.stopped", name = self.name)
        }
        .into_owned();
        View {
            title: String::new(),
            second: None,
            body,
            focus: 0,
            cursor: None,
            status: (status, None),
            keys: vec![
                ("Enter", "configure.key.edit_the_file"),
                ("Esc", "configure.key.back"),
            ],
        }
    }

    fn overview_view(&self, selected: usize, running: bool) -> View {
        let document = self.document();
        let file = &document.file;
        let mut body = vec![vec![dim(format!(
            "  {}",
            t!("configure.overview.instance")
        ))]];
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
        let logo = if logo {
            t!("configure.overview.with_logo")
        } else {
            t!("configure.overview.no_logo")
        };
        let (meter, meter_hint) = if document.meter_enabled() {
            let database = document.section_str("meter", "database");
            let database = if database.is_empty() {
                "meter.sqlite3".to_owned()
            } else {
                database
            };
            (
                t!("configure.on").into_owned(),
                t!("configure.overview.meter_into", database = database).into_owned(),
            )
        } else {
            (t!("configure.off").into_owned(), String::new())
        };
        let archive = document.section_str("hevc_wasm", "archive");
        let archive = if archive.is_empty() {
            t!("configure.overview.release_archive").into_owned()
        } else {
            archive
        };
        let decoder = match &self.decoder {
            Decoder::Found => t!("configure.overview.decoder_found"),
            Decoder::Missing => t!("configure.overview.decoder_missing"),
            Decoder::Refused(_) => t!("configure.overview.decoder_refused"),
        };
        let unnamed = file
            .passwords
            .keys()
            .filter(|name| document.users(name).is_empty())
            .count();
        let passwords = if file.passwords.is_empty() {
            t!("configure.none").into_owned()
        } else {
            file.passwords.len().to_string()
        };
        let unnamed = match unnamed {
            0 => String::new(),
            1 => t!("configure.overview.unnamed_one").into_owned(),
            n => t!("configure.overview.unnamed_many", count = n).into_owned(),
        };
        let instance_rows = [
            (
                "configure.section.branding",
                branding.unwrap_or(DEFAULT_BRANDING).to_owned(),
                branding.is_none(),
                if branding.is_none() {
                    t!("configure.overview.default_with", logo = logo).into_owned()
                } else {
                    logo.into_owned()
                },
            ),
            ("configure.section.meter", meter, false, meter_hint),
            (
                "configure.section.archive",
                archive,
                false,
                decoder.into_owned(),
            ),
            ("configure.section.passwords", passwords, false, unnamed),
        ];
        for (index, (label, value, faint, hint)) in instance_rows.into_iter().enumerate() {
            body.push(form_row(
                index == selected,
                &t!(label),
                &value,
                faint,
                &hint,
            ));
        }
        body.push(Vec::new());
        body.push(vec![dim(format!(
            "  {} {} {}",
            pad(&t!("configure.overview.target"), 16),
            pad(&t!("configure.overview.kind"), 32),
            t!("configure.overview.address")
        ))]);
        let mut focus = selected + 1;
        for (index, target) in file.targets.iter().enumerate() {
            let chosen = INSTANCE_ROWS + index == selected;
            let port = if target.port == 0 {
                Kind::of(target.protocol, target.subtype).default_port()
            } else {
                target.port
            };
            let text = format!(
                "{} {} {} {}",
                if chosen { '›' } else { ' ' },
                pad(&target.name, 16),
                pad(&Kind::of(target.protocol, target.subtype).label(), 32),
                crate::engine::host_port(&target.host, port)
            );
            body.push(vec![if chosen {
                (text, Some(Color::Yellow), true)
            } else {
                plain(text)
            }]);
        }
        let add = INSTANCE_ROWS + file.targets.len() == selected;
        let add_target = t!("configure.overview.add_target");
        body.push(vec![if add {
            (format!("› {add_target}"), Some(Color::Yellow), true)
        } else {
            dim(format!("  {add_target}"))
        }]);
        if selected >= INSTANCE_ROWS {
            focus = selected + 3;
        }
        let status = match (&self.decoder, selected) {
            (Decoder::Refused(why), 2) => (why.clone(), Some(Color::Red)),
            _ if running => (
                t!("configure.overview.running", name = self.name).into_owned(),
                None,
            ),
            _ => (
                t!("configure.overview.reads", name = self.name).into_owned(),
                None,
            ),
        };
        let mut keys = vec![
            (
                "Enter",
                if add {
                    "configure.key.add"
                } else {
                    "configure.key.edit"
                },
            ),
            ("n", "configure.key.new"),
        ];
        if selected >= INSTANCE_ROWS && !add {
            keys.extend([("D", "configure.key.delete"), ("K J", "configure.key.move")]);
        }
        if running {
            keys.push(("r", "configure.key.restart"));
        }
        keys.extend([
            ("E", "configure.key.edit_file"),
            ("Esc", "configure.key.back"),
        ]);
        View {
            title: String::new(),
            second: None,
            body,
            focus,
            cursor: None,
            status,
            keys,
        }
    }

    fn form_view(&self, form: &Form, width: usize) -> View {
        let rows = form.draft.rows();
        let focus = form.focus.min(rows.len());
        let mut body = Vec::new();
        let mut focus_line = 0;
        let mut cursor = None;
        for (index, row) in rows.iter().enumerate() {
            let chosen = index == focus;
            if chosen {
                focus_line = body.len();
            }
            let (value, faint, hint) = self.value(&form.draft, *row);
            match &form.input {
                Some(input) if chosen => {
                    // What an empty row would be, dim behind the cursor, until
                    // something is typed over it.
                    let unset = input.text().is_empty() && form.draft.text(*row).is_empty();
                    let mut runs = if unset {
                        form_row(true, &row.label(), &value, true, &hint)
                    } else {
                        form_row(true, &row.label(), "", false, "")
                    };
                    let lead = columns(&runs[0].0);
                    let (shown, column) = input.window(width.saturating_sub(lead), false);
                    if !unset {
                        runs.push(plain(shown));
                    }
                    cursor = Some((body.len(), lead + column));
                    body.push(runs);
                }
                _ => body.push(form_row(chosen, &row.label(), &value, faint, &hint)),
            }
            if chosen && let Some(error) = &form.error {
                body.push(vec![
                    plain(" ".repeat(20)),
                    (format!("✗ {error}"), Some(Color::Red), false),
                ]);
                focus_line = body.len() - 1;
            }
            if chosen && let Some(panel) = &form.panel {
                let (lines, typed) = self.panel_lines(panel, &form.draft, width);
                let top = body.len();
                let count = lines.len();
                body.extend(lines);
                cursor = typed.map(|(line, column)| (top + line, column));
                focus_line = match panel {
                    // The selected choice, under the box's top border when it has one.
                    Panel::Choose {
                        choices, selected, ..
                    } => top + selected + usize::from(count > choices.len()),
                    _ => body.len() - 1,
                };
            }
        }
        // The save row, the last one Enter walks down to.
        body.push(Vec::new());
        let saving = focus == rows.len();
        if saving {
            focus_line = body.len();
        }
        let mut save = selectable(saving, &t!("configure.form.save"));
        save.push(dim("  Ctrl+S"));
        body.push(save);
        if form.asking {
            cursor = None;
        }
        if let Draft::Target(draft) = &form.draft
            && form.panel.is_none()
            && let Some(target) = draft.preview()
        {
            let choices = offered(&target);
            let offers = if choices.is_empty() {
                t!("tui.specs.offers_nothing").into_owned()
            } else {
                listed(&choices)
            };
            body.push(Vec::new());
            body.push(vec![dim(format!("  {}", t!("configure.form.picker")))]);
            for line in wrap(&offers, width.saturating_sub(4).max(20)) {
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
                    format!(" › {}", t!("configure.section.new_target"))
                },
                Some(draft.kind.heading()),
            ),
            Draft::Branding { .. } => (format!(" › {}", t!("configure.section.branding")), None),
            Draft::Meter { .. } => (format!(" › {}", t!("configure.section.meter")), None),
            Draft::Archive { .. } => (format!(" › {}", t!("configure.section.archive")), None),
        };
        let help = match rows.get(focus) {
            Some(row) => form.draft.help(*row),
            None => t!("configure.form.save_help").into_owned(),
        };
        let fields = ("↑↓", "configure.key.field");
        let save = ("Ctrl+S", "configure.key.save");
        let back = ("Esc", "configure.key.back");
        let (status, keys) = if form.asking {
            (
                (
                    t!(
                        "configure.form.discard",
                        name = title.trim_start_matches(" › ")
                    )
                    .into_owned(),
                    Some(Color::Yellow),
                ),
                vec![
                    ("y", "configure.key.discard"),
                    ("Esc", "configure.key.keep_editing"),
                ],
            )
        } else {
            match &form.panel {
                Some(Panel::Choose { .. }) => (
                    (t!("configure.form.choose_status").into_owned(), None),
                    CHOOSE_KEYS.to_vec(),
                ),
                Some(Panel::Type(_)) => (
                    (t!("configure.form.typing_status").into_owned(), None),
                    TYPING_KEYS.to_vec(),
                ),
                _ => (
                    (help, None),
                    match rows.get(focus).map(|row| row.input()) {
                        None => vec![("Enter", "configure.key.save"), fields, back],
                        Some(Input::Text) => vec![
                            ("Enter", "configure.key.next"),
                            fields,
                            save,
                            if form.edited() {
                                ("Esc", "configure.key.undo")
                            } else {
                                back
                            },
                        ],
                        Some(Input::Switch) => {
                            vec![("Space", "configure.key.switch"), fields, save, back]
                        }
                        Some(Input::Count) => {
                            vec![("← →", "configure.key.change"), fields, save, back]
                        }
                        Some(Input::Kind | Input::Secret) => {
                            vec![("Enter", "configure.key.edit"), fields, save, back]
                        }
                        Some(Input::Fixed) => vec![fields, save, back],
                    },
                ),
            }
        };
        View {
            title,
            second,
            body,
            focus: focus_line,
            cursor,
            status,
            keys,
        }
    }

    /// A row's value as the form shows it, whether it is a default, and the
    /// hint beside it.
    fn value(&self, draft: &Draft, row: Row) -> (String, bool, String) {
        let given = |value: &str, default: &str, hint: &str| -> (String, bool, String) {
            if value.is_empty() {
                (default.to_owned(), true, t!(hint).into_owned())
            } else {
                (value.to_owned(), false, String::new())
            }
        };
        let switch = |on: bool| {
            (
                t!(if on { "configure.on" } else { "configure.off" }).into_owned(),
                false,
                t!("configure.value.space_switches").into_owned(),
            )
        };
        let not_set = t!("configure.value.not_set");
        match (draft, row) {
            (Draft::Target(draft), Row::Target(field)) => match field {
                Field::Kind => (
                    draft.kind.label(),
                    false,
                    t!("configure.value.enter_changes").into_owned(),
                ),
                Field::Name | Field::Host => given(
                    field_text(draft, field),
                    &not_set,
                    "configure.value.required",
                ),
                Field::Port => given(
                    &draft.port,
                    &draft.kind.default_port().to_string(),
                    "configure.value.default",
                ),
                Field::Username => given(
                    &draft.username,
                    &not_set,
                    if fields::required(field, draft.kind) {
                        "configure.value.required"
                    } else {
                        "configure.value.optional_with_password"
                    },
                ),
                Field::Domain => given(&draft.domain, &not_set, "configure.value.optional"),
                Field::Password | Field::VncPassword => match draft.reference(field) {
                    None => (
                        not_set.clone().into_owned(),
                        true,
                        if fields::required(field, draft.kind) {
                            t!("configure.value.required_enter_sets")
                        } else {
                            t!("configure.value.enter_sets")
                        }
                        .into_owned(),
                    ),
                    Some(name) => {
                        let hint = if draft.secrets.contains_key(name) {
                            t!("configure.value.typed").into_owned()
                        } else {
                            let others = self.others(draft, name);
                            if others.is_empty() {
                                String::new()
                            } else {
                                t!("configure.value.also", names = listed(&others)).into_owned()
                            }
                        };
                        (name.to_owned(), false, hint)
                    }
                },
                Field::VirtualDisplay => {
                    let (value, faint, _) = switch(draft.virtual_display);
                    (
                        value,
                        faint,
                        t!("configure.value.unofficial_switch").into_owned(),
                    )
                }
                Field::Size => {
                    let (w, h) = DEFAULT_SIZE;
                    given(&draft.size, &format!("{w}x{h}"), "configure.value.default")
                }
                Field::Egfx => switch(draft.egfx),
                Field::VirtualDisplays => {
                    let default = draft.virtual_displays == 1;
                    let max = draft.max_displays();
                    (
                        draft.virtual_displays.to_string(),
                        default,
                        if max == 1 {
                            t!("configure.value.needs_pipeline")
                        } else if default {
                            t!("configure.value.default_displays_range", max = max)
                        } else {
                            t!("configure.value.displays_range", max = max)
                        }
                        .into_owned(),
                    )
                }
                Field::Relay => (
                    draft.relay.clone().unwrap_or_default(),
                    true,
                    t!("configure.value.relay").into_owned(),
                ),
            },
            (Draft::Branding { text, .. }, Row::BrandingText) => {
                given(text, DEFAULT_BRANDING, "configure.value.default")
            }
            (Draft::Branding { logo, .. }, Row::BrandingLogo) => {
                given(logo, &t!("configure.none"), "configure.value.logo_hint")
            }
            (Draft::Meter { enabled, .. }, Row::MeterEnabled) => switch(*enabled),
            (Draft::Meter { database, .. }, Row::MeterDatabase) => {
                given(database, "meter.sqlite3", "configure.value.in_instance_dir")
            }
            (Draft::Meter { records, .. }, Row::MeterRecords) => {
                given(records, "10080", "configure.value.week_of_minutes")
            }
            (Draft::Archive { archive }, Row::Archive) => given(
                archive,
                &crate::hevc_wasm::archive_name(),
                "configure.value.in_data_dir",
            ),
            _ => (String::new(), false, String::new()),
        }
    }

    /// A panel's lines, and the line and column its cursor is on if it types.
    fn panel_lines(
        &self,
        panel: &Panel,
        draft: &Draft,
        width: usize,
    ) -> (Vec<Vec<Run>>, Option<(usize, usize)>) {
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
                    return (Vec::new(), None);
                };
                let rows = choices
                    .iter()
                    .enumerate()
                    .map(|(index, choice)| {
                        let text = match choice {
                            Choice::Keep(name) => t!("configure.password.keep", name = name),
                            Choice::Change(name) => {
                                let all = self.others(draft, name).len() + 1;
                                if all > 1 {
                                    t!("configure.password.change_all", name = name, count = all)
                                } else {
                                    t!("configure.password.change", name = name)
                                }
                            }
                            Choice::New => match draft.reference(*field) {
                                Some(name) if !self.others(draft, name).is_empty() => {
                                    t!("configure.password.new_alone", name = display_name(draft))
                                }
                                _ => t!("configure.password.new"),
                            },
                            Choice::Use(name) => {
                                let users: Vec<_> = self
                                    .document()
                                    .users(name)
                                    .into_iter()
                                    .map(|(target, _)| target)
                                    .collect();
                                let users = if users.is_empty() {
                                    t!("configure.password.named_by_none")
                                } else {
                                    t!("configure.password.used_by", users = listed(&users))
                                };
                                format!("{} {users}", pad(name, 16)).into()
                            }
                            Choice::Clear => t!("configure.none"),
                        };
                        selectable(index == *selected, &text)
                    })
                    .collect();
                let title = t!(
                    "configure.password.panel_title",
                    field = fields::label(*field),
                    target = display_name(draft)
                );
                (boxed(&title, rows, width, 2, Color::DarkGrey), None)
            }
            Panel::Type(typing) => typing_lines(typing, width),
            Panel::Rename { from, to, error } => {
                let (row, column) = typed_row("configure.password.new_name", to, false, width);
                let mut rows = vec![row];
                if let Some(error) = error {
                    rows.extend(error_rows(error, width));
                }
                rows.push(vec![dim(t!("configure.password.renamed_with"))]);
                let title = t!("configure.review.rename", name = from);
                typing_box(&title, rows, width, (0, column))
            }
        }
    }

    fn passwords_view(&self, selected: usize, panel: Option<&Panel>, width: usize) -> View {
        let document = self.document();
        let mut body = vec![vec![dim(format!(
            "  {} {}",
            pad(&t!("configure.passwords.name"), 16),
            t!("configure.passwords.used_by")
        ))]];
        let mut focus = 0;
        let mut cursor = None;
        let mut status = (String::new(), None);
        // A new one is typed under the list, as no row is its own yet.
        let adding = match panel {
            Some(Panel::Type(typing)) if !typing.fixed => Some(typing),
            _ => None,
        };
        for (index, name) in document.file.passwords.keys().enumerate() {
            let users = document.users(name);
            let named: Vec<_> = users
                .iter()
                .map(|(target, vnc)| {
                    if *vnc {
                        t!("configure.passwords.vnc_user", target = target).into_owned()
                    } else {
                        (*target).to_owned()
                    }
                })
                .collect();
            let value = &document.file.passwords[name];
            let used = if value.is_empty() {
                t!("configure.passwords.placeholder").into_owned()
            } else if named.is_empty() {
                t!("configure.passwords.no_target").into_owned()
            } else {
                listed(&named)
            };
            let chosen = index == selected && adding.is_none();
            let mut runs = vec![if chosen {
                (format!("› {} ", pad(name, 16)), Some(Color::Yellow), true)
            } else {
                plain(format!("  {} ", pad(name, 16)))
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
                        0 => t!("configure.password.unused", name = name),
                        1 => t!("configure.password.used_by", users = users[0].0),
                        n => t!("configure.password.used_by_many", count = n),
                    }
                    .into_owned(),
                    None,
                );
                if let Some(panel) = panel {
                    let (lines, typed) = match panel {
                        Panel::Type(typing) => typing_lines(typing, width),
                        other => self.panel_lines(
                            other,
                            &Draft::Archive {
                                archive: String::new(),
                            },
                            width,
                        ),
                    };
                    cursor = typed.map(|(line, column)| (body.len() + line, column));
                    body.extend(lines);
                    focus = body.len() - 1;
                }
            }
        }
        if let Some(typing) = adding {
            let (lines, typed) = typing_lines(typing, width);
            cursor = typed.map(|(line, column)| (body.len() + line, column));
            body.extend(lines);
            focus = body.len() - 1;
        } else if document.file.passwords.is_empty() {
            body.push(vec![dim(format!(
                "  {}",
                t!("configure.passwords.none_yet")
            ))]);
        }
        body.push(Vec::new());
        body.push(vec![dim(format!(
            "  {}",
            t!("configure.passwords.keychain")
        ))]);
        let keys = match panel {
            Some(Panel::Type(_)) => TYPING_KEYS.to_vec(),
            Some(_) => vec![
                ("Enter", "configure.key.rename"),
                ("Esc", "configure.key.cancel"),
            ],
            None if document.file.passwords.is_empty() => {
                vec![("n", "configure.key.new"), ("Esc", "configure.key.back")]
            }
            None => vec![
                ("Enter", "configure.key.change"),
                ("n", "configure.key.new"),
                ("m", "configure.key.rename"),
                ("D", "configure.key.delete"),
                ("Esc", "configure.key.back"),
            ],
        };
        View {
            title: format!(" › {}", t!("configure.section.passwords")),
            second: None,
            body,
            focus,
            cursor,
            status,
            keys,
        }
    }

    fn review_view(&self, review: &Review, running: bool) -> View {
        let mut body = vec![
            vec![plain(format!("  {}", t!("configure.review.lines")))],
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
                (changed(), Some(Color::Red)),
                vec![
                    ("E", "configure.key.edit_file"),
                    ("R", "configure.key.reload"),
                    ("Esc", "configure.key.back"),
                ],
            )
        } else {
            let reads = if running {
                t!("configure.review.reads_running", name = self.name)
            } else {
                t!("configure.review.reads")
            };
            (
                (reads.into_owned(), Some(Color::Green)),
                vec![
                    ("Enter", "configure.key.save"),
                    ("↑↓", "configure.key.scroll"),
                    ("Esc", "configure.key.keep_editing"),
                ],
            )
        };
        View {
            title: format!(" › {}", review.title),
            second: None,
            body,
            focus: 0,
            cursor: None,
            status,
            keys,
        }
    }
}

/// What is said when the file was saved elsewhere since it was read.
fn changed() -> String {
    t!("configure.review.changed").into_owned()
}

/// The keys of a list of choices, and of a password typed twice.
const CHOOSE_KEYS: [(&str, &str); 3] = [
    ("Enter", "configure.key.choose"),
    ("↑↓", "configure.key.select"),
    ("Esc", "configure.key.cancel"),
];
const TYPING_KEYS: [(&str, &str); 3] = [
    ("Enter", "configure.key.next"),
    ("Tab", "configure.key.field"),
    ("Esc", "configure.key.cancel"),
];

/// What one screen shows: everything between the header and the status line,
/// the line to keep in view, and the bottom two rows.
struct View {
    /// After `› configure` in the title.
    title: String,
    /// The second row, the file's path unless given.
    second: Option<String>,
    body: Vec<Vec<Run>>,
    focus: usize,
    /// The line of the body, and the column, where text is being typed.
    cursor: Option<(usize, usize)>,
    status: (String, Option<Color>),
    /// Each key, and the string table's key for what it does.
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
/// in 29, a default's value dim. A label too wide for its columns keeps a space
/// after it.
fn form_row(chosen: bool, label: &str, value: &str, faint: bool, hint: &str) -> Vec<Run> {
    let label = if columns(label) < 18 {
        pad(label, 18)
    } else {
        format!("{label} ")
    };
    let lead = format!("{} {label}", if chosen { '›' } else { ' ' });
    let mut runs = vec![if chosen {
        (lead, Some(Color::Yellow), true)
    } else {
        plain(lead)
    }];
    if !value.is_empty() {
        runs.push(if faint { dim(value) } else { plain(value) });
    }
    if !hint.is_empty() {
        let gap = 29usize.saturating_sub(columns(value)).max(2);
        runs.push(plain(" ".repeat(gap)));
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
    let title_width = columns(title);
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
            let cut = clip(&text, left).to_owned();
            left -= columns(&cut);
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
/// Chinese, which has no spaces, breaks between any two characters; a wide
/// character takes two columns, and is never split.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(2);
    let mut lines = Vec::new();
    for source in text.lines() {
        let mut rest = source.trim_end();
        if rest.is_empty() {
            lines.push(String::new());
            continue;
        }
        while columns(rest) > width {
            // At least one character, so the wrap moves on even when the first
            // is wider than the line (`⸻`, U+2E3B, takes three columns).
            let first = rest.chars().next().map_or(0, char::len_utf8);
            let cut = clip(rest, width).len().max(first);
            // At a space, unless the line has none or the text at the cut runs
            // straight on from Chinese, which breaks anywhere.
            let wide_at_cut = rest[..cut]
                .chars()
                .next_back()
                .is_some_and(|c| unicode_width::UnicodeWidthChar::width(c) == Some(2))
                || rest[cut..]
                    .chars()
                    .next()
                    .is_some_and(|c| unicode_width::UnicodeWidthChar::width(c) == Some(2));
            let at = if rest[cut..].starts_with(' ') || wide_at_cut {
                cut
            } else {
                rest[..cut].rfind(' ').filter(|at| *at > 0).unwrap_or(cut)
            };
            lines.push(rest[..at].trim_end().to_owned());
            rest = rest[at..].trim_start();
        }
        lines.push(rest.to_owned());
    }
    lines
}

fn kinds_view(selected: usize, changing: bool, width: usize) -> View {
    let kinds = Kind::all();
    let mut body = vec![
        vec![plain(format!("  {}", t!("configure.kinds.question")))],
        Vec::new(),
    ];
    for (index, kind) in kinds.iter().enumerate() {
        let name = format!("{} ", pad(&kind.choice(), 32));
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
    let about = wrap(&kind.about(), width.saturating_sub(4).max(20))
        .into_iter()
        .map(|text| vec![plain(text)])
        .collect();
    body.extend(boxed(&kind.choice(), about, width, 0, Color::DarkGrey));
    let (title, status) = if changing {
        ("configure.section.kind", "configure.kinds.changing")
    } else {
        ("configure.section.new_target", "configure.kinds.new")
    };
    View {
        title: format!(" › {}", t!(title)),
        second: None,
        body,
        focus: selected + 2,
        cursor: None,
        status: (t!(status).into_owned(), None),
        keys: CHOOSE_KEYS.to_vec(),
    }
}

/// One row of a panel that takes typing, a `label` and the line after it, and
/// the column of its cursor within the row. The panel is [`boxed`] at indent 2
/// on a screen `width` wide, and the line shows the part its cursor is in.
fn typed_row(label: &str, line: &LineInput, masked: bool, width: usize) -> (Vec<Run>, usize) {
    let label = format!("{} ", pad(&t!(label), 10));
    let lead = columns(&label);
    let (shown, column) = line.window(width.saturating_sub(2 + 4 + lead), masked);
    (vec![plain(format!("{label}{shown}"))], lead + column)
}

/// `rows` as a panel [`boxed`] at indent 2, with the cursor that is on line
/// `cursor.0` of them at column `cursor.1` put where the box leaves it.
fn typing_box(
    title: &str,
    rows: Vec<Vec<Run>>,
    width: usize,
    cursor: (usize, usize),
) -> (Vec<Vec<Run>>, Option<(usize, usize)>) {
    let count = rows.len();
    let lines = boxed(title, rows, width, 2, Color::DarkGrey);
    // A screen too narrow for the box shows the rows bare.
    let cursor = if lines.len() > count {
        (cursor.0 + 1, cursor.1 + 4)
    } else {
        cursor
    };
    (lines, Some(cursor))
}

fn typing_lines(typing: &Typing, width: usize) -> (Vec<Vec<Run>>, Option<(usize, usize)>) {
    let mut rows = Vec::new();
    let mut cursor = (0, 0);
    let fields = [
        ("configure.password.kept_as", &typing.name, false),
        ("configure.password.password", &typing.password, true),
        ("configure.password.again", &typing.again, true),
    ];
    for (focus, (label, line, masked)) in fields.into_iter().enumerate() {
        if focus == 0 && typing.fixed {
            continue;
        }
        let (row, column) = typed_row(label, line, masked, width);
        if focus == typing.focus {
            cursor = (rows.len(), column);
        }
        rows.push(row);
    }
    if let Some(error) = &typing.error {
        rows.extend(error_rows(error, width));
    }
    rows.push(vec![dim(t!(
        "configure.password.kept_encrypted",
        name = if typing.name.text().is_empty() {
            "…"
        } else {
            typing.name.text()
        }
    ))]);
    rows.push(vec![dim(if typing.field.is_some() {
        t!("configure.password.written_with_target")
    } else {
        t!("configure.password.written_next")
    })]);
    let title = if typing.fixed {
        t!("configure.password.change", name = typing.name.text())
    } else {
        t!("configure.password.new_title")
    };
    typing_box(&title, rows, width, cursor)
}

/// Whether a password was typed, and the same both times.
fn typed_twice(typing: &Typing) -> anyhow::Result<()> {
    anyhow::ensure!(
        !typing.password.text().is_empty(),
        "{}",
        t!("configure.password.empty")
    );
    anyhow::ensure!(
        typing.password.text() == typing.again.text(),
        "{}",
        t!("configure.password.mismatch")
    );
    Ok(())
}

/// A target's name for a sentence, before it has one.
fn display_name(draft: &TargetDraft) -> String {
    match draft.name.trim() {
        "" => t!("configure.password.this_target").into_owned(),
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
        Some(path) if !path.is_file() => {
            Decoder::Refused(t!("configure.check.no_file", path = path.display()).into_owned())
        }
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
            name: LineInput::new(name),
            fixed,
            password: LineInput::default(),
            again: LineInput::default(),
            focus: if fixed { 1 } else { 0 },
            error: None,
        }
    }

    /// Take `key`: `None` to keep typing, `Some(true)` when the last row is
    /// entered, `Some(false)` when it is cancelled.
    fn key(&mut self, key: KeyEvent) -> Option<bool> {
        let first = usize::from(self.fixed);
        match key.code {
            KeyCode::Esc => return Some(false),
            KeyCode::Up | KeyCode::BackTab => self.focus = self.focus.saturating_sub(1).max(first),
            KeyCode::Down | KeyCode::Tab => self.focus = (self.focus + 1).min(2),
            KeyCode::Enter if self.focus == 2 => return Some(true),
            KeyCode::Enter => self.focus += 1,
            _ => {
                let line = match self.focus {
                    0 => &mut self.name,
                    1 => &mut self.password,
                    _ => &mut self.again,
                };
                line.key(key);
            }
        }
        self.error = None;
        None
    }
}

impl Form {
    fn new(draft: Draft, focus: usize) -> Self {
        let mut form = Self {
            draft,
            focus,
            input: None,
            error: None,
            panel: None,
            dirty: false,
            asking: false,
        };
        form.go(focus);
        form
    }

    /// The focused row, or `None` on the save row.
    fn row(&self) -> Option<Row> {
        self.draft.rows().get(self.focus).copied()
    }

    /// Focus row `focus`, the save row at most. A text row is then typed on,
    /// starting from the value it holds.
    fn go(&mut self, focus: usize) {
        let rows = self.draft.rows();
        self.focus = focus.min(rows.len());
        self.error = None;
        self.input = rows
            .get(self.focus)
            .filter(|row| row.input() == Input::Text)
            .map(|row| LineInput::new(self.draft.text(*row)));
    }

    /// Whether the focused text row holds something other than what it kept.
    fn edited(&self) -> bool {
        match (self.row(), &self.input) {
            (Some(row), Some(input)) => input.text() != self.draft.text(row),
            _ => false,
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

    fn help(&self, row: Row) -> String {
        let key = match (self, row) {
            (Self::Target(draft), Row::Target(field)) => return fields::help(field, draft.kind),
            (_, Row::BrandingText) => "configure.help.branding_text",
            (_, Row::BrandingLogo) => "configure.help.branding_logo",
            (_, Row::MeterEnabled) => "configure.help.meter_enabled",
            (_, Row::MeterDatabase) => "configure.help.meter_database",
            (_, Row::MeterRecords) => "configure.help.meter_records",
            (_, Row::Archive) => "configure.help.archive",
            _ => return String::new(),
        };
        t!(key).into_owned()
    }
}

impl Row {
    fn label(self) -> String {
        let key = match self {
            Self::Target(field) => return fields::label(field),
            Self::BrandingText => "configure.row.shown_as",
            Self::BrandingLogo => "configure.row.logo",
            Self::MeterEnabled => "configure.row.recording",
            Self::MeterDatabase => "configure.row.database",
            Self::MeterRecords => "configure.row.records_kept",
            Self::Archive => "configure.row.archive",
        };
        t!(key).into_owned()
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
