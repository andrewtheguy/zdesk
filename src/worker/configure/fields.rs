//! What the configure screens ask for: the kinds of target, the rows each kind
//! shows, and every key of the sections an instance's `zdesk.toml` may hold.
//!
//! One table, so that a key renamed or added in [`crate::config`] is changed here
//! once, and the test at the bottom fails until it is: every key the parse reads
//! is a row, or is named as one the screens leave to the file.

use crate::config::{Protocol, Subtype};

/// What a target is, as a person names it: a protocol and the subtype that says
/// which server is at the far end, chosen as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Rdp,
    Ard,
    ArdHighPerformance,
    Wlshare,
    Vnc,
}

impl Kind {
    /// Every kind this build can write, in the order the project ranks the servers:
    /// Windows, the Mac's two modes, wlshare, then any VNC server.
    pub(super) fn all() -> Vec<Self> {
        let mut kinds = vec![Self::Rdp, Self::Ard, Self::ArdHighPerformance];
        // A build without wlshare refuses the subtype, so it is not offered.
        #[cfg(feature = "wlshare")]
        kinds.push(Self::Wlshare);
        kinds.push(Self::Vnc);
        kinds
    }

    pub(super) fn of(protocol: Protocol, subtype: Option<Subtype>) -> Self {
        match (protocol, subtype) {
            (Protocol::Rdp, _) => Self::Rdp,
            (Protocol::Vnc, Some(Subtype::Ard)) => Self::Ard,
            (Protocol::Vnc, Some(Subtype::ArdHighPerformance)) => Self::ArdHighPerformance,
            (Protocol::Vnc, Some(Subtype::Wlshare)) => Self::Wlshare,
            (Protocol::Vnc, None) => Self::Vnc,
        }
    }

    pub(super) fn protocol(self) -> Protocol {
        match self {
            Self::Rdp => Protocol::Rdp,
            _ => Protocol::Vnc,
        }
    }

    pub(super) fn subtype(self) -> Option<Subtype> {
        match self {
            Self::Rdp | Self::Vnc => None,
            Self::Ard => Some(Subtype::Ard),
            Self::ArdHighPerformance => Some(Subtype::ArdHighPerformance),
            Self::Wlshare => Some(Subtype::Wlshare),
        }
    }

    /// The name the target list shows.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Rdp => "Windows Remote Desktop",
            Self::Ard => "Mac Screen Sharing · Standard",
            Self::ArdHighPerformance => "Mac Screen Sharing · High Perf.",
            Self::Wlshare => "wlshare",
            Self::Vnc => "VNC server",
        }
    }

    /// The name the list of kinds offers it under.
    pub(super) fn choice(self) -> &'static str {
        match self {
            Self::Vnc => "Another VNC server",
            other => other.label(),
        }
    }

    /// What the file says for it, beside its name in the list of kinds.
    pub(super) fn written(self) -> String {
        match self.subtype() {
            None => self.protocol().name().to_owned(),
            Some(subtype) => format!("{} · {}", self.protocol().name(), subtype.name()),
        }
    }

    /// The form's second row: the kind, and its keys as the file writes them.
    pub(super) fn heading(self) -> String {
        let mut keys = format!("protocol = {:?}", self.protocol().name());
        if let Some(subtype) = self.subtype() {
            keys.push_str(&format!(", subtype = {:?}", subtype.name()));
        }
        let name = match self {
            Self::ArdHighPerformance => "High Performance",
            Self::Vnc => "Another VNC server",
            other => other.label(),
        };
        format!("{name} · {keys}")
    }

    /// One or two sentences for the panel under the list of kinds.
    pub(super) fn about(self) -> &'static str {
        match self {
            Self::Rdp => {
                "Windows' own Remote Desktop, over RDP with NLA. Takes an account, its password \
                 and, if it has one, a domain. Can lay out two displays."
            }
            Self::Ard => {
                "macOS Screen Sharing in Standard mode: the Mac's own displays, signed in with a \
                 macOS account. Full or Adaptive picture, chosen in the browser."
            }
            Self::ArdHighPerformance => {
                "macOS Screen Sharing in High Performance mode: a virtual display that follows \
                 the window or keeps a set size, with the Mac's HEVC or H.264 picture and its \
                 sound. Can lay out two displays."
            }
            Self::Wlshare => {
                "wlshare, our wlroots VNC server, with its extensions: H.264 video or tiles, \
                 sound, camera, microphone and virtual displays."
            }
            Self::Vnc => {
                "Any other VNC server, read through the RFB baseline: shown at its own size, \
                 without sound."
            }
        }
    }

    pub(super) fn default_port(self) -> u16 {
        match self.protocol() {
            Protocol::Rdp => 3389,
            Protocol::Vnc => 5900,
        }
    }
}

