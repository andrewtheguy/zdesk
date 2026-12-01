//! An instance's `zdesk.toml` as the configure screens read and change it: the
//! text as read, kept to tell a file saved elsewhere since, and the same text as a
//! `toml_edit` document, which every change is made to so that the comments and
//! layout around it are kept.
//!
//! Nothing is written that the worker would refuse: a change is made to a copy,
//! the copy goes through the same strict check a worker starts with
//! ([`crate::worker::check`]), and only then can it replace the file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use rust_i18n::t;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, Value};

use super::diff;
use super::fields::{self, Field, Kind};
use crate::config::{Audience, ConfigFile, TargetConfig};
use crate::vault::{Key, MasterPassword, MasterSection};

/// The file, read and accepted.
pub(super) struct Document {
    pub path: PathBuf,
    /// The file's text as read: what a save compares the file with first.
    pub text: String,
    pub doc: DocumentMut,
    pub file: ConfigFile,
}

pub(super) enum Opened {
    Valid(Box<Document>),
    /// Why the file cannot be edited here, in the parse's words.
    Invalid(String),
}

/// Read `path`, accepting it only as a worker would.
pub(super) fn open(path: &Path) -> Opened {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            return Opened::Invalid(
                t!("configure.document.cannot_read_file", error = error).into_owned(),
            );
        }
    };
    if let Err(error) = crate::worker::check(&text) {
        return Opened::Invalid(format!("{error:#}"));
    }
    // Both read what the check above has already accepted.
    let parsed = ConfigFile::parse_with(&text, Audience::Worker)
        .and_then(|file| Ok((file, text.parse::<DocumentMut>()?)));
    match parsed {
        Ok((file, doc)) => Opened::Valid(Box::new(Document {
            path: path.to_owned(),
            text,
            doc,
            file,
        })),
        Err(error) => Opened::Invalid(format!("{error:#}")),
    }
}

/// A changed file that the worker accepts, and how it differs from the one read.
pub(super) struct Candidate {
    pub text: String,
    pub lines: Vec<diff::Line>,
}

pub(super) enum WriteError {
    /// The file was saved elsewhere after it was read; nothing was written.
    Changed,
    Failed(anyhow::Error),
}

impl Document {
    /// The file with `edit` made to it, if the worker accepts the result.
    pub(super) fn candidate(
        &self,
        edit: impl FnOnce(&mut DocumentMut) -> anyhow::Result<()>,
    ) -> anyhow::Result<Candidate> {
        let mut doc = self.doc.clone();
        edit(&mut doc)?;
        // Only a file of comments alone, as the template is: a file with tables
        // keeps its closing comments where they are.
        if self.doc.as_table().is_empty() {
            keep_comments_first(&mut doc);
        }
        let text = doc.to_string();
        anyhow::ensure!(
            text != self.text,
            "{}",
            t!("configure.document.nothing_to_save")
        );
        crate::worker::check(&text)?;
        Ok(Candidate {
            lines: diff::diff(&self.text, &text),
            text,
        })
    }

    /// Replace the file with `candidate`, unless it is no longer the file read.
    ///
    /// The file is read again just before it is replaced, which catches a save
    /// made elsewhere while the screens were open; an editor saving between that
    /// read and the replace is not locked out, and nothing here can lock it out.
    pub(super) fn write(&self, candidate: &Candidate) -> Result<(), WriteError> {
        let now = std::fs::read_to_string(&self.path)
            .with_context(|| t!("configure.document.cannot_read", path = self.path.display()))
            .map_err(WriteError::Failed)?;
        if now != self.text {
            return Err(WriteError::Changed);
        }
        crate::worker::manager::write_file(&self.path, &candidate.text).map_err(WriteError::Failed)
    }

    /// The targets naming password `name`, each with whether it names it as its
    /// VNC server's own password.
    pub(super) fn users(&self, name: &str) -> Vec<(&str, bool)> {
        let mut users = Vec::new();
        for target in &self.file.targets {
            if target.password_ref.as_deref() == Some(name) {
                users.push((target.name.as_str(), false));
            }
            if target.vnc_password_ref.as_deref() == Some(name) {
                users.push((target.name.as_str(), true));
            }
        }
        users
    }

    /// A string of `[section]` as written, or empty; the section may be written
    /// as an inline table.
    pub(super) fn section_str(&self, section: &str, key: &str) -> String {
        self.doc
            .get(section)
            .and_then(Item::as_table_like)
            .and_then(|table| table.get(key))
            .and_then(Item::as_value)
            .map(|value| match value {
                Value::String(text) => text.value().clone(),
                Value::Integer(number) => number.value().to_string(),
                other => other.to_string().trim().to_owned(),
            })
            .unwrap_or_default()
    }

