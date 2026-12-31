//! Removes the secrets of a customer from a configuration.
//!
//! A debug card needs the settings of the instrument, never its passwords: it is lent, carried and may
//! be lost. Each secret is replaced by [`REMOVED`], and the image gives a new one where its program
//! needs it.
//!
//! The file is read then written again, not edited as text: a comment such as `# old password: ...`
//! disappears with all the others, and no unusual way of writing a value can escape.
//!
//! The rule is a list of names and contents. It cannot know everything: the technician must read the
//! list of the replaced fields, and the result.

use crate::{Error, Result};

/// Written in place of a secret. The scripts of the image look for exactly this text.
pub const REMOVED: &str = "@REMOVED-BY-DEBUG-CARD@";

/// Formats of the configurations of the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `.toml`
    Toml,
    /// `.yaml` or `.yml`
    Yaml,
    /// `.json`
    Json,
}

impl Format {
    /// Format of a file, from its extension. `None` when this module cannot read it.
    pub fn of(name: &std::path::Path) -> Option<Self> {
        match name.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "toml" => Some(Self::Toml),
            "yaml" | "yml" => Some(Self::Yaml),
            "json" => Some(Self::Json),
            _ => None,
        }
    }
}

/// A configuration without its secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redacted {
    /// New content of the file.
    pub text: String,
    /// Fields that were replaced, such as `access.users[0].pass`.
    pub fields: Vec<String>,
}

/// Replaces the secrets of a configuration.
///
/// # Arguments
///
/// * `keep` - fields to leave as they are, for a name that only looks like a secret
///
/// # Errors
///
/// The text is not valid, or a field of `keep` was not going to be replaced: it is probably misspelt.
/// The message gives a line and never its content, which may be the secret itself.
pub fn redact(text: &str, format: Format, keep: &[String]) -> Result<Redacted> {
    // Not the message of the library: all three quote the wrong text, which may be the secret.
    let invalid = |line: Option<usize>| match line {
        Some(line) => Error::new(format!("not a valid file, near line {line}")),
        None => Error::new("not a valid file"),
    };
    let mut walk = Walk {
        keep,
        kept: Vec::new(),
        fields: Vec::new(),
    };
    let text = match format {
        // The three cases do the same work, with the types of three libraries.
        Format::Toml => {
            // The message of the library quotes the line: only its position is used.
            let mut tree: toml::Value = toml::from_str::<toml::Table>(text)
                .map_err(|e| {
                    invalid(
                        e.span()
                            .and_then(|s| text.get(..s.start))
                            .map(|before| before.matches('\n').count() + 1),
                    )
                })?
                .into();
            walk.visit(&mut tree, "", false);
            toml::to_string_pretty(&tree).map_err(|_| invalid(None))?
        }
        Format::Yaml => {
            let mut tree: serde_yaml_ng::Value = serde_yaml_ng::from_str(text)
                .map_err(|e| invalid(e.location().map(|place| place.line())))?;
            walk.visit(&mut tree, "", false);
            serde_yaml_ng::to_string(&tree).map_err(|_| invalid(None))?
        }
        Format::Json => {
            let mut tree: serde_json::Value =
                serde_json::from_str(text).map_err(|e| invalid(Some(e.line())))?;
            walk.visit(&mut tree, "", false);
            serde_json::to_string_pretty(&tree).map_err(|_| invalid(None))?
        }
    };
    // Refused and not ignored: the technician would believe that the value is on the card.
    if let Some(unknown) = keep.iter().find(|field| !walk.kept.contains(field)) {
        return Err(Error::new(format!(
            "the field '{unknown}' to keep does not exist, or was not going to be replaced"
        )));
    }
    // The fields are in the order of the file, as the technician reads it.
    Ok(Redacted {
        text,
        fields: walk.fields,
    })
}