/// One row of a target's form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Kind,
    Name,
    Host,
    Port,
    Username,
    Domain,
    Password,
    VncPassword,
    VirtualDisplay,
    Size,
    Egfx,
    VirtualDisplays,
    Relay,
}

/// A row, the keys of `[[targets]]` it writes, and its label.
pub(super) struct Spec {
    pub field: Field,
    #[cfg_attr(not(test), expect(dead_code, reason = "the key test reads them"))]
    pub keys: &'static [&'static str],
    pub label: &'static str,
}

/// Every row of a target's form, in the order the form shows them. The order is
/// also the order a new target's keys are written in.
pub(super) const TARGET_FIELDS: &[Spec] = &[
    Spec {
        field: Field::Kind,
        keys: &["protocol", "subtype"],
        label: "kind",
    },
    Spec {
        field: Field::Name,
        keys: &["name"],
        label: "name",
    },
    Spec {
        field: Field::Host,
        keys: &["host"],
        label: "host",
    },
    Spec {
        field: Field::Port,
        keys: &["port"],
        label: "port",
    },
    Spec {
        field: Field::Username,
        keys: &["username"],
        label: "username",
    },
    Spec {
        field: Field::Domain,
        keys: &["domain"],
        label: "domain",
    },
    Spec {
        field: Field::Password,
        keys: &["password_ref"],
        label: "password ref",
    },
    Spec {
        field: Field::VncPassword,
        keys: &["vnc_password_ref"],
        label: "vnc password ref",
    },
    Spec {
        field: Field::VirtualDisplay,
        keys: &["virtual_display"],
        label: "virtual display",
    },
    Spec {
        field: Field::Size,
        keys: &["size"],
        label: "size",
    },
    Spec {
        field: Field::Egfx,
        keys: &["egfx"],
        label: "graphics pipeline",
    },
    Spec {
        field: Field::VirtualDisplays,
        keys: &["virtual_displays"],
        label: "virtual displays",
    },
    Spec {
        field: Field::Relay,
        keys: &["relay"],
        label: "relay",
    },
];

/// The keys of `[[targets]]` the form shows but never writes: `relay`, a QA key,
/// is set in the file and kept as it is.
#[cfg(test)]
pub(super) const READ_ONLY_KEYS: &[&str] = &["relay"];

/// The keys of `[branding]`, `[meter]` and `[hevc_wasm]` their forms write.
#[cfg(test)]
pub(super) const BRANDING_KEYS: &[&str] = &["text", "logo"];
#[cfg(test)]
pub(super) const METER_KEYS: &[&str] = &["enabled", "database", "max_records"];
#[cfg(test)]
pub(super) const HEVC_KEYS: &[&str] = &["archive"];

/// The file's top-level keys: each section the screens edit, and the two they
/// never do — `[server]`, which an instance may not have, and `[master]`, which the
/// vault writes once, with the first password, and nothing edits.
#[cfg(test)]
pub(super) const EDITED_SECTIONS: &[&str] =
    &["branding", "meter", "hevc_wasm", "passwords", "targets"];
#[cfg(test)]
pub(super) const UNEDITED_SECTIONS: &[&str] = &["server", "master"];

pub(super) fn label(field: Field) -> &'static str {
    TARGET_FIELDS
        .iter()
        .find(|spec| spec.field == field)
        .map_or("", |spec| spec.label)
}

/// Whether a target of `kind` takes `field`: the rows its form shows. A row the
/// parse would refuse is never shown, and a row that depends on another — a
/// Standard Mac's size on its virtual display — comes and goes with it.
pub(super) fn shown(field: Field, kind: Kind, virtual_display: bool, relay: bool) -> bool {
    match field {
        Field::Kind
        | Field::Name
        | Field::Host
        | Field::Port
        | Field::Username
        | Field::Password => true,
        Field::Domain | Field::Egfx => kind == Kind::Rdp,
        Field::VncPassword => matches!(kind, Kind::Wlshare | Kind::Vnc),
        Field::VirtualDisplay => kind == Kind::Ard,
        Field::Size => match kind {
            Kind::Rdp | Kind::ArdHighPerformance | Kind::Wlshare => true,
            Kind::Ard => virtual_display,
            Kind::Vnc => false,
        },
        Field::VirtualDisplays => {
            matches!(kind, Kind::Rdp | Kind::ArdHighPerformance | Kind::Wlshare)
        }
        Field::Relay => kind == Kind::ArdHighPerformance && relay,
    }
}