    pub(super) fn meter_enabled(&self) -> bool {
        self.file.meter.as_ref().is_some_and(|meter| meter.enabled)
    }
}

/// One target as its form holds it: every row's value as written, defaults as
/// empty, and the passwords typed for it.
#[derive(Clone)]
pub(super) struct TargetDraft {
    /// Its place among `[[targets]]`, or `None` for one not yet written.
    pub index: Option<usize>,
    pub kind: Kind,
    pub name: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub domain: String,
    pub password: Option<String>,
    pub vnc_password: Option<String>,
    pub virtual_display: bool,
    pub size: String,
    pub egfx: bool,
    pub virtual_displays: u8,
    pub relay: Option<String>,
    /// Passwords typed for this save, by the `[passwords]` name each goes under:
    /// a new one, or a new value for one already there.
    pub secrets: BTreeMap<String, String>,
}

impl TargetDraft {
    pub(super) fn new(kind: Kind) -> Self {
        Self {
            index: None,
            kind,
            name: String::new(),
            host: String::new(),
            port: String::new(),
            username: String::new(),
            domain: String::new(),
            password: None,
            vnc_password: None,
            virtual_display: false,
            size: String::new(),
            egfx: true,
            virtual_displays: 1,
            relay: None,
            secrets: BTreeMap::new(),
        }
    }

    /// Target `index` of `document` as written.
    pub(super) fn read(document: &Document, index: usize) -> Option<Self> {
        let target: &TargetConfig = document.file.targets.get(index)?;
        let table = document
            .doc
            .get("targets")
            .and_then(Item::as_array_of_tables)?
            .get(index)?;
        let text = |key: &str| {
            table
                .get(key)
                .and_then(Item::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let port = table
            .get("port")
            .and_then(Item::as_integer)
            .filter(|port| *port != 0)
            .map_or_else(String::new, |port| port.to_string());
        Some(Self {
            index: Some(index),
            kind: Kind::of(target.protocol, target.subtype),
            name: text("name"),
            host: text("host"),
            port,
            username: text("username"),
            domain: text("domain"),
            password: target.password_ref.clone(),
            vnc_password: target.vnc_password_ref.clone(),
            virtual_display: target.virtual_display,
            size: text("size"),
            egfx: target.egfx(),
            virtual_displays: target.virtual_displays,
            relay: target.relay.clone(),
            secrets: BTreeMap::new(),
        })
    }

    pub(super) fn shows(&self, field: Field) -> bool {
        fields::shown(field, self.kind, self.virtual_display, self.relay.is_some())
    }

    /// Whether the session's pipeline allows a second display: an RDP host's two
    /// are passed only as its pipeline.
    pub(super) fn max_displays(&self) -> u8 {
        if self.kind == Kind::Rdp && !self.egfx {
            1
        } else {
            crate::config::MAX_VIRTUAL_DISPLAYS
        }
    }

    /// The target as the gateway would read it, for what the picker would offer.
    pub(super) fn preview(&self) -> Option<TargetConfig> {
        let mut table = Table::new();
        write_target(&mut table, self).ok()?;
        toml::from_str(&table.to_string()).ok()
    }

    /// The passwords the save writes: each one typed for it, new or a new value
    /// for one already in the file, that a row its kind shows still names.
    pub(super) fn secrets_to_write(&self) -> BTreeMap<String, String> {
        self.secrets
            .iter()
            .filter(|(name, _)| {
                self.password.as_ref() == Some(*name)
                    || (self.shows(Field::VncPassword) && self.vnc_password.as_ref() == Some(*name))
            })
            .map(|(name, secret)| (name.clone(), secret.clone()))
            .collect()
    }
}

/// A file of comments alone, as a new instance's template is, keeps them as the
/// document's trailing text, which is written after every table; the first
/// table written into it takes them in front of it instead, so the file still
/// opens with them.
fn keep_comments_first(doc: &mut DocumentMut) {
    let trailing = doc.trailing().as_str().unwrap_or_default().to_owned();
    if trailing.trim().is_empty() {
        return;
    }
    let Some((_, first)) = doc.as_table_mut().iter_mut().next() else {
        return;
    };
    let decor = match first {
        Item::Table(table) => table.decor_mut(),
        Item::ArrayOfTables(tables) => match tables.get_mut(0) {
            Some(table) => table.decor_mut(),
            None => return,
        },
        _ => return,
    };
    let prefix = decor
        .prefix()
        .and_then(|prefix| prefix.as_str())
        .unwrap_or_default();
    let mut joined = trailing.trim_end().to_owned();
    joined.push_str("\n\n");
    joined.push_str(prefix.trim_start_matches('\n'));
    decor.set_prefix(joined);
    doc.set_trailing("");
}

fn targets_mut(doc: &mut DocumentMut) -> anyhow::Result<&mut ArrayOfTables> {
    // `targets = []` is no targets yet, and the first is written as [[targets]].
    if doc
        .get("targets")
        .and_then(Item::as_array)
        .is_some_and(|array| array.is_empty())
    {
        doc.remove("targets");
    }
    doc.entry("targets")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .with_context(|| t!("configure.document.targets_not_tables"))
}

fn section_mut<'a>(doc: &'a mut DocumentMut, name: &str) -> anyhow::Result<&'a mut Table> {
    // An inline table is written out as a table of its own once it is edited.
    if let Some(Item::Value(Value::InlineTable(inline))) = doc.get(name) {
        let table = inline.clone().into_table();
        doc.insert(name, Item::Table(table));
    }
    doc.entry(name)
        .or_insert(Item::Table(Table::new()))
        .as_table_mut()
        .with_context(|| t!("configure.document.section_not_table", name = name))
}

