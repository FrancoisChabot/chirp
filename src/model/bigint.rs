use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};

/// Arbitrary-precision Chirp integer with inline `i64` fast path.
#[derive(Debug, Clone)]
pub enum ChirpInt {
    Small(i64),
    Big(Rc<BigInt>),
}

impl ChirpInt {
    pub fn from_i64(v: i64) -> Self {
        Self::Small(v)
    }

    pub fn from_u64(v: u64) -> Self {
        match i64::try_from(v) {
            Ok(small) => Self::Small(small),
            Err(_) => Self::Big(Rc::new(BigInt::from(v))),
        }
    }

    pub fn from_bigint(b: BigInt) -> Self {
        if let Some(small) = b.to_i64() {
            Self::Small(small)
        } else {
            Self::Big(Rc::new(b))
        }
    }

    pub fn from_decimal_str(s: &str) -> Result<Self, String> {
        if s.is_empty() {
            return Err("empty integer literal".to_string());
        }
        let digits = s
            .strip_prefix('-')
            .or_else(|| s.strip_prefix('+'))
            .unwrap_or(s);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("invalid integer literal `{s}`"));
        }
        if let Ok(small) = s.parse::<i64>() {
            return Ok(Self::Small(small));
        }
        let big = BigInt::parse_bytes(s.as_bytes(), 10)
            .ok_or_else(|| format!("invalid integer literal `{s}`"))?;
        Ok(Self::from_bigint(big))
    }

    pub fn as_bigint(&self) -> BigInt {
        match self {
            Self::Small(v) => BigInt::from(*v),
            Self::Big(b) => (**b).clone(),
        }
    }

    pub fn is_zero(&self) -> bool {
        match self {
            Self::Small(v) => *v == 0,
            Self::Big(b) => b.is_zero(),
        }
    }

    pub fn to_usize_checked(&self) -> Option<usize> {
        match self {
            Self::Small(v) if *v >= 0 => usize::try_from(*v).ok(),
            Self::Small(_) => None,
            Self::Big(_) => None, // Big only holds values outside i64, so >= i64::MAX + 1 or < i64::MIN
        }
    }

    pub fn neg(&self) -> Self {
        match self {
            Self::Small(v) => match v.checked_neg() {
                Some(n) => Self::Small(n),
                None => Self::from_bigint(-BigInt::from(*v)),
            },
            Self::Big(b) => Self::from_bigint(-(&**b)),
        }
    }

    pub fn add(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_add(*b) {
                Some(s) => Self::Small(s),
                None => Self::from_bigint(BigInt::from(*a) + BigInt::from(*b)),
            },
            _ => Self::from_bigint(self.as_bigint() + other.as_bigint()),
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_sub(*b) {
                Some(d) => Self::Small(d),
                None => Self::from_bigint(BigInt::from(*a) - BigInt::from(*b)),
            },
            _ => Self::from_bigint(self.as_bigint() - other.as_bigint()),
        }
    }

    pub fn mul(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_mul(*b) {
                Some(p) => Self::Small(p),
                None => Self::from_bigint(BigInt::from(*a) * BigInt::from(*b)),
            },
            _ => Self::from_bigint(self.as_bigint() * other.as_bigint()),
        }
    }

    pub fn div(&self, other: &Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_div(*b) {
                Some(q) => Some(Self::Small(q)),
                None => Some(Self::from_bigint(BigInt::from(*a) / BigInt::from(*b))),
            },
            _ => Some(Self::from_bigint(self.as_bigint() / other.as_bigint())),
        }
    }

    pub fn rem(&self, other: &Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_rem(*b) {
                Some(r) => Some(Self::Small(r)),
                None => Some(Self::from_bigint(BigInt::from(*a) % BigInt::from(*b))),
            },
            _ => Some(Self::from_bigint(self.as_bigint() % other.as_bigint())),
        }
    }
}

impl PartialEq for ChirpInt {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => a == b,
            (Self::Big(a), Self::Big(b)) => a == b,
            _ => false, // Canonicalized invariant guarantees Small and Big never represent the same integer
        }
    }
}

impl Eq for ChirpInt {}

impl Ord for ChirpInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => a.cmp(b),
            (Self::Big(a), Self::Big(b)) => a.cmp(b),
            (Self::Small(_), Self::Big(b)) => {
                if b.is_negative() {
                    Ordering::Greater
                } else {
                    Ordering::Less
                }
            }

            (Self::Big(a), Self::Small(_)) => {
                if a.is_negative() {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
        }
    }
}

impl PartialOrd for ChirpInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for ChirpInt {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Small(v) => {
                0u8.hash(state);
                v.hash(state);
            }
            Self::Big(b) => {
                1u8.hash(state);
                b.hash(state);
            }
        }
    }
}

impl fmt::Display for ChirpInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Small(v) => write!(f, "{v}"),
            Self::Big(b) => write!(f, "{b}"),
        }
    }
}
