use std::hash::{Hash, Hasher};
use std::rc::Rc;

use super::{ChirpInt, ChirpString, SameKey};

/// Immutable position in a built-in enumeration. The stream describes work
/// to perform when advancing, so reading the current element never advances it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumerationCursor {
    pub(crate) current: Option<SameKey>,
    pub(crate) remaining: Stream,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Stream {
    End,
    Items {
        items: SameKey,
        index: usize,
    },
    String {
        string: ChirpString,
        index: usize,
    },
    Integers {
        current: ChirpInt,
        upper: Option<ChirpInt>,
        descending: bool,
    },
    AllIntegers(ChirpInt),
    Characters {
        current: u32,
        upper: u32,
    },
    Filter {
        input: Operand,
        test: SameKey,
    },
    Union {
        operands: [Operand; 2],
        turn: usize,
        seen: Option<Rc<Seen>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Operand {
    Source(SameKey),
    Advance(SameKey),
    End,
}

#[derive(Debug)]
pub(crate) struct Seen {
    pub(crate) value: SameKey,
    pub(crate) previous: Option<Rc<Self>>,
}

impl Seen {
    pub(crate) fn contains(mut previous: Option<&Self>, value: &SameKey) -> bool {
        while let Some(entry) = previous {
            if entry.value == *value {
                return true;
            }
            previous = entry.previous.as_deref();
        }
        false
    }
}

impl PartialEq for Seen {
    fn eq(&self, other: &Self) -> bool {
        let (mut left, mut right) = (Some(self), Some(other));
        while let (Some(a), Some(b)) = (left, right) {
            if std::ptr::eq(a, b) {
                return true;
            }
            if a.value != b.value {
                return false;
            }
            left = a.previous.as_deref();
            right = b.previous.as_deref();
        }
        left.is_none() && right.is_none()
    }
}

impl Eq for Seen {}

impl Hash for Seen {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let mut entry = Some(self);
        while let Some(seen) = entry {
            Some(&seen.value).hash(state);
            entry = seen.previous.as_deref();
        }
        None::<SameKey>.hash(state);
    }
}

impl Drop for Seen {
    fn drop(&mut self) {
        // A cursor may be the only live owner of a long consumed prefix.
        let mut previous = self.previous.take();
        while let Some(entry) = previous {
            let Ok(mut owned) = Rc::try_unwrap(entry) else {
                break;
            };
            previous = owned.previous.take();
        }
    }
}

fn upgraded(value: &SameKey) -> Option<SameKey> {
    super::value::try_upgrade_value(&value.0).map(SameKey)
}

impl EnumerationCursor {
    pub(super) fn upgrade_knots(&self) -> Option<Rc<Self>> {
        let current = self.current.as_ref().and_then(upgraded);
        let remaining = self.remaining.upgrade_knots();
        if current.is_none() && remaining.is_none() {
            return None;
        }
        Some(Rc::new(Self {
            current: current.or_else(|| self.current.clone()),
            remaining: remaining.unwrap_or_else(|| self.remaining.clone()),
        }))
    }
}

impl Stream {
    fn upgrade_knots(&self) -> Option<Self> {
        match self {
            Self::Items { items, index } => Some(Self::Items {
                items: upgraded(items)?,
                index: *index,
            }),
            Self::Filter { input, test } => {
                let new_input = input.upgrade_knots();
                let new_test = upgraded(test);
                if new_input.is_none() && new_test.is_none() {
                    return None;
                }
                Some(Self::Filter {
                    input: new_input.unwrap_or_else(|| input.clone()),
                    test: new_test.unwrap_or_else(|| test.clone()),
                })
            }

            Self::Union {
                operands,
                turn,
                seen,
            } => {
                let left = operands[0].upgrade_knots();
                let right = operands[1].upgrade_knots();
                let upgraded_seen = seen.as_ref().and_then(|seen| seen.upgrade_knots());
                if left.is_none() && right.is_none() && upgraded_seen.is_none() {
                    return None;
                }
                Some(Self::Union {
                    operands: [
                        left.unwrap_or_else(|| operands[0].clone()),
                        right.unwrap_or_else(|| operands[1].clone()),
                    ],
                    turn: *turn,
                    seen: upgraded_seen.or_else(|| seen.clone()),
                })
            }

            _ => None,
        }
    }
}

impl Operand {
    fn upgrade_knots(&self) -> Option<Self> {
        match self {
            Self::Source(value) => upgraded(value).map(Self::Source),
            Self::Advance(value) => upgraded(value).map(Self::Advance),
            Self::End => None,
        }
    }
}

impl Seen {
    fn upgrade_knots(&self) -> Option<Rc<Self>> {
        let mut changed = false;
        let mut entries = Vec::new();
        let mut entry = Some(self);
        while let Some(seen) = entry {
            let value = upgraded(&seen.value);
            changed |= value.is_some();
            entries.push(value.unwrap_or_else(|| seen.value.clone()));
            entry = seen.previous.as_deref();
        }
        if !changed {
            return None;
        }
        entries.into_iter().rev().fold(None, |previous, value| {
            Some(Rc::new(Self { value, previous }))
        })
    }
}