/// Set `key` to `value`, or remove it for `None`. A value already as wanted is
/// left alone, comment and all; a changed one keeps the old one's comment.
fn put(table: &mut Table, key: &str, value: Option<Value>) {
    let Some(mut value) = value else {
        table.remove(key);
        return;
    };
    if let Some(old) = table.get(key).and_then(Item::as_value) {
        if same(old, &value) {
            return;
        }
        *value.decor_mut() = old.decor().clone();
    }
    table.insert(key, Item::Value(value));
}

fn same(old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
        (Value::Boolean(a), Value::Boolean(b)) => a.value() == b.value(),
        _ => false,
    }
}

/// `value` unless it is the default, which is left out; a default the file
/// already writes out is kept, comment and all.
fn unless_default(table: &Table, key: &str, value: Value, default: bool) -> Option<Value> {
    let written = table
        .get(key)
        .and_then(Item::as_value)
        .is_some_and(|old| same(old, &value));
    (!default || written).then_some(value)
}

fn text(value: &str) -> Option<Value> {
    (!value.is_empty()).then(|| Value::from(value))
}

/// Write `draft`'s keys into `table`: the ones its kind takes, defaults left out,
/// and every key the kind would refuse removed. `relay` is the file's: kept as
/// written on the one kind that takes it.
fn write_target(table: &mut Table, draft: &TargetDraft) -> anyhow::Result<()> {
    let kind = draft.kind;
    let shows = |field| draft.shows(field);
    // Each value as the form holds it: what is typed is trimmed as it is kept,
    // and one left alone is written back as the file had it.
    put(table, "name", Some(Value::from(draft.name.as_str())));
    put(table, "protocol", Some(Value::from(kind.protocol().name())));
    put(
        table,
        "subtype",
        kind.subtype().map(|subtype| Value::from(subtype.name())),
    );
    put(table, "host", Some(Value::from(draft.host.as_str())));
    let port = match draft.port.trim() {
        // Blank is the default, and so is a `port = 0` the file writes out.
        "" => unless_default(table, "port", Value::from(0), true),
        port => {
            let port: u16 = port
                .parse()
                .with_context(|| t!("configure.document.not_a_port", port = format!("{port:?}")))?;
            unless_default(
                table,
                "port",
                Value::from(i64::from(port)),
                port == kind.default_port(),
            )
        }
    };
    put(table, "port", port);
    put(table, "username", text(&draft.username));
    put(
        table,
        "password_ref",
        draft.password.as_deref().and_then(text),
    );
    put(
        table,
        "vnc_password_ref",
        draft
            .vnc_password
            .as_deref()
            .filter(|_| shows(Field::VncPassword))
            .and_then(text),
    );
    put(
        table,
        "domain",
        shows(Field::Domain)
            .then_some(draft.domain.as_str())
            .and_then(text),
    );
    put(
        table,
        "size",
        shows(Field::Size)
            .then_some(draft.size.as_str())
            .and_then(text),
    );
    put(
        table,
        "virtual_display",
        shows(Field::VirtualDisplay)
            .then(|| {
                unless_default(
                    table,
                    "virtual_display",
                    Value::from(draft.virtual_display),
                    !draft.virtual_display,
                )
            })
            .flatten(),
    );
    put(
        table,
        "egfx",
        shows(Field::Egfx)
            .then(|| unless_default(table, "egfx", Value::from(draft.egfx), draft.egfx))
            .flatten(),
    );
    put(
        table,
        "virtual_displays",
        shows(Field::VirtualDisplays)
            .then(|| {
                unless_default(
                    table,
                    "virtual_displays",
                    Value::from(i64::from(draft.virtual_displays)),
                    draft.virtual_displays == 1,
                )
            })
            .flatten(),
    );
    if kind != Kind::ArdHighPerformance {
        table.remove("relay");
    }
    Ok(())
}

