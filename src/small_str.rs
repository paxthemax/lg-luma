//! Text for the draw list, which is rebuilt every frame. Translated messages point into the
//! read-only catalog, short text sits inside the command, and anything longer is shared, so
//! building, comparing and keeping a scene rarely allocates.
use std::{fmt, ops::Deref, sync::Arc};

/// Leaves no padding: the whole value is 24 bytes on 32- and 64-bit targets.
const INLINE: usize = 22;

#[derive(Clone)]
enum Repr {
    Static(&'static str),
    Inline(u8, [u8; INLINE]),
    Shared(Arc<str>),
}

#[derive(Clone)]
pub struct SmallStr(Repr);

impl SmallStr {
    fn inline(text: &str) -> Option<Self> {
        let mut bytes = [0; INLINE];
        bytes
            .get_mut(..text.len())?
            .copy_from_slice(text.as_bytes());
        Some(Self(Repr::Inline(text.len() as u8, bytes)))
    }

    pub fn as_str(&self) -> &str {
        match &self.0 {
            Repr::Static(text) => text,
            // SAFETY: `inline` copied exactly these bytes from a str, and nothing changes them.
            Repr::Inline(length, bytes) => unsafe {
                std::str::from_utf8_unchecked(&bytes[..usize::from(*length)])
            },
            Repr::Shared(text) => text,
        }
    }
}

impl From<&str> for SmallStr {
    fn from(text: &str) -> Self {
        Self::inline(text).unwrap_or_else(|| {
            Self(match crate::i18n::bundled(text) {
                Some(message) => Repr::Static(message),
                None => Repr::Shared(text.into()),
            })
        })
    }
}

impl From<&String> for SmallStr {
    fn from(text: &String) -> Self {
        text.as_str().into()
    }
}

impl From<String> for SmallStr {
    fn from(text: String) -> Self {
        text.as_str().into()
    }
}

impl From<std::borrow::Cow<'_, str>> for SmallStr {
    fn from(text: std::borrow::Cow<'_, str>) -> Self {
        (&*text).into()
    }
}

impl Default for SmallStr {
    fn default() -> Self {
        Self(Repr::Static(""))
    }
}

impl From<Arc<str>> for SmallStr {
    fn from(text: Arc<str>) -> Self {
        Self(Repr::Shared(text))
    }
}

impl Deref for SmallStr {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<std::path::Path> for SmallStr {
    fn as_ref(&self) -> &std::path::Path {
        self.as_str().as_ref()
    }
}

impl std::borrow::Borrow<str> for SmallStr {
    fn borrow(&self) -> &str {
        self
    }
}

impl std::hash::Hash for SmallStr {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Eq for SmallStr {}

impl PartialEq for SmallStr {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.as_str(), other.as_str());
        std::ptr::eq(a, b) || a == b
    }
}

impl PartialEq<str> for SmallStr {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for SmallStr {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for SmallStr {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<SmallStr> for String {
    fn eq(&self, other: &SmallStr) -> bool {
        other == self
    }
}

impl serde::Serialize for SmallStr {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self)
    }
}

impl fmt::Debug for SmallStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Display for SmallStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_length_and_source_reads_back_unchanged() {
        assert_eq!(size_of::<SmallStr>(), 24);
        for text in ["", "Home", "Zażółć gęślą jaźń", "정말로 긴 제목입니다"] {
            for length in 0..8 {
                let text = text.repeat(length);
                for value in [
                    SmallStr::from(text.as_str()),
                    SmallStr::from(text.clone()),
                    SmallStr::from(Arc::<str>::from(text.as_str())),
                ] {
                    assert_eq!(value, text);
                    assert_eq!(value.clone(), value);
                    assert_eq!(value.to_string(), text);
                }
            }
        }
        let exact = "a".repeat(INLINE);
        assert!(matches!(SmallStr::from(exact.as_str()).0, Repr::Inline(..)));
        assert!(matches!(SmallStr::from(exact + "b").0, Repr::Shared(..)));
    }

    #[test]
    fn translated_messages_are_referenced_not_copied() {
        let message = crate::i18n::Language::De.t("appOpenError");
        assert!(message.len() > INLINE);
        let value = SmallStr::from(message);
        assert!(matches!(value.0, Repr::Static(_)));
        assert!(std::ptr::eq(value.as_str(), message));
    }
}
