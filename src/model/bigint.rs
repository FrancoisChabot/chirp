use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// Arbitrary-precision signed integer represented in sign-magnitude form with base-2^32 limbs (LSB first).
#[derive(Debug, Clone, Eq)]
pub struct BigInt {
    neg: bool,
    /// Little-endian base-2^32 limbs with no trailing zero limbs; zero is `limbs.is_empty()` and `neg == false`.
    limbs: Vec<u32>,
}

impl BigInt {
    pub fn zero() -> Self {
        Self {
            neg: false,
            limbs: Vec::new(),
        }
    }

    pub fn from_i64(v: i64) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let neg = v < 0;
        let mag = v.unsigned_abs();
        Self::from_u64_sign(neg, mag)
    }

    pub fn from_u64(v: u64) -> Self {
        Self::from_u64_sign(false, v)
    }

    fn from_u64_sign(neg: bool, mag: u64) -> Self {
        if mag == 0 {
            return Self::zero();
        }
        let lo = mag as u32;
        let hi = (mag >> 32) as u32;
        let limbs = if hi == 0 { vec![lo] } else { vec![lo, hi] };
        Self { neg, limbs }
    }

    fn normalize(neg: bool, mut limbs: Vec<u32>) -> Self {
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        if limbs.is_empty() {
            Self::zero()
        } else {
            Self { neg, limbs }
        }
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.neg && !self.limbs.is_empty()
    }

    pub fn to_i64(&self) -> Option<i64> {
        match self.limbs.len() {
            0 => Some(0),
            1 => {
                let v = self.limbs[0] as i64;
                Some(if self.neg { -v } else { v })
            }
            2 => {
                let mag = (self.limbs[0] as u64) | ((self.limbs[1] as u64) << 32);
                if self.neg {
                    if mag == (i64::MAX as u64) + 1 {
                        Some(i64::MIN)
                    } else if mag <= i64::MAX as u64 {
                        Some(-(mag as i64))
                    } else {
                        None
                    }
                } else if mag <= i64::MAX as u64 {
                    Some(mag as i64)
                } else {
                    None
                }
            }

            _ => None,
        }
    }

    pub fn from_decimal_str(s: &str) -> Result<Self, String> {
        if s.is_empty() {
            return Err("empty integer literal".to_string());
        }
        let (neg, digits) = if let Some(rest) = s.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix('+') {
            (false, rest)
        } else {
            (false, s)
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("invalid integer literal `{s}`"));
        }

        let mut acc: Vec<u32> = Vec::new();
        for chunk in digits.as_bytes().chunks(9) {
            let mut val: u64 = 0;
            let mut pow10: u64 = 1;
            for &b in chunk {
                val = val * 10 + (b - b'0') as u64;
                pow10 *= 10;
            }

            // acc = acc * pow10 + val
            let mut carry = val;
            for limb in &mut acc {
                let prod = (*limb as u64) * pow10 + carry;
                *limb = prod as u32;
                carry = prod >> 32;
            }
            while carry > 0 {
                acc.push(carry as u32);
                carry >>= 32;
            }
        }
        Ok(Self::normalize(neg, acc))
    }

    pub fn neg(&self) -> Self {
        if self.is_zero() {
            Self::zero()
        } else {
            Self {
                neg: !self.neg,
                limbs: self.limbs.clone(),
            }
        }
    }

    fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
        match a.len().cmp(&b.len()) {
            Ordering::Equal => {
                for (la, lb) in a.iter().rev().zip(b.iter().rev()) {
                    match la.cmp(lb) {
                        Ordering::Equal => continue,
                        ord => return ord,
                    }
                }
                Ordering::Equal
            }

            ord => ord,
        }
    }

    fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let max_len = a.len().max(b.len());
        let mut out = Vec::with_capacity(max_len + 1);
        let mut carry: u64 = 0;
        for i in 0..max_len {
            let la = *a.get(i).unwrap_or(&0) as u64;
            let lb = *b.get(i).unwrap_or(&0) as u64;
            let sum = la + lb + carry;
            out.push(sum as u32);
            carry = sum >> 32;
        }
        if carry > 0 {
            out.push(carry as u32);
        }
        out
    }

    /// Precondition: `a >= b` in magnitude.
    fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len());
        let mut borrow: i64 = 0;
        for (i, &la_u32) in a.iter().enumerate() {
            let la = la_u32 as i64;
            let lb = *b.get(i).unwrap_or(&0) as i64;
            let mut diff = la - lb - borrow;
            if diff < 0 {
                diff += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(diff as u32);
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        if a.is_empty() || b.is_empty() {
            return Vec::new();
        }
        let mut out = vec![0u32; a.len() + b.len()];
        for (i, &la) in a.iter().enumerate() {
            let mut carry: u64 = 0;
            for (j, &lb) in b.iter().enumerate() {
                let prod = (la as u64) * (lb as u64) + (out[i + j] as u64) + carry;
                out[i + j] = prod as u32;
                carry = prod >> 32;
            }
            out[i + b.len()] = carry as u32;
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    /// Unsigned division `(quotient, remainder)`. Precondition: `!b.is_empty()`.
    fn div_rem_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
        match Self::cmp_mag(a, b) {
            Ordering::Less => return (Vec::new(), a.to_vec()),
            Ordering::Equal => return (vec![1], Vec::new()),
            Ordering::Greater => {}
        }

        let total_bits = (a.len() - 1) * 32 + (32 - a.last().unwrap().leading_zeros() as usize);
        let mut q = vec![0u32; a.len()];
        let mut r: Vec<u32> = Vec::new();

        for bit in (0..total_bits).rev() {
            // r <<= 1
            let mut carry = 0u32;
            for limb in &mut r {
                let next_carry = *limb >> 31;
                *limb = (*limb << 1) | carry;
                carry = next_carry;
            }
            if carry != 0 {
                r.push(carry);
            }

            // Set lowest bit of r from bit `bit` of `a`
            let limb_idx = bit / 32;
            let bit_idx = bit % 32;
            let a_bit = (a[limb_idx] >> bit_idx) & 1;
            if a_bit != 0 {
                if r.is_empty() {
                    r.push(1);
                } else {
                    r[0] |= 1;
                }
            }

            if Self::cmp_mag(&r, b) != Ordering::Less {
                r = Self::sub_mag(&r, b);
                q[limb_idx] |= 1u32 << bit_idx;
            }
        }

        while q.last() == Some(&0) {
            q.pop();
        }
        while r.last() == Some(&0) {
            r.pop();
        }
        (q, r)
    }

    pub fn add(&self, other: &Self) -> Self {
        if self.neg == other.neg {
            Self::normalize(self.neg, Self::add_mag(&self.limbs, &other.limbs))
        } else {
            match Self::cmp_mag(&self.limbs, &other.limbs) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => {
                    Self::normalize(self.neg, Self::sub_mag(&self.limbs, &other.limbs))
                }
                Ordering::Less => {
                    Self::normalize(other.neg, Self::sub_mag(&other.limbs, &self.limbs))
                }
            }
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        Self::normalize(
            self.neg != other.neg,
            Self::mul_mag(&self.limbs, &other.limbs),
        )
    }

    /// Truncated division toward zero, returning `None` if `other` is zero.
    pub fn div_rem(&self, other: &Self) -> Option<(Self, Self)> {
        if other.is_zero() {
            return None;
        }
        let (q_mag, r_mag) = Self::div_rem_mag(&self.limbs, &other.limbs);
        let q = Self::normalize(self.neg != other.neg, q_mag);
        let r = Self::normalize(self.neg, r_mag);
        Some((q, r))
    }

    /// Divides magnitude by 1_000_000_000 (used for Display).
    fn div_rem_u32(limbs: &[u32], divisor: u32) -> (Vec<u32>, u32) {
        let mut q = vec![0u32; limbs.len()];
        let mut rem: u64 = 0;
        let d = divisor as u64;
        for (i, &limb) in limbs.iter().enumerate().rev() {
            let cur = (rem << 32) | (limb as u64);
            q[i] = (cur / d) as u32;
            rem = cur % d;
        }
        while q.last() == Some(&0) {
            q.pop();
        }
        (q, rem as u32)
    }
}

impl PartialEq for BigInt {
    fn eq(&self, other: &Self) -> bool {
        self.neg == other.neg && self.limbs == other.limbs
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_negative(), other.is_negative()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Self::cmp_mag(&self.limbs, &other.limbs),
            (true, true) => Self::cmp_mag(&other.limbs, &self.limbs),
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for BigInt {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.neg.hash(state);
        self.limbs.hash(state);
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_zero() {
            return write!(f, "0");
        }
        if self.neg {
            write!(f, "-")?;
        }
        let mut cur = self.limbs.clone();
        let mut chunks = Vec::new();
        while !cur.is_empty() {
            let (q, rem) = Self::div_rem_u32(&cur, 1_000_000_000);
            chunks.push(rem);
            cur = q;
        }
        let top = chunks.pop().unwrap();
        write!(f, "{top}")?;
        for chunk in chunks.into_iter().rev() {
            write!(f, "{chunk:09}")?;
        }
        Ok(())
    }
}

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

    pub fn from_bigint(b: BigInt) -> Self {
        if let Some(small) = b.to_i64() {
            Self::Small(small)
        } else {
            Self::Big(Rc::new(b))
        }
    }

    pub fn from_decimal_str(s: &str) -> Result<Self, String> {
        if let Ok(small) = s.parse::<i64>() {
            return Ok(Self::Small(small));
        }
        Ok(Self::from_bigint(BigInt::from_decimal_str(s)?))
    }

    pub fn as_bigint(&self) -> BigInt {
        match self {
            Self::Small(v) => BigInt::from_i64(*v),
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
                None => Self::from_bigint(BigInt::from_i64(*v).neg()),
            },
            Self::Big(b) => Self::from_bigint(b.neg()),
        }
    }

    pub fn add(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_add(*b) {
                Some(s) => Self::Small(s),
                None => Self::from_bigint(BigInt::from_i64(*a).add(&BigInt::from_i64(*b))),
            },
            _ => Self::from_bigint(self.as_bigint().add(&other.as_bigint())),
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_sub(*b) {
                Some(d) => Self::Small(d),
                None => Self::from_bigint(BigInt::from_i64(*a).sub(&BigInt::from_i64(*b))),
            },
            _ => Self::from_bigint(self.as_bigint().sub(&other.as_bigint())),
        }
    }

    pub fn mul(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_mul(*b) {
                Some(p) => Self::Small(p),
                None => Self::from_bigint(BigInt::from_i64(*a).mul(&BigInt::from_i64(*b))),
            },
            _ => Self::from_bigint(self.as_bigint().mul(&other.as_bigint())),
        }
    }

    pub fn div(&self, other: &Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_div(*b) {
                Some(q) => Some(Self::Small(q)),
                None => Some(Self::from_bigint(
                    BigInt::from_i64(*a).div_rem(&BigInt::from_i64(*b))?.0,
                )),
            },
            _ => Some(Self::from_bigint(
                self.as_bigint().div_rem(&other.as_bigint())?.0,
            )),
        }
    }

    pub fn rem(&self, other: &Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        match (self, other) {
            (Self::Small(a), Self::Small(b)) => match a.checked_rem(*b) {
                Some(r) => Some(Self::Small(r)),
                None => Some(Self::from_bigint(
                    BigInt::from_i64(*a).div_rem(&BigInt::from_i64(*b))?.1,
                )),
            },
            _ => Some(Self::from_bigint(
                self.as_bigint().div_rem(&other.as_bigint())?.1,
            )),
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