/// Write `draft` over its own target, or as a new last one, with the passwords
/// typed for it encrypted under `master`.
pub(super) fn save_target(
    doc: &mut DocumentMut,
    document: &Document,
    draft: &TargetDraft,
    master: Option<&MasterPassword>,
) -> anyhow::Result<()> {
    let targets = targets_mut(doc)?;
    match draft.index {
        Some(index) => write_target(
            targets
                .get_mut(index)
                .with_context(|| t!("configure.document.target_gone_reload"))?,
            draft,
        )?,
        None => {
            let mut table = Table::new();
            write_target(&mut table, draft)?;
            targets.push(table);
        }
    }
    let secrets = draft.secrets_to_write();
    if !secrets.is_empty() {
        let master = master.with_context(|| t!("configure.document.no_master"))?;
        put_secrets(doc, document, &secrets, master)?;
    }
    Ok(())
}

/// Encrypt each of `secrets` into `[passwords]` under the key the file's
/// `[master]` gives, creating `[master]` for the first password.
pub(super) fn put_secrets(
    doc: &mut DocumentMut,
    document: &Document,
    secrets: &BTreeMap<String, String>,
    master: &MasterPassword,
) -> anyhow::Result<()> {
    let key = match &document.file.master {
        Some(section) => key_of(master, section, &document.path)?,
        None => {
            let (section, key) = Key::create(master)?;
            let mut table = Table::new();
            table.insert("salt", toml_edit::value(section.salt));
            table.insert("check", toml_edit::value(section.check));
            doc.insert("master", Item::Table(table));
            key
        }
    };
    let passwords = section_mut(doc, "passwords")?;
    for (name, secret) in secrets {
        crate::vault::valid_name(name)?;
        anyhow::ensure!(!secret.is_empty(), "{}", t!("configure.password.empty"));
        put(passwords, name, Some(Value::from(key.encrypt(secret)?)));
    }
    Ok(())
}

fn key_of(master: &MasterPassword, section: &MasterSection, path: &Path) -> anyhow::Result<Key> {
    Key::derive(master, section).with_context(|| crate::worker::manager::foreign_master(path))
}