/// Whether the save needs `field` filled for a target of `kind`.
pub(super) fn required(field: Field, kind: Kind) -> bool {
    match field {
        Field::Name | Field::Host => true,
        Field::Username | Field::Password => {
            matches!(kind, Kind::Rdp | Kind::Ard | Kind::ArdHighPerformance)
        }
        _ => false,
    }
}

/// The status line's sentence for the focused row.
pub(super) fn help(field: Field, kind: Kind) -> &'static str {
    match field {
        Field::Kind => "what the target is; Enter changes it, and the rows follow",
        Field::Name => "shown in the browser's target picker; unique in this instance",
        Field::Host => "the machine's address, as this computer reaches it",
        Field::Port => "empty is the protocol's standard port",
        Field::Username => match kind {
            Kind::Rdp => "the Windows account; NLA sends it with its password",
            Kind::Ard | Kind::ArdHighPerformance => {
                "a macOS account on the Mac, not the Screen Sharing password"
            }
            Kind::Wlshare | Kind::Vnc => "the account RSA-AES checks; it needs a password with it",
        },
        Field::Domain => "the account's domain, if it has one",
        Field::Password => match kind {
            Kind::Ard | Kind::ArdHighPerformance => "the macOS account's password",
            _ => "the account's password, kept encrypted in [passwords]",
        },
        Field::VncPassword => "the VNC server's own password (VncAuth)",
        Field::VirtualDisplay => {
            "unofficial: Standard on one resizable virtual display; tested on macOS 26 only"
        }
        Field::Size => "kept when a session does not follow the window; empty keeps 1440x900",
        Field::Egfx => "off draws with bitmaps at the opening size, without resizing",
        Field::VirtualDisplays => "how many displays the remote lays out; two is beta",
        Field::Relay => "QA: a zdesk-relay to reach the Mac through; set in the file (f)",
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde::de::value::Error;
    use serde::de::{DeserializeOwned, Error as _, Visitor};

    use super::*;
    use crate::config::{BrandingSection, ConfigFile, HevcWasmSection, MeterSection, TargetConfig};

    /// A deserializer that answers nothing and keeps the field names a derived
    /// `Deserialize` asks for, which are the keys the file may hold.
    struct Keys<'a>(&'a Cell<&'static [&'static str]>);

    impl<'de> serde::Deserializer<'de> for Keys<'_> {
        type Error = Error;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
            Err(Error::custom("not a struct"))
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Error> {
            self.0.set(fields);
            Err(Error::custom("read"))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
            byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map
            enum identifier ignored_any
        }
    }

    fn keys_of<T: DeserializeOwned>() -> &'static [&'static str] {
        let keys = Cell::new(&[][..]);
        let _ = T::deserialize(Keys(&keys));
        assert!(!keys.get().is_empty(), "no keys read");
        keys.get()
    }

    /// Every key the parse reads is a row of a form or named as left to the
    /// file, so a key renamed or added fails here until the screens say what
    /// it is.
    #[test]
    fn every_key_of_an_instance_config_is_a_row_or_named_as_left_to_the_file() {
        let rows: Vec<_> = TARGET_FIELDS.iter().flat_map(|spec| spec.keys).collect();
        for key in keys_of::<TargetConfig>() {
            assert!(rows.contains(&key), "[[targets]] key {key} has no row");
        }
        for row in &rows {
            assert!(
                keys_of::<TargetConfig>().contains(row),
                "row writes {row}, which [[targets]] does not have"
            );
        }
        assert!(
            READ_ONLY_KEYS
                .iter()
                .all(|key| keys_of::<TargetConfig>().contains(key))
        );
        for (section, keys) in [
            (keys_of::<BrandingSection>(), BRANDING_KEYS),
            (keys_of::<MeterSection>(), METER_KEYS),
            (keys_of::<HevcWasmSection>(), HEVC_KEYS),
        ] {
            let mut written = section.to_vec();
            written.sort_unstable();
            let mut rows = keys.to_vec();
            rows.sort_unstable();
            assert_eq!(written, rows);
        }
        let mut top = keys_of::<ConfigFile>().to_vec();
        top.sort_unstable();
        let mut named: Vec<_> = EDITED_SECTIONS
            .iter()
            .chain(UNEDITED_SECTIONS)
            .copied()
            .collect();
        named.sort_unstable();
        assert_eq!(top, named);
    }

    /// Each kind is the protocol and subtype it writes, and back.
    #[test]
    fn a_kind_is_its_protocol_and_subtype() {
        for kind in [
            Kind::Rdp,
            Kind::Ard,
            Kind::ArdHighPerformance,
            Kind::Wlshare,
            Kind::Vnc,
        ] {
            assert_eq!(Kind::of(kind.protocol(), kind.subtype()), kind);
        }
    }
}