/// True for the name of a field that holds a secret.
///
/// The last word decides for the frequent ones: `auth_token` is a secret, `token_issuer` is an address.
fn is_secret_name(name: &str) -> bool {
    // "sessionSecret" and "session-secret" are the same words as "session_secret".
    let mut words = vec![String::new()];
    let mut after_lower = false;
    // Cut at each sign, and at each capital letter that follows a small one.
    for c in name.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && after_lower) {
            words.push(String::new());
        }
        if c.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
        after_lower = c.is_lowercase();
    }
    // One rule for "password" and the section "passwords".
    let words: Vec<&str> = words
        .iter()
        .map(|w| w.strip_suffix('s').filter(|w| *w != "pas").unwrap_or(w))
        .collect();
    // Secrets wherever the word is: "password_hash" and "secret_file" too.
    let always = [
        "password",
        "passwd",
        "passphrase",
        "pwd",
        "secret",
        "credential",
    ];
    if words.iter().any(|w| always.contains(w)) {
        return true;
    }
    // These words are too frequent elsewhere: only as the last one.
    match words.last() {
        Some(&("pass" | "token")) => true,
        // The public half of a pair is made to be shown.
        Some(&"key") => !words.contains(&"public"),
        _ => false,
    }
}

/// True for a text that is a secret whatever its name: a private key, a signed token, or an address
/// with a password.
fn is_secret_text(text: &str) -> bool {
    // "-----BEGIN " in base64. A certificate starts like this too: it is given again with its key.
    let encoded = text.trim_start().starts_with("LS0tLS1CRUdJTi") && {
        // "PRIVATE KEY" has three base64 forms, one for each position in a group of three bytes.
        ["UFJJVkFURSBLRV", "BSSVZBVEUgS0VZ", "QUklWQVRFIEtFW"]
            .iter()
            .any(|form| text.contains(form))
    };
    // "scheme://user:password@host". The "@" of a path or of a question is something else.
    let credentials = text.split("://").nth(1).is_some_and(|rest| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        host.rsplit_once('@')
            .is_some_and(|(user, _)| user.contains(':'))
    });
    // "eyJ" is the start of any JSON object in base64, and a token has three parts.
    let token = text
        .split_whitespace()
        .any(|word| word.starts_with("eyJ") && word.matches('.').count() == 2);
    text.contains("PRIVATE KEY-----") || encoded || credentials || token
}

/// What a node of a configuration holds, for the three formats.
enum Kind<'a, T> {
    /// Named values.
    Map(Vec<(String, &'a mut T)>),
    /// Values in order.
    List(Vec<&'a mut T>),
    /// A text.
    Text(String),
    /// A number or a date: a secret only by its name, such as a numeric code.
    Number,
    /// True, false or nothing: never a secret.
    Other,
}

/// A configuration read by one of the three libraries. One rule for all of them, instead of three
/// copies that would become different.
trait Tree: Sized {
    /// Content of this node.
    fn kind(&mut self) -> Kind<'_, Self>;
    /// A node with a text.
    fn text(text: &str) -> Self;
}

impl Tree for toml::Value {
    /// Tables and arrays are visited, dates are taken as numbers.
    fn kind(&mut self) -> Kind<'_, Self> {
        match self {
            Self::Table(map) => {
                Kind::Map(map.iter_mut().map(|(k, v)| (k.to_string(), v)).collect())
            }
            Self::Array(list) => Kind::List(list.iter_mut().collect()),
            Self::String(text) => Kind::Text(text.clone()),
            Self::Integer(_) | Self::Float(_) | Self::Datetime(_) => Kind::Number,
            // "enabled = true" in a section of passwords says nothing.
            Self::Boolean(_) => Kind::Other,
        }
    }
    fn text(text: &str) -> Self {
        Self::String(text.into())
    }
}

impl Tree for serde_json::Value {
    /// The simplest of the three: every key is a text.
    fn kind(&mut self) -> Kind<'_, Self> {
        match self {
            Self::Object(map) => Kind::Map(map.iter_mut().map(|(k, v)| (k.clone(), v)).collect()),
            Self::Array(list) => Kind::List(list.iter_mut().collect()),
            Self::String(text) => Kind::Text(text.clone()),
            Self::Number(_) => Kind::Number,
            Self::Bool(_) | Self::Null => Kind::Other,
        }
    }
    fn text(text: &str) -> Self {
        // Whatever the former type was: the program that reads it must see the mark.
        Self::String(text.into())
    }
}