/// The `[passwords]` names still named by some target in `doc`.
fn named(doc: &DocumentMut) -> Vec<String> {
    doc.get("targets")
        .and_then(Item::as_array_of_tables)
        .into_iter()
        .flat_map(ArrayOfTables::iter)
        .flat_map(|table| ["password_ref", "vnc_password_ref"].map(|key| table.get(key)))
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Remove target `index`, and the passwords it named that no other target names.
pub(super) fn delete_target(doc: &mut DocumentMut, index: usize) -> anyhow::Result<Vec<String>> {
    let targets = targets_mut(doc)?;
    anyhow::ensure!(
        index < targets.len(),
        "{}",
        t!("configure.document.target_gone")
    );
    let removed = targets.remove(index);
    if targets.is_empty() {
        doc.remove("targets");
    }
    let still = named(doc);
    let mut dropped = Vec::new();
    for key in ["password_ref", "vnc_password_ref"] {
        let Some(name) = removed.get(key).and_then(Item::as_str) else {
            continue;
        };
        if still.iter().any(|kept| kept == name) || dropped.iter().any(|gone| gone == name) {
            continue;
        }
        if let Some(passwords) = doc.get_mut("passwords").and_then(Item::as_table_like_mut) {
            passwords.remove(name);
            dropped.push(name.to_owned());
        }
    }
    Ok(dropped)
}

/// Swap target `index` with the one above it, or below. The tables keep their
/// places in the file and trade them, so whatever sits between or after stays.
pub(super) fn move_target(doc: &mut DocumentMut, index: usize, up: bool) -> anyhow::Result<bool> {
    let targets = targets_mut(doc)?;
    let Some(other) = (if up {
        index.checked_sub(1)
    } else {
        Some(index + 1).filter(|other| *other < targets.len())
    }) else {
        return Ok(false);
    };
    let mut this = targets
        .get(index)
        .with_context(|| t!("configure.document.target_gone"))?
        .clone();
    let mut that = targets
        .get(other)
        .with_context(|| t!("configure.document.target_gone"))?
        .clone();
    let (here, there) = (this.position(), that.position());
    this.set_position(there);
    that.set_position(here);
    targets.replace(index, that);
    targets.replace(other, this);
    Ok(true)
}

pub(super) fn save_branding(doc: &mut DocumentMut, name: &str, logo: &str) -> anyhow::Result<()> {
    let table = section_mut(doc, "branding")?;
    put(table, "text", text(name));
    put(table, "logo", text(logo));
    if table.is_empty() {
        doc.remove("branding");
    }
    Ok(())
}

/// `[meter]` as its form says. Off, with nothing else set, is no table at all,
/// which records nothing just the same.
pub(super) fn save_meter(
    doc: &mut DocumentMut,
    enabled: bool,
    database: &str,
    records: &str,
) -> anyhow::Result<()> {
    let records = match records.trim() {
        "" => None,
        records => Some(records.parse::<i64>().with_context(|| {
            t!(
                "configure.document.not_records",
                records = format!("{records:?}")
            )
        })?),
    };
    if !enabled && database.trim().is_empty() && records.is_none() {
        doc.remove("meter");
        return Ok(());
    }
    let table = section_mut(doc, "meter")?;
    put(table, "enabled", Some(Value::from(enabled)));
    put(table, "database", text(database));
    put(table, "max_records", records.map(Value::from));
    Ok(())
}

pub(super) fn save_archive(doc: &mut DocumentMut, archive: &str) -> anyhow::Result<()> {
    if archive.trim().is_empty() {
        doc.remove("hevc_wasm");
        return Ok(());
    }
    put(section_mut(doc, "hevc_wasm")?, "archive", text(archive));
    Ok(())
}

/// Rename `[passwords].from` to `to`, and every target naming it with it.
pub(super) fn rename_password(doc: &mut DocumentMut, from: &str, to: &str) -> anyhow::Result<()> {
    crate::vault::valid_name(to)?;
    let passwords = section_mut(doc, "passwords")?;
    anyhow::ensure!(
        !passwords.contains_key(to),
        "{}",
        t!("configure.document.passwords_has", name = to)
    );
    anyhow::ensure!(
        passwords.contains_key(from),
        "{}",
        t!("configure.document.passwords_lacks", name = from)
    );
    // Rebuilt in order, so the renamed entry keeps its place, and with each
    // key as written, so the comments above them stay.
    let entries: Vec<_> = passwords
        .iter()
        .filter_map(|(key, _)| passwords.get_key_value(key))
        .map(|(key, item)| (key.clone(), item.clone()))
        .collect();
    passwords.clear();
    for (key, item) in entries {
        let key = if key.get() == from {
            toml_edit::Key::new(to).with_leaf_decor(key.leaf_decor().clone())
        } else {
            key
        };
        passwords.insert_formatted(&key, item);
    }
    if let Some(targets) = doc
        .get_mut("targets")
        .and_then(Item::as_array_of_tables_mut)
    {
        for table in targets.iter_mut() {
            for key in ["password_ref", "vnc_password_ref"] {
                if table.get(key).and_then(Item::as_str) == Some(from) {
                    put(table, key, Some(Value::from(to)));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn delete_password(doc: &mut DocumentMut, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        !named(doc).iter().any(|named| named == name),
        "{}",
        t!("configure.document.still_named", name = name)
    );
    let passwords = section_mut(doc, "passwords")?;
    passwords.remove(name);
    if passwords.is_empty() {
        doc.remove("passwords");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
# my machines
[branding]
text = \"Home\" # shown on the login

# the office
[[targets]]
name = \"office\"
protocol = \"rdp\"
host = \"192.168.1.20\" # by address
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
host = \"192.168.1.40\"
vnc_password_ref = \"pi\"
";

    fn document() -> (tempfile::TempDir, Document) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("zdesk.toml");
        std::fs::write(&path, crate::config::vaulted(FILE)).unwrap();
        let Opened::Valid(document) = open(&path) else {
            panic!("the fixture is refused");
        };
        (temp, *document)
    }

    #[test]
    fn a_save_changes_only_its_keys_and_keeps_every_comment() {
        let (_temp, document) = document();
        let mut draft = TargetDraft::read(&document, 0).unwrap();
        draft.host = "office.lan".to_owned();
        draft.domain = "CORP".to_owned();
        draft.port = "3389".to_owned();
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, None))
            .unwrap();
        assert!(
            candidate
                .text
                .contains("host = \"office.lan\" # by address")
        );
        assert!(
            candidate
                .text
                .contains("# my machines\n[branding]\ntext = \"Home\" # shown")
        );
        assert!(candidate.text.contains("# the office\n[[targets]]"));
        assert!(candidate.text.contains("domain = \"CORP\""));
        assert!(
            !candidate.text.contains("port"),
            "a default port is not written"
        );
        let changed: Vec<_> = candidate
            .lines
            .iter()
            .filter(|line| line.change != diff::Change::Same)
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(
            changed,
            [
                "host = \"192.168.1.20\" # by address",
                "host = \"office.lan\" # by address",
                "domain = \"CORP\""
            ]
        );
    }

    #[test]
    fn a_kind_changed_drops_the_keys_the_new_one_refuses() {
        let (_temp, document) = document();
        let mut draft = TargetDraft::read(&document, 2).unwrap();
        draft.kind = Kind::Rdp;
        draft.username = "andrew".to_owned();
        draft.password = Some("shared".to_owned());
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, None))
            .unwrap();
        let pi = candidate.text.split("name = \"pi\"").nth(1).unwrap();
        assert!(pi.contains("protocol = \"rdp\""));
        assert!(!pi.contains("vnc_password_ref"), "{pi}");
    }

    #[test]
    fn a_refused_change_writes_nothing() {
        let (_temp, document) = document();
        let mut draft = TargetDraft::read(&document, 1).unwrap();
        draft.name = "office".to_owned();
        let error = document
            .candidate(|doc| save_target(doc, &document, &draft, None))
            .err()
            .unwrap();
        assert!(format!("{error:#}").contains("duplicate"), "{error:#}");
        assert_eq!(
            std::fs::read_to_string(&document.path).unwrap(),
            document.text
        );
    }

    #[test]
    fn a_file_saved_elsewhere_since_it_was_read_is_left_alone() {
        let (_temp, document) = document();
        let candidate = document
            .candidate(|doc| save_branding(doc, "Work", ""))
            .unwrap();
        std::fs::write(&document.path, format!("{}\n# by hand\n", document.text)).unwrap();
        assert!(matches!(
            document.write(&candidate),
            Err(WriteError::Changed)
        ));
        assert!(
            std::fs::read_to_string(&document.path)
                .unwrap()
                .ends_with("# by hand\n")
        );
    }

    #[test]
    fn a_deleted_target_takes_only_the_passwords_nobody_else_names() {
        let (_temp, document) = document();
        let candidate = document
            .candidate(|doc| {
                assert!(delete_target(doc, 0)?.is_empty(), "shared is still named");
                assert_eq!(delete_target(doc, 1)?, ["pi"]);
                Ok(())
            })
            .unwrap();
        assert!(candidate.text.contains("shared = "));
        assert!(!candidate.text.contains("pi = "));
    }

    #[test]
    fn a_target_moved_trades_places_with_its_neighbour() {
        let (_temp, document) = document();
        let candidate = document
            .candidate(|doc| move_target(doc, 1, true).map(|_| ()))
            .unwrap();
        let mac = candidate.text.find("name = \"mac\"").unwrap();
        let office = candidate.text.find("name = \"office\"").unwrap();
        let pi = candidate.text.find("name = \"pi\"").unwrap();
        assert!(mac < office && office < pi, "{}", candidate.text);
        assert!(
            candidate
                .text
                .contains("# the office\n[[targets]]\nname = \"office\"")
        );
    }

    #[test]
    fn a_password_renamed_is_renamed_for_every_target_naming_it() {
        let (_temp, document) = document();
        let candidate = document
            .candidate(|doc| rename_password(doc, "shared", "account"))
            .unwrap();
        assert_eq!(
            candidate.text.matches("password_ref = \"account\"").count(),
            2
        );
        assert!(candidate.text.contains("account = "));
        assert!(!candidate.text.contains("shared"));
        assert!(
            document
                .candidate(|doc| delete_password(doc, "shared"))
                .is_err(),
            "a named password is not deleted"
        );
    }

    fn open_text(text: &str) -> (tempfile::TempDir, Document) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("zdesk.toml");
        std::fs::write(&path, text).unwrap();
        let Opened::Valid(document) = open(&path) else {
            panic!("refused: {text}");
        };
        (temp, *document)
    }

    /// Comments closing a file stay at its end through an edit elsewhere, and a
    /// value nobody edited is written back as the file had it.
    #[test]
    fn an_edit_leaves_the_rest_of_the_file_as_written() {
        let text = crate::config::vaulted(&FILE.replace("name = \"pi\"", "name = \"pi \""))
            + "\n# the end\n";
        let (_temp, document) = open_text(&text);
        let mut draft = TargetDraft::read(&document, 2).unwrap();
        draft.host = "pi.lan".to_owned();
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, None))
            .unwrap();
        assert!(
            candidate.text.contains("name = \"pi \""),
            "{}",
            candidate.text
        );
        assert!(
            candidate.text.trim_end().ends_with("# the end"),
            "{}",
            candidate.text
        );
        assert!(candidate.text.starts_with("# my machines\n"));
    }

    /// Sections written inline are read, and edited as tables; an empty
    /// `targets = []` takes a first target, and an inline `[passwords]` loses the
    /// one a deleted target alone named.
    #[test]
    fn inline_sections_are_read_and_edited() {
        let (_temp, document) = open_text("branding = { text = \"Home\" }\ntargets = []\n");
        assert_eq!(document.section_str("branding", "text"), "Home");
        let candidate = document
            .candidate(|doc| save_branding(doc, "Work", ""))
            .unwrap();
        assert!(
            candidate.text.contains("[branding]\ntext = \"Work\""),
            "{}",
            candidate.text
        );
        let mut draft = TargetDraft::new(Kind::Vnc);
        draft.name = "v".to_owned();
        draft.host = "h".to_owned();
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, None))
            .unwrap();
        assert!(
            candidate.text.contains("[[targets]]\nname = \"v\""),
            "{}",
            candidate.text
        );

        let (_temp, document) = open_text(
            "passwords = { v = \"\" }\n[[targets]]\nname = \"v\"\nprotocol = \"vnc\"\nhost = \"h\"\nvnc_password_ref = \"v\"\n",
        );
        let candidate = document
            .candidate(|doc| delete_target(doc, 0).map(|dropped| assert_eq!(dropped, ["v"])))
            .unwrap();
        assert!(!candidate.text.contains("v = "), "{}", candidate.text);
    }

    /// A rename keeps the comments written above every entry, its own included.
    #[test]
    fn a_rename_keeps_the_comments_in_passwords() {
        let text =
            crate::config::vaulted(FILE).replacen("[passwords]\n", "[passwords]\n# first\n", 1);
        let text = text.replacen("\npi = ", "\n# the pi\npi = ", 1);
        let (_temp, document) = open_text(&text);
        let candidate = document
            .candidate(|doc| rename_password(doc, "shared", "account"))
            .unwrap();
        assert!(
            candidate.text.contains("# the pi\npi = "),
            "{}",
            candidate.text
        );
        assert!(candidate.text.contains("# first\n"), "{}", candidate.text);
    }

    /// A password typed for a row the kind no longer shows is not written.
    #[test]
    fn a_password_for_a_hidden_row_is_not_written() {
        let (_temp, document) = open_text("# nothing yet\n");
        let master = MasterPassword::new("correct horse battery staple".to_owned()).unwrap();
        let mut draft = TargetDraft::new(Kind::Vnc);
        draft.name = "box".to_owned();
        draft.host = "box.lan".to_owned();
        draft.username = "me".to_owned();
        draft.password = Some("box".to_owned());
        draft.vnc_password = Some("box-vnc".to_owned());
        draft.secrets.insert("box".to_owned(), "one".to_owned());
        draft.secrets.insert("box-vnc".to_owned(), "two".to_owned());
        draft.kind = Kind::Rdp;
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, Some(&master)))
            .unwrap();
        assert!(candidate.text.contains("box = "), "{}", candidate.text);
        assert!(!candidate.text.contains("box-vnc"), "{}", candidate.text);
    }

    /// `text` with a real vault: each of `names` encrypted under `master`, with
    /// a comment after it.
    fn with_vault(text: &str, master: &MasterPassword, names: &[&str]) -> String {
        let (section, key) = Key::create(master).unwrap();
        let mut out = format!(
            "{text}\n[master]\nsalt = \"{}\"\ncheck = \"{}\"\n\n[passwords]\n",
            section.salt, section.check
        );
        for name in names {
            let value = key.encrypt("old").unwrap();
            out.push_str(&format!("{name} = \"{value}\" # {name}'s\n"));
        }
        out
    }

    /// A new value typed for a shared VNC password is not saved once the target
    /// is moved to a kind that has no such row, so the other target keeps it.
    #[test]
    fn a_shared_password_left_on_a_hidden_row_is_not_changed() {
        let master = MasterPassword::new("correct horse battery staple".to_owned()).unwrap();
        let file = "\
[[targets]]
name = \"a\"
protocol = \"vnc\"
host = \"a.lan\"
vnc_password_ref = \"shared\"

[[targets]]
name = \"b\"
protocol = \"vnc\"
host = \"b.lan\"
vnc_password_ref = \"shared\"
";
        let text = with_vault(file, &master, &["login", "shared"]);
        let (_temp, document) = open_text(&text);
        let shared = text
            .lines()
            .find(|line| line.starts_with("shared ="))
            .unwrap();
        let mut draft = TargetDraft::read(&document, 0).unwrap();
        draft.secrets.insert("shared".to_owned(), "new".to_owned());
        draft.kind = Kind::Rdp;
        draft.username = "me".to_owned();
        draft.password = Some("login".to_owned());
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, Some(&master)))
            .unwrap();
        assert!(candidate.text.contains(shared), "{}", candidate.text);
    }

    /// A rotated password keeps the comment after it, and a default port the
    /// file writes out stays, comment and all, through an edit of the host.
    #[test]
    fn a_save_keeps_a_written_default_and_a_rotated_passwords_comment() {
        let master = MasterPassword::new("correct horse battery staple".to_owned()).unwrap();
        let file = "\
[[targets]]
name = \"pi\"
protocol = \"vnc\"
host = \"pi.lan\"
port = 5900 # said outright
vnc_password_ref = \"pi\"
";
        let (_temp, document) = open_text(&with_vault(file, &master, &["pi"]));
        let mut draft = TargetDraft::read(&document, 0).unwrap();
        draft.host = "pi.home".to_owned();
        draft.secrets.insert("pi".to_owned(), "new".to_owned());
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, Some(&master)))
            .unwrap();
        assert!(
            candidate.text.contains("port = 5900 # said outright"),
            "{}",
            candidate.text
        );
        let pi = candidate
            .text
            .lines()
            .find(|line| line.starts_with("pi ="))
            .unwrap();
        assert!(pi.ends_with("\" # pi's"), "{pi}");
    }

    /// A `port = 0` the file writes out is the default said outright, and stays
    /// through an edit of the host.
    #[test]
    fn a_written_port_zero_stays() {
        let (_temp, document) = open_text(&crate::config::vaulted(&FILE.replace(
            "host = \"192.168.1.40\"\n",
            "host = \"192.168.1.40\"\nport = 0 # the default\n",
        )));
        let mut draft = TargetDraft::read(&document, 2).unwrap();
        draft.host = "pi.lan".to_owned();
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, None))
            .unwrap();
        assert!(
            candidate.text.contains("port = 0 # the default"),
            "{}",
            candidate.text
        );
    }

    /// A count written with digit separators reads as its number, so the meter
    /// saves without it being touched.
    #[test]
    fn a_meter_count_with_separators_saves() {
        let (_temp, document) = open_text("[meter]\nenabled = true\nmax_records = 10_080\n");
        let records = document.section_str("meter", "max_records");
        assert_eq!(records, "10080");
        let candidate = document
            .candidate(|doc| save_meter(doc, false, "", &records))
            .unwrap();
        assert!(
            candidate.text.contains("enabled = false"),
            "{}",
            candidate.text
        );
        assert!(
            candidate.text.contains("max_records = 10_080"),
            "{}",
            candidate.text
        );
    }

    /// A password set from the form is encrypted under the master password, in
    /// the same save as the target naming it, and a file with no `[master]`
    /// gets one.
    #[test]
    fn a_new_password_is_written_encrypted_with_its_target() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("zdesk.toml");
        std::fs::write(&path, "# nothing yet\n").unwrap();
        let Opened::Valid(document) = open(&path) else {
            panic!("an empty config is refused");
        };
        let master = MasterPassword::new("correct horse battery staple".to_owned()).unwrap();
        let mut draft = TargetDraft::new(Kind::Rdp);
        draft.name = "office".to_owned();
        draft.host = "office.lan".to_owned();
        draft.username = "andrew".to_owned();
        draft.password = Some("office".to_owned());
        draft
            .secrets
            .insert("office".to_owned(), "hunter2".to_owned());
        draft
            .secrets
            .insert("stale".to_owned(), "unused".to_owned());
        let candidate = document
            .candidate(|doc| save_target(doc, &document, &draft, Some(&master)))
            .unwrap();
        assert!(!candidate.text.contains("hunter2"));
        assert!(
            !candidate.text.contains("stale"),
            "a password no longer named is not written"
        );
        let file = ConfigFile::parse_with(&candidate.text, Audience::Worker).unwrap();
        let key = Key::derive(&master, file.master.as_ref().unwrap()).unwrap();
        assert_eq!(
            key.decrypt("office", &file.passwords["office"]).unwrap(),
            "hunter2"
        );
    }
}
