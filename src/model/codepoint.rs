use std::fmt;
use std::rc::Rc;

/// A Unicode code point in `0..=0x10FFFF` (including surrogate code points `0xD800..=0xDFFF`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CodePoint(pub u32);

impl CodePoint {
    pub const MAX: u32 = 0x10_FFFF;

    pub fn new(raw: u32) -> Option<Self> {
        if raw <= Self::MAX {
            Some(Self(raw))
        } else {
            None
        }
    }

    pub fn from_char(ch: char) -> Self {
        Self(ch as u32)
    }

    pub fn as_u32(self) -> u32 {
        self.0
    }

    pub fn as_char(self) -> Option<char> {
        char::from_u32(self.0)
    }

    pub fn next(self) -> Option<Self> {
        if self.0 < Self::MAX {
            Some(Self(self.0 + 1))
        } else {
            None
        }
    }
}

impl fmt::Display for CodePoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match char::from_u32(self.0) {
            Some(c) => write!(f, "{c}"),
            None => write!(f, "\\u{{{:X}}}", self.0),
        }
    }
}

/// Immutable finite sequence of Chirp characters (`CodePoint`s).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChirpString(pub Rc<[CodePoint]>);

impl ChirpString {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Self {
        let cps: Vec<CodePoint> = s.chars().map(CodePoint::from_char).collect();
        Self(Rc::from(cps))
    }

    pub fn from_codepoints(cps: Vec<CodePoint>) -> Self {
        Self(Rc::from(cps))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, idx: usize) -> Option<CodePoint> {
        self.0.get(idx).copied()
    }

    pub fn as_slice(&self) -> &[CodePoint] {
        &self.0
    }
}

impl fmt::Display for ChirpString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for &cp in self.0.iter() {
            write!(f, "{cp}")?;
        }
        Ok(())
    }
}
