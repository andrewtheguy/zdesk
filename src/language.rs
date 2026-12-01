//! The languages zDesk speaks, and the string tables they are kept in.
//!
//! The tables are `locales/*.toml`, embedded at compile time by `rust-i18n`: each
//! key holds its English, Simplified and Traditional Chinese side by side, so a
//! missing translation shows in the file itself and in the test below. Where each
//! surface takes its language from is in docs/architecture.md ("Languages").

use std::fmt;

/// One of the three languages, spelled in config files and on the wire as its
/// BCP 47 tag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "zh-TW")]
    ZhTw,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::En, Self::ZhCn, Self::ZhTw];

    /// The tag: the config value, the table's locale and the page's `lang`.
    pub fn id(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
        }
    }

    /// The language's name in itself, as a chooser lists it.
    pub fn label(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }

    /// Make this the language `t!` speaks without a `locale =`, for the whole
    /// process: the TUI's, or the command line's help.
    pub fn activate(self) {
        rust_i18n::set_locale(self.id());
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

impl clap::ValueEnum for Language {
    fn value_variants<'a>() -> &'a [Self] {
        &Self::ALL
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(clap::builder::PossibleValue::new(self.id()))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Every `%{name}` in a text.
    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.match_indices("%{")
            .filter_map(|(at, _)| {
                let rest = &text[at + 2..];
                rest.find('}').map(|end| &rest[..end])
            })
            .collect()
    }

    /// Every key in every table holds all three languages, and each says the same
    /// placeholders as the English: a translation that drops `%{name}` would print
    /// without it, and one that misspells it would print it raw.
    #[test]
    fn every_key_is_in_every_language() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        let mut files = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "toml") {
                continue;
            }
            files += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            let table: toml::Table =
                toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(
                table.get("_version").and_then(toml::Value::as_integer),
                Some(2),
                "{} needs `_version = 2`",
                path.display()
            );
            for (key, value) in &table {
                if key == "_version" {
                    continue;
                }
                let texts = value
                    .as_table()
                    .unwrap_or_else(|| panic!("{}: {key} is not a table", path.display()));
                let ids: BTreeSet<&str> = texts.keys().map(String::as_str).collect();
                let want: BTreeSet<&str> = Language::ALL.iter().map(|l| l.id()).collect();
                assert_eq!(ids, want, "{}: {key}", path.display());
                let english = placeholders(texts["en"].as_str().unwrap());
                for language in Language::ALL {
                    let text = texts[language.id()]
                        .as_str()
                        .unwrap_or_else(|| panic!("{}: {key}.{language}", path.display()));
                    assert_eq!(
                        placeholders(text),
                        english,
                        "{}: {key}.{language} placeholders",
                        path.display()
                    );
                }
            }
        }
        assert!(files > 0, "no tables in {}", dir.display());
    }

    #[test]
    fn a_tag_names_its_language() {
        for language in Language::ALL {
            assert_eq!(Language::from_id(language.id()), Some(language));
        }
        assert_eq!(Language::from_id("zh"), None);
        let parsed: Language = toml::from_str::<toml::Table>("l = \"zh-TW\"").unwrap()["l"]
            .clone()
            .try_into()
            .unwrap();
        assert_eq!(parsed, Language::ZhTw);
    }
}