impl Tree for serde_yaml_ng::Value {
    /// Also follows the values with a tag, which only YAML has.
    fn kind(&mut self) -> Kind<'_, Self> {
        match self {
            Self::Mapping(map) => Kind::Map(
                map.iter_mut()
                    // A key can be anything in YAML. Those that are not a text have no name to judge.
                    .map(|(k, v)| (k.as_str().unwrap_or("?").to_string(), v))
                    .collect(),
            ),
            Self::Sequence(list) => Kind::List(list.iter_mut().collect()),
            Self::String(text) => Kind::Text(text.clone()),
            Self::Number(_) => Kind::Number,
            // "!name value": the value decides.
            Self::Tagged(tagged) => tagged.value.kind(),
            Self::Bool(_) | Self::Null => Kind::Other,
        }
    }
    fn text(text: &str) -> Self {
        Self::String(text.into())
    }
}

/// State of the visit of one configuration.
struct Walk<'a> {
    /// Fields that the technician wants to keep.
    keep: &'a [String],
    /// Those that were found.
    kept: Vec<&'a String>,
    /// Fields that were replaced.
    fields: Vec<String>,
}

impl Walk<'_> {
    /// Visits a node. `secret`: a name above it already says that everything below is secret, as in a
    /// section `[passwords]`.
    fn visit<T: Tree>(&mut self, node: &mut T, path: &str, secret: bool) {
        let hidden = match node.kind() {
            Kind::Map(children) => {
                // The whole path is kept, for the report and for `keep`.
                for (name, child) in children {
                    let below = if path.is_empty() {
                        name.clone()
                    } else {
                        format!("{path}.{name}")
                    };
                    self.visit(child, &below, secret || is_secret_name(&name));
                }
                return;
            }
            Kind::List(children) => {
                for (i, child) in children.into_iter().enumerate() {
                    // From 0, as in the programs that read these files.
                    self.visit(child, &format!("{path}[{i}]"), secret);
                }
                return;
            }
            // Empty: nothing to hide, and a program may take it as "none".
            Kind::Text(text) => !text.is_empty() && (secret || is_secret_text(&text)),
            Kind::Number => secret,
            Kind::Other => false,
        };
        // The usual case.
        if !hidden {
            return;
        }
        if let Some(field) = self.keep.iter().find(|field| *field == path) {
            self.kept.push(field);
            return;
        }
        *node = T::text(REMOVED);
        // The name only: the report may be printed, or sent by e-mail.
        self.fields.push(path.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both lists come from the configurations of the range.
    #[test]
    fn names() {
        for name in [
            "password",
            "passwords",
            "pass",
            "hmac_secret",
            "sessionSecret",
            "auth-token",
            "tokens",
            "key",
            "rs256_private_key",
            "apiKey",
            "secret_file",
            "Credentials",
        ] {
            assert!(is_secret_name(name), "{name}");
        }
        // Words that contain one of the others, and public values.
        for name in [
            "token_issuer",
            "rs256_public_key",
            "keyboard",
            "keypad",
            "address",
            "passes",
            "bandpass",
            "cert",
            "",
        ] {
            assert!(!is_secret_name(name), "{name}");
        }
    }

    /// Made for the test: none of these opens anything.
    /// Contents that give themselves away, whatever the name of the field.
    #[test]
    fn texts() {
        // Built here in pieces: a complete one would alert the tools that look for lost keys.
        let begin = "LS0tLS1CRUdJTi";
        for text in [
            format!("-----BEGIN {} KEY-----", "PRIVATE"),
            format!("{begin}BQUklWQVRFIEtFWS0tLS0t"),
            format!("{begin}BSU0EgUFJJVkFURSBLRVktLS0t"),
            format!("redis://user:word{}192.0.2.1/0", '@'),
            format!("Bearer {}.b.c", "eyJhbGciOiJub25lIn0"),
        ] {
            assert!(is_secret_text(&text));
        }
        // Ordinary addresses and a certificate, which is public.
        for text in [
            "https://example.org/a?b=c@d:e",
            "LS0tLS1CRUdJTiBDRVJUSUZJQ0FURS0t",
            "a.b.c",
            "http://[::1]:80/",
        ] {
            assert!(!is_secret_text(text), "{text}");
        }
    }
}
